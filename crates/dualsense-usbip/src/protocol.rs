//! Pure-Rust USB/IP 1.1.1 Server compatible with Windows `usbip-win2` and Linux `vhci-hcd`.
//! All protocol fields are big-endian per Linux `Documentation/usb/usbip_protocol.rst`.

use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const USBIP_VERSION: u16 = 0x0111;
pub const OP_REQ_DEVLIST: u16 = 0x8005;
pub const OP_REP_DEVLIST: u16 = 0x0005;
pub const OP_REQ_IMPORT: u16 = 0x8003;
pub const OP_REP_IMPORT: u16 = 0x0003;

pub const USBIP_CMD_SUBMIT: u32 = 1;
pub const USBIP_CMD_UNLINK: u32 = 2;
pub const USBIP_RET_SUBMIT: u32 = 3;
pub const USBIP_RET_UNLINK: u32 = 4;

pub const USB_SPEED_FULL: u32 = 2;

pub const STATUS_OK: i32 = 0;
pub const STATUS_STALL: i32 = -32; // -EPIPE
pub const STATUS_UNLINKED: i32 = -104; // -ECONNRESET

#[derive(Debug, Clone, Copy)]
pub struct IsoPacketDesc {
    pub offset: usize,
    pub length: usize,
}

#[derive(Debug, Clone)]
pub struct Urb {
    pub seq_num: u32,
    pub dev_id: u32,
    pub dir_in: bool,
    pub endpoint: u8,
    pub transfer_flags: u32,
    pub buffer_length: usize,
    pub start_frame: i32,
    pub number_of_packets: i32,
    pub interval: i32,
    pub setup: [u8; 8],
    pub out_data: Vec<u8>,
    pub iso_packets: Vec<IsoPacketDesc>,
}

impl Urb {
    #[inline]
    pub fn is_iso(&self) -> bool {
        self.number_of_packets > 0
    }
}

#[derive(Debug, Clone)]
pub struct UsbIpDeviceInfo {
    pub bus_id: String,
    pub vid: u16,
    pub pid: u16,
    pub bcd_device: u16,
    pub num_interfaces: u8,
    pub interface_classes: Vec<u8>,
}

pub trait UsbIpDevice: Send + Sync + 'static {
    fn info(&self) -> UsbIpDeviceInfo;
    fn submit(&self, urb: Urb, conn: Arc<UsbIpConnection>);
    fn unlink(&self, seq_num: u32) -> bool;
    fn detached(&self);
}

/// Thread-safe USB/IP response writer for completing URBs back to `usbip-win2`.
pub struct UsbIpConnection {
    writer: Mutex<TcpStream>,
}

impl UsbIpConnection {
    pub fn new(stream: TcpStream) -> Self {
        Self {
            writer: Mutex::new(stream),
        }
    }

    pub fn complete(&self, urb: &Urb, status: i32, in_data: &[u8], out_actual: usize) {
        let actual = if urb.dir_in {
            in_data.len()
        } else if status == STATUS_OK {
            out_actual
        } else {
            0
        };
        let payload_len = if urb.dir_in { in_data.len() } else { 0 };
        if payload_len <= 80 {
            // Zero-allocation fast path for 250 Hz 64B HID IN & 0B HID OUT completions
            let mut stack = [0u8; 128];
            fill_ret_header(&mut stack[..48], urb, status, actual as i32, 0, 0);
            if payload_len > 0 {
                stack[48..48 + payload_len].copy_from_slice(in_data);
            }
            self.send_raw(&stack[..48 + payload_len]);
            return;
        }
        let mut buf = Vec::with_capacity(48 + payload_len);
        write_ret_header(&mut buf, urb, status, actual as i32, 0, 0);
        if urb.dir_in {
            buf.extend_from_slice(in_data);
        }
        self.send_raw(&buf);
    }

    pub fn complete_iso(&self, urb: &Urb, actual_lengths: &[usize], in_buffer: Option<&[u8]>) {
        let total_actual: usize = actual_lengths.iter().sum();
        let data_len = if urb.dir_in { total_actual } else { 0 };
        let num_pkts = urb.iso_packets.len();
        let mut buf = Vec::with_capacity(48 + data_len + num_pkts * 16);
        write_ret_header(&mut buf, urb, STATUS_OK, total_actual as i32, num_pkts as i32, 0);

        if urb.dir_in {
            if let Some(in_buf) = in_buffer {
                for (i, pkt) in urb.iso_packets.iter().enumerate() {
                    let act = actual_lengths.get(i).copied().unwrap_or(0);
                    let end = (pkt.offset + act).min(in_buf.len());
                    if pkt.offset < end {
                        buf.extend_from_slice(&in_buf[pkt.offset..end]);
                    }
                    let written = end.saturating_sub(pkt.offset);
                    if written < act {
                        buf.resize(buf.len() + (act - written), 0);
                    }
                }
            } else {
                buf.resize(buf.len() + total_actual, 0);
            }
        }

        for (i, pkt) in urb.iso_packets.iter().enumerate() {
            let act = actual_lengths.get(i).copied().unwrap_or(0);
            buf.extend_from_slice(&(pkt.offset as u32).to_be_bytes());
            buf.extend_from_slice(&(pkt.length as u32).to_be_bytes());
            buf.extend_from_slice(&(act as u32).to_be_bytes());
            buf.extend_from_slice(&0i32.to_be_bytes()); // per-packet status = 0
        }
        self.send_raw(&buf);
    }

    pub fn send_unlink_reply(&self, seq_num: u32, status: i32) {
        let mut buf = [0u8; 48];
        buf[0..4].copy_from_slice(&USBIP_RET_UNLINK.to_be_bytes());
        buf[4..8].copy_from_slice(&seq_num.to_be_bytes());
        buf[20..24].copy_from_slice(&status.to_be_bytes());
        self.send_raw(&buf);
    }

    fn send_raw(&self, data: &[u8]) {
        if let Ok(mut guard) = self.writer.lock() {
            let _ = guard.write_all(data);
        }
    }
}

fn fill_ret_header(
    hdr: &mut [u8],
    urb: &Urb,
    status: i32,
    actual: i32,
    packets: i32,
    errors: i32,
) {
    hdr[0..4].copy_from_slice(&USBIP_RET_SUBMIT.to_be_bytes());
    hdr[4..8].copy_from_slice(&urb.seq_num.to_be_bytes());
    hdr[8..20].fill(0);
    // devid, dir, ep remain 0 in RET_SUBMIT (matching Linux usbip stub & usbip-win2)
    hdr[20..24].copy_from_slice(&status.to_be_bytes());
    hdr[24..28].copy_from_slice(&actual.to_be_bytes());
    hdr[28..32].copy_from_slice(&urb.start_frame.to_be_bytes());
    hdr[32..36].copy_from_slice(&(if urb.is_iso() { packets } else { 0 }).to_be_bytes());
    hdr[36..40].copy_from_slice(&errors.to_be_bytes());
    hdr[40..48].fill(0);
}

fn write_ret_header(
    buf: &mut Vec<u8>,
    urb: &Urb,
    status: i32,
    actual: i32,
    packets: i32,
    errors: i32,
) {
    let mut hdr = [0u8; 48];
    fill_ret_header(&mut hdr, urb, status, actual, packets, errors);
    buf.extend_from_slice(&hdr);
}

struct ClientSlot {
    stream: Option<TcpStream>,
    join: Option<thread::JoinHandle<()>>,
}

/// TCP USB/IP 1.1.1 server exporting a single virtual USB device on loopback (`127.0.0.1:port`).
pub struct UsbIpServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
    clients: Arc<Mutex<Vec<ClientSlot>>>,
}

impl UsbIpServer {
    pub fn start<D, FLog, FAttach>(
        port: u16,
        device: Arc<D>,
        on_log: FLog,
        on_attach: FAttach,
    ) -> io::Result<Self>
    where
        D: UsbIpDevice,
        FLog: Fn(String) + Send + Sync + 'static,
        FAttach: Fn(bool) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let local_addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let active_gen = Arc::new(AtomicU64::new(0));
        let active_import: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
        let on_log = Arc::new(on_log);
        let on_attach = Arc::new(on_attach);
        let clients = Arc::new(Mutex::new(Vec::<ClientSlot>::new()));
        let clients_bg = Arc::clone(&clients);

        on_log(format!(
            "USB/IP 1.1.1 server listening on {} (bus_id {})",
            local_addr,
            device.info().bus_id
        ));

        let join = thread::Builder::new()
            .name(format!("usbip-srv-{port}"))
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _peer)) => {
                            let shut_copy = stream.try_clone().ok();
                            let dev = Arc::clone(&device);
                            let st = Arc::clone(&stop_bg);
                            let gen_ref = Arc::clone(&active_gen);
                            let imp_ref = Arc::clone(&active_import);
                            let log = Arc::clone(&on_log);
                            let att = Arc::clone(&on_attach);
                            if let Ok(ch) = thread::Builder::new()
                                .name("usbip-client".into())
                                .spawn(move || {
                                    handle_client(stream, dev, st, gen_ref, imp_ref, log, att);
                                })
                            {
                                if let Ok(mut list) = clients_bg.lock() {
                                    list.retain(|s| s.join.as_ref().map(|j| !j.is_finished()).unwrap_or(false));
                                    list.push(ClientSlot {
                                        stream: shut_copy,
                                        join: Some(ch),
                                    });
                                }
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(15));
                        }
                        Err(e) => {
                            on_log(format!("USB/IP accept error: {e}"));
                            thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })?;

        Ok(Self {
            local_addr,
            stop,
            join: Some(join),
            clients,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut list) = self.clients.lock() {
            for slot in list.iter_mut() {
                if let Some(ref s) = slot.stream {
                    let _ = s.shutdown(Shutdown::Both);
                }
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        let drained = self
            .clients
            .lock()
            .ok()
            .map(|mut list| std::mem::take(&mut *list))
            .unwrap_or_default();
        for mut slot in drained {
            if let Some(j) = slot.join.take() {
                let _ = j.join();
            }
        }
    }
}

impl Drop for UsbIpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_client<D: UsbIpDevice>(
    mut stream: TcpStream,
    device: Arc<D>,
    stop: Arc<AtomicBool>,
    active_gen: Arc<AtomicU64>,
    active_import: Arc<Mutex<Option<TcpStream>>>,
    on_log: Arc<dyn Fn(String) + Send + Sync>,
    on_attach: Arc<dyn Fn(bool) + Send + Sync>,
) {
    #[cfg(target_os = "windows")]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(hThread: *mut std::ffi::c_void, nPriority: i32) -> i32;
        }
        const THREAD_PRIORITY_HIGHEST: i32 = 2;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let _ = stream.set_nodelay(true);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));

    let mut hdr = [0u8; 8];
    if read_exact_stoppable(&mut stream, &mut hdr, &stop, None).is_err() {
        return;
    }

    let op_code = u16::from_be_bytes([hdr[2], hdr[3]]);
    match op_code {
        OP_REQ_DEVLIST => {
            let mut reply = Vec::with_capacity(400);
            write_op_header(&mut reply, OP_REP_DEVLIST, 0);
            reply.extend_from_slice(&1u32.to_be_bytes());
            write_device_info(&mut reply, &device.info(), true);
            let _ = stream.write_all(&reply);
            on_log("USB/IP: served OP_REQ_DEVLIST".into());
        }
        OP_REQ_IMPORT => {
            let mut bus_buf = [0u8; 32];
            if read_exact_stoppable(&mut stream, &mut bus_buf, &stop, None).is_err() {
                return;
            }
            let bus_str = String::from_utf8_lossy(&bus_buf)
                .trim_end_matches('\0')
                .to_string();
            let info = device.info();
            let mut reply = Vec::with_capacity(340);
            if bus_str != info.bus_id {
                write_op_header(&mut reply, OP_REP_IMPORT, 1);
                let _ = stream.write_all(&reply);
                on_log(format!("USB/IP: rejected unknown bus_id '{bus_str}'"));
                return;
            }
            write_op_header(&mut reply, OP_REP_IMPORT, 0);
            write_device_info(&mut reply, &info, false);
            if stream.write_all(&reply).is_err() {
                return;
            }

            let writer_stream = match stream.try_clone() {
                Ok(s) => s,
                Err(_) => return,
            };
            let prev_stream = active_import.lock().ok().and_then(|mut slot| {
                let old = slot.take();
                *slot = stream.try_clone().ok();
                old
            });
            let my_gen = active_gen.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some(old) = prev_stream {
                let _ = old.shutdown(Shutdown::Both);
            }
            if my_gen > 1 {
                // Purge any stale PendingHidIn URBs or ISO endpoints left by a superseded import session
                device.detached();
            }
            let conn = Arc::new(UsbIpConnection::new(writer_stream));
            on_log(format!("USB/IP: virtual DualSense attached (bus {})", info.bus_id));
            on_attach(true);

            urb_loop(stream, &device, &conn, &stop, &active_gen, my_gen);

            // Only tear down shared virtual device if no newer import session superseded us
            if active_gen.load(Ordering::SeqCst) == my_gen {
                if let Ok(mut slot) = active_import.lock() {
                    *slot = None;
                }
                device.detached();
                on_attach(false);
                on_log("USB/IP: virtual DualSense detached".into());
            }
        }
        other => {
            on_log(format!("USB/IP: unknown op_code 0x{other:04X}"));
        }
    }
}

fn urb_loop<D: UsbIpDevice>(
    stream: TcpStream,
    device: &Arc<D>,
    conn: &Arc<UsbIpConnection>,
    stop: &Arc<AtomicBool>,
    active_gen: &Arc<AtomicU64>,
    my_gen: u64,
) {
    let mut reader = BufReader::with_capacity(16_384, stream);
    let mut hdr = [0u8; 48];
    let mut iso_raw_buf: Vec<u8> = Vec::with_capacity(1024);
    let gen_guard = Some((&**active_gen, my_gen));
    while !stop.load(Ordering::Relaxed) && active_gen.load(Ordering::Acquire) == my_gen {
        if read_exact_stoppable(&mut reader, &mut hdr, stop, gen_guard).is_err() {
            break;
        }
        let cmd = be_u32(&hdr, 0);
        let seq = be_u32(&hdr, 4);
        match cmd {
            USBIP_CMD_SUBMIT => {
                let dev_id = be_u32(&hdr, 8);
                let dir_in = be_u32(&hdr, 12) == 1;
                let endpoint = (be_u32(&hdr, 16) & 0xFF) as u8;
                let transfer_flags = be_u32(&hdr, 20);
                let buffer_length = be_u32(&hdr, 24) as usize;
                let start_frame = be_i32(&hdr, 28);
                let number_of_packets = be_i32(&hdr, 32);
                let interval = be_i32(&hdr, 36);
                let mut setup = [0u8; 8];
                setup.copy_from_slice(&hdr[40..48]);

                let out_data = if !dir_in && buffer_length > 0 {
                    // Guard against malformed gigantic allocations
                    if buffer_length > 262_144 {
                        break;
                    }
                    let mut v = vec![0u8; buffer_length];
                    if read_exact_stoppable(&mut reader, &mut v, stop, gen_guard).is_err() {
                        break;
                    }
                    v
                } else {
                    Vec::new()
                };

                let iso_packets = if number_of_packets > 0 {
                    if (number_of_packets as usize) > 1024 {
                        break;
                    }
                    let count = number_of_packets as usize;
                    let raw_len = count * 16;
                    if iso_raw_buf.len() < raw_len {
                        iso_raw_buf.resize(raw_len, 0);
                    }
                    if read_exact_stoppable(&mut reader, &mut iso_raw_buf[..raw_len], stop, gen_guard).is_err() {
                        break;
                    }
                    let mut pkts = Vec::with_capacity(count);
                    for i in 0..count {
                        pkts.push(IsoPacketDesc {
                            offset: be_u32(&iso_raw_buf, i * 16) as usize,
                            length: be_u32(&iso_raw_buf, i * 16 + 4) as usize,
                        });
                    }
                    pkts
                } else {
                    Vec::new()
                };

                if active_gen.load(Ordering::Acquire) != my_gen {
                    break;
                }

                let urb = Urb {
                    seq_num: seq,
                    dev_id,
                    dir_in,
                    endpoint,
                    transfer_flags,
                    buffer_length,
                    start_frame,
                    number_of_packets,
                    interval,
                    setup,
                    out_data,
                    iso_packets,
                };
                device.submit(urb, Arc::clone(conn));
            }
            USBIP_CMD_UNLINK => {
                let victim_seq = be_u32(&hdr, 20);
                if active_gen.load(Ordering::Acquire) != my_gen {
                    break;
                }
                let status = if device.unlink(victim_seq) {
                    STATUS_UNLINKED
                } else {
                    STATUS_OK
                };
                conn.send_unlink_reply(seq, status);
            }
            _ => break,
        }
    }
}

fn read_exact_stoppable<R: Read>(
    reader: &mut R,
    mut buf: &mut [u8],
    stop: &AtomicBool,
    gen_guard: Option<(&AtomicU64, u64)>,
) -> io::Result<()> {
    while !buf.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
        if let Some((ag, my_gen)) = gen_guard {
            if ag.load(Ordering::Acquire) != my_gen {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "superseded"));
            }
        }
        match reader.read(buf) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => {
                let tmp = buf;
                buf = &mut tmp[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut => {
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn write_op_header(buf: &mut Vec<u8>, code: u16, status: u32) {
    buf.extend_from_slice(&USBIP_VERSION.to_be_bytes());
    buf.extend_from_slice(&code.to_be_bytes());
    buf.extend_from_slice(&status.to_be_bytes());
}

fn write_device_info(buf: &mut Vec<u8>, info: &UsbIpDeviceInfo, with_interfaces: bool) {
    let mut path = [0u8; 256];
    let path_str = format!("/sys/devices/virtual/dualsense-bridge/{}", info.bus_id);
    let pb = path_str.as_bytes();
    let plen = pb.len().min(255);
    path[..plen].copy_from_slice(&pb[..plen]);
    buf.extend_from_slice(&path);

    let mut bus = [0u8; 32];
    let bb = info.bus_id.as_bytes();
    let blen = bb.len().min(31);
    bus[..blen].copy_from_slice(&bb[..blen]);
    buf.extend_from_slice(&bus);

    buf.extend_from_slice(&1u32.to_be_bytes()); // busnum
    buf.extend_from_slice(&1u32.to_be_bytes()); // devnum
    buf.extend_from_slice(&USB_SPEED_FULL.to_be_bytes());
    buf.extend_from_slice(&info.vid.to_be_bytes());
    buf.extend_from_slice(&info.pid.to_be_bytes());
    buf.extend_from_slice(&info.bcd_device.to_be_bytes());
    buf.extend_from_slice(&[0u8, 0, 0]); // device class/subclass/protocol = per-interface
    buf.push(1); // bConfigurationValue
    buf.push(1); // bNumConfigurations
    buf.push(info.num_interfaces);

    if with_interfaces {
        for i in 0..(info.num_interfaces as usize) {
            let base = i * 3;
            let c = info.interface_classes.get(base).copied().unwrap_or(0);
            let sc = info.interface_classes.get(base + 1).copied().unwrap_or(0);
            let pr = info.interface_classes.get(base + 2).copied().unwrap_or(0);
            buf.extend_from_slice(&[c, sc, pr, 0]);
        }
    }
}

#[inline]
fn be_u32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

#[inline]
fn be_i32(b: &[u8], o: usize) -> i32 {
    i32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
