//! Hardware-identical Virtual Composite USB DualSense / DualSense Edge device.
//! Handles USB Control EP0 (Descriptors, HID GET/SET_REPORT, UAC 1.0 Volume/Mute & 48 kHz Clock),
//! Interrupt IN EP 0x84 (64B 0x01 inputs), Interrupt OUT EP 0x03 (63B 0x02 adaptive triggers/LEDs),
//! Isochronous OUT EP 0x01 (4-ch 48 kHz Speaker + HD Haptics), and Isochronous IN EP 0x82 (2-ch 48 kHz Mic).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering as AtomicOrd};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::descriptors::{
    configuration_descriptor, device_descriptor, hid_report_descriptor, string_descriptor,
    DUALSENSE_EDGE_PID, DUALSENSE_PID, EP_AUDIO_OUT, EP_HID_IN, EP_HID_OUT, EP_MIC_IN,
    INTERFACE_CLASSES, SONY_VID,
};
use crate::protocol::{Urb, UsbIpConnection, UsbIpDevice, UsbIpDeviceInfo, STATUS_OK, STATUS_STALL};

const MIC_BYTES_PER_MS: usize = 48 * 2 * 2; // 48 kHz, 2 ch, 16-bit = 192 B/ms

/// Callbacks connecting the Virtual USB DualSense to the physical Bluetooth transport.
pub struct VirtualDualSenseHooks {
    pub get_feature: Box<dyn Fn(u8) -> Option<Vec<u8>> + Send + Sync>,
    pub set_feature: Box<dyn Fn(u8, &[u8]) + Send + Sync>,
    pub output_report: Box<dyn Fn(&[u8]) + Send + Sync>,
    pub audio_out_4ch: Box<dyn Fn(&[u8]) + Send + Sync>,
    pub mic_in_2ch: Box<dyn Fn(&mut [u8]) + Send + Sync>,
    pub volume_changed: Box<dyn Fn(u8, bool) + Send + Sync>,
    pub interface_changed: Box<dyn Fn(u8, u8) + Send + Sync>,
}

impl Default for VirtualDualSenseHooks {
    fn default() -> Self {
        Self {
            get_feature: Box::new(|_| None),
            set_feature: Box::new(|_, _| {}),
            output_report: Box::new(|_| {}),
            audio_out_4ch: Box::new(|_| {}),
            mic_in_2ch: Box::new(|buf| buf.fill(0)),
            volume_changed: Box::new(|_, _| {}),
            interface_changed: Box::new(|_, _| {}),
        }
    }
}

struct PendingHidIn {
    urb: Urb,
    conn: Arc<UsbIpConnection>,
}

struct HidInState {
    pending: VecDeque<PendingHidIn>,
    latest: Option<[u8; 64]>,
    latest_sent: bool,
}

struct AudioCtrlState {
    alt: [u8; 4],
    spk_volume: i16, // UAC1 1/256 dB (-100 dB .. 0 dB)
    mic_volume: i16, // UAC1 1/256 dB (0 dB .. +48 dB)
    spk_mute: u8,
    mic_mute: u8,
}

/// Completes USB Isochronous URBs at exact 1-ms-per-packet bus timing so Windows `usbaudio.sys`
/// maintains steady lock-step audio/haptics pacing without flooding or underrunning.
struct IsoItem {
    due_us: u64,
    seq: u32,
    done: Box<dyn FnOnce() + Send>,
}

impl PartialEq for IsoItem {
    fn eq(&self, other: &Self) -> bool {
        self.due_us == other.due_us && self.seq == other.seq
    }
}
impl Eq for IsoItem {}
impl PartialOrd for IsoItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for IsoItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse order for min-heap by earliest `due_us`
        other.due_us.cmp(&self.due_us).then_with(|| other.seq.cmp(&self.seq))
    }
}

struct IsoQueueState {
    heap: BinaryHeap<IsoItem>,
    active_seqs: HashSet<u32>,
    next_due_us: HashMap<u8, u64>,
    stopped: bool,
}

struct IsoScheduler {
    origin: Instant,
    state: Arc<(Mutex<IsoQueueState>, Condvar)>,
    join: Mutex<Option<thread::JoinHandle<()>>>,
}

impl IsoScheduler {
    fn new() -> Self {
        let origin = Instant::now();
        let state = Arc::new((
            Mutex::new(IsoQueueState {
                heap: BinaryHeap::new(),
                active_seqs: HashSet::new(),
                next_due_us: HashMap::new(),
                stopped: false,
            }),
            Condvar::new(),
        ));
        let bg = Arc::clone(&state);
        let handle = thread::Builder::new()
            .name("usbip-iso-sched".into())
            .spawn(move || {
                Self::run_loop(origin, bg);
            })
            .ok();
        Self {
            origin,
            state,
            join: Mutex::new(handle),
        }
    }

    #[inline]
    fn now_us(&self) -> u64 {
        self.origin.elapsed().as_micros() as u64
    }

    fn schedule<F>(&self, ep_key: u8, seq: u32, num_packets: usize, done: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let now = self.now_us();
        let (lock, cvar) = &*self.state;
        if let Ok(mut q) = lock.lock() {
            // Keep a free-running 1 ms USB SOF grid within a 5 ms catch-up window instead of slipping slow!
            let start = q
                .next_due_us
                .get(&ep_key)
                .copied()
                .filter(|&d| d > now || now.saturating_sub(d) < 5_000)
                .unwrap_or(now);
            let due = start.saturating_add((num_packets as u64).max(1) * 1000);
            q.next_due_us.insert(ep_key, due);
            q.active_seqs.insert(seq);
            q.heap.push(IsoItem {
                due_us: due,
                seq,
                done: Box::new(done),
            });
            cvar.notify_one();
        }
    }

    fn reset_endpoint(&self, ep_key: u8) {
        let (lock, _) = &*self.state;
        if let Ok(mut q) = lock.lock() {
            q.next_due_us.remove(&ep_key);
        }
    }

    fn cancel(&self, seq: u32) -> bool {
        let (lock, _) = &*self.state;
        if let Ok(mut q) = lock.lock() {
            return q.active_seqs.remove(&seq);
        }
        false
    }

    fn clear(&self) {
        let (lock, _) = &*self.state;
        if let Ok(mut q) = lock.lock() {
            q.heap.clear();
            q.active_seqs.clear();
            q.next_due_us.clear();
        }
    }

    fn run_loop(origin: Instant, state: Arc<(Mutex<IsoQueueState>, Condvar)>) {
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
        let (lock, cvar) = &*state;
        loop {
            let mut guard = match lock.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while !guard.stopped && guard.heap.is_empty() {
                guard = match cvar.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.stopped {
                return;
            }
            while let Some(top) = guard.heap.peek() {
                if !guard.active_seqs.contains(&top.seq) {
                    guard.heap.pop();
                } else {
                    break;
                }
            }
            if guard.heap.is_empty() {
                continue;
            }
            let due_us = match guard.heap.peek() {
                Some(it) => it.due_us,
                None => continue,
            };
            let now_us = origin.elapsed().as_micros() as u64;
            if due_us > now_us {
                let wait_us = due_us - now_us;
                // Floor-ms wait with 1.2 ms margin so Windows WaitOnAddress ms-rounding never overshoots `due_us`
                if wait_us > 2_200 {
                    let sleep_ms = (wait_us - 1_200) / 1000;
                    if sleep_ms > 0 {
                        let _ = cvar.wait_timeout(guard, Duration::from_millis(sleep_ms));
                        continue;
                    }
                }
                drop(guard);
                while (origin.elapsed().as_micros() as u64) < due_us {
                    std::hint::spin_loop();
                }
                continue;
            }
            if let Some(item) = guard.heap.pop() {
                let run = guard.active_seqs.remove(&item.seq);
                drop(guard);
                if run {
                    (item.done)();
                }
            }
        }
    }
}

impl Drop for IsoScheduler {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        if let Ok(mut q) = lock.lock() {
            q.stopped = true;
            q.heap.clear();
            q.active_seqs.clear();
            cvar.notify_all();
        }
        if let Ok(mut j) = self.join.lock() {
            if let Some(handle) = j.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Complete Virtual USB Composite DualSense / DualSense Edge device exposed over USB/IP 1.1.1.
pub struct VirtualDualSense {
    bus_id: String,
    edge: bool,
    pid: u16,
    config_desc: Vec<u8>,
    hid_report_desc: &'static [u8],
    hid_in: Mutex<HidInState>,
    audio_ctrl: Mutex<AudioCtrlState>,
    iso: IsoScheduler,
    hooks: Arc<VirtualDualSenseHooks>,
    audio_streaming: AtomicBool,
    mic_streaming: AtomicBool,
    spk_vol_pct: AtomicU8,
    spk_muted: AtomicBool,
}

impl VirtualDualSense {
    pub fn new(bus_id: impl Into<String>, edge: bool, hooks: VirtualDualSenseHooks) -> Self {
        let pid = if edge { DUALSENSE_EDGE_PID } else { DUALSENSE_PID };
        Self {
            bus_id: bus_id.into(),
            edge,
            pid,
            config_desc: configuration_descriptor(edge),
            hid_report_desc: hid_report_descriptor(edge),
            hid_in: Mutex::new(HidInState {
                pending: VecDeque::new(),
                latest: None,
                latest_sent: true,
            }),
            audio_ctrl: Mutex::new(AudioCtrlState {
                alt: [0; 4],
                spk_volume: 0,        // 0 dB -> 100 on DualSense scale
                mic_volume: 48 * 256, // +48 dB
                spk_mute: 0,
                mic_mute: 0,
            }),
            iso: IsoScheduler::new(),
            hooks: Arc::new(hooks),
            audio_streaming: AtomicBool::new(false),
            mic_streaming: AtomicBool::new(false),
            spk_vol_pct: AtomicU8::new(100),
            spk_muted: AtomicBool::new(false),
        }
    }

    pub fn pid(&self) -> u16 {
        self.pid
    }

    pub fn is_audio_streaming(&self) -> bool {
        self.audio_streaming.load(AtomicOrd::Relaxed)
    }

    pub fn is_mic_streaming(&self) -> bool {
        self.mic_streaming.load(AtomicOrd::Relaxed)
    }

    /// Lock-free UAC 1.0 volume (0..100) + mute flag.
    pub fn speaker_volume_and_mute(&self) -> (u8, bool) {
        (
            self.spk_vol_pct.load(AtomicOrd::Relaxed),
            self.spk_muted.load(AtomicOrd::Relaxed),
        )
    }

    /// Pushes a 64-byte USB Input Report `0x01` from the physical Bluetooth DualSense to Windows HID.
    pub fn push_input(&self, usb_report: [u8; 64]) {
        let pending = {
            let mut st = match self.hid_in.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            if let Some(p) = st.pending.pop_front() {
                st.latest = Some(usb_report);
                st.latest_sent = true;
                Some(p)
            } else {
                st.latest = Some(usb_report);
                st.latest_sent = false;
                None
            }
        };
        if let Some(p) = pending {
            p.conn.complete(&p.urb, STATUS_OK, &usb_report, 0);
        }
    }

    /// Neutral 64-byte USB Input Report `0x01` (sticks centered, D-pad neutral, all buttons released).
    pub fn neutral_input() -> [u8; 64] {
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[1] = 0x80;
        usb[2] = 0x80;
        usb[3] = 0x80;
        usb[4] = 0x80;
        usb[8] = 0x08; // D-pad neutral
        usb
    }

    fn handle_control(&self, urb: Urb, conn: Arc<UsbIpConnection>) {
        let s = urb.setup;
        let bm_request_type = s[0];
        let b_request = s[1];
        let w_value = u16::from_le_bytes([s[2], s[3]]);
        let w_index = u16::from_le_bytes([s[4], s[5]]);
        let w_length = u16::from_le_bytes([s[6], s[7]]) as usize;
        let req_type = (bm_request_type >> 5) & 3; // 0 = Standard, 1 = Class
        let recipient = bm_request_type & 0x1F; // 0 = Device, 1 = Interface, 2 = Endpoint

        let (ok, reply): (bool, Option<Vec<u8>>) = if req_type == 0 {
            self.handle_standard_req(b_request, w_value, w_index, recipient)
        } else if req_type == 1 && recipient == 1 && (w_index & 0xFF) == 3 {
            self.handle_hid_class_req(b_request, w_value, &urb.out_data)
        } else if req_type == 1 {
            self.handle_audio_class_req(bm_request_type, b_request, w_value, w_index, &urb.out_data)
        } else {
            (false, None)
        };

        if !ok {
            conn.complete(&urb, STATUS_STALL, &[], 0);
            return;
        }
        if urb.dir_in {
            let bytes = reply.unwrap_or_default();
            let send_len = bytes.len().min(w_length).min(urb.buffer_length);
            conn.complete(&urb, STATUS_OK, &bytes[..send_len], 0);
        } else {
            conn.complete(&urb, STATUS_OK, &[], urb.out_data.len());
        }
    }

    fn handle_standard_req(
        &self,
        b_request: u8,
        w_value: u16,
        w_index: u16,
        recipient: u8,
    ) -> (bool, Option<Vec<u8>>) {
        match b_request {
            0x06 => {
                // GET_DESCRIPTOR
                let desc_type = (w_value >> 8) as u8;
                let desc_idx = (w_value & 0xFF) as u8;
                let desc = match desc_type {
                    0x01 => Some(device_descriptor(self.pid).to_vec()),
                    0x02 => Some(self.config_desc.clone()),
                    0x03 => string_descriptor(desc_idx, self.edge),
                    0x22 if recipient == 1 => Some(self.hid_report_desc.to_vec()),
                    0x21 if recipient == 1 => {
                        let start = self.config_desc.len() - 23;
                        Some(self.config_desc[start..start + 9].to_vec())
                    }
                    _ => None, // Device Qualifier / BOS -> STALL for Full-Speed USB 2.0
                };
                (desc.is_some(), desc)
            }
            0x00 => (true, Some(vec![0, 0])), // GET_STATUS
            0x08 => (true, Some(vec![1])),    // GET_CONFIGURATION
            0x09 => (true, None),             // SET_CONFIGURATION
            0x0A => {
                // GET_INTERFACE
                let itf = (w_index & 0xFF).min(3) as usize;
                let alt = self.audio_ctrl.lock().map(|g| g.alt[itf]).unwrap_or(0);
                (true, Some(vec![alt]))
            }
            0x0B => {
                // SET_INTERFACE
                let itf = (w_index & 0xFF) as u8;
                let alt = (w_value & 0xFF) as u8;
                if (itf as usize) < 4 {
                    if let Ok(mut g) = self.audio_ctrl.lock() {
                        g.alt[itf as usize] = alt;
                    }
                    if itf == 1 {
                        self.audio_streaming.store(alt != 0, AtomicOrd::Relaxed);
                        if alt == 0 {
                            self.iso.reset_endpoint(EP_AUDIO_OUT);
                        }
                    } else if itf == 2 {
                        self.mic_streaming.store(alt != 0, AtomicOrd::Relaxed);
                        if alt == 0 {
                            self.iso.reset_endpoint(EP_MIC_IN | 0x80);
                        }
                    }
                    (self.hooks.interface_changed)(itf, alt);
                }
                (true, None)
            }
            0x01 | 0x03 => (true, None), // CLEAR_FEATURE / SET_FEATURE
            _ => (false, None),
        }
    }

    fn handle_hid_class_req(
        &self,
        b_request: u8,
        w_value: u16,
        out_data: &[u8],
    ) -> (bool, Option<Vec<u8>>) {
        let report_type = (w_value >> 8) as u8;
        let report_id = (w_value & 0xFF) as u8;
        match b_request {
            0x01 => {
                // GET_REPORT
                if report_type == 3 {
                    if let Some(feat) = (self.hooks.get_feature)(report_id) {
                        return (true, Some(feat));
                    }
                } else if report_type == 1 {
                    if let Ok(g) = self.hid_in.lock() {
                        if let Some(latest) = g.latest {
                            return (true, Some(latest.to_vec()));
                        }
                    }
                }
                (false, None)
            }
            0x09 => {
                // SET_REPORT (Control Pipe Output Report 0x02 or Feature Report)
                if report_type == 2 && (report_id == 0x02 || report_id == 0x00) && !out_data.is_empty() {
                    // Distinguish prefixed USB Report 0x02 (48B DS5 / 64B Edge)
                    // from unprefixed SetStateData payload (47B DS5 / 63B Edge) whose valid_flag0 happens to equal 0x02.
                    let expected_body = if self.edge { 63 } else { 47 };
                    let already_prefixed = out_data[0] == 0x02
                        && (out_data.len() == expected_body + 1
                            || out_data.len() != expected_body
                            || report_id == 0x00);
                    if already_prefixed {
                        (self.hooks.output_report)(out_data);
                    } else {
                        let mut prefixed = Vec::with_capacity(1 + out_data.len());
                        prefixed.push(0x02);
                        prefixed.extend_from_slice(out_data);
                        (self.hooks.output_report)(&prefixed);
                    }
                    return (true, None);
                }
                if report_type == 3 {
                    (self.hooks.set_feature)(report_id, out_data);
                    return (true, None);
                }
                (false, None)
            }
            0x0A | 0x0B => (true, None), // SET_IDLE / SET_PROTOCOL
            _ => (false, None),
        }
    }

    fn handle_audio_class_req(
        &self,
        bm_request_type: u8,
        b_request: u8,
        w_value: u16,
        w_index: u16,
        out_data: &[u8],
    ) -> (bool, Option<Vec<u8>>) {
        let is_get = (bm_request_type & 0x80) != 0;
        let to_endpoint = (bm_request_type & 0x1F) == 2;
        if to_endpoint {
            // Sampling Frequency Control: locked at 48,000 Hz (0x00BB80 LE)
            return if is_get {
                (true, Some(vec![0x80, 0xBB, 0x00]))
            } else {
                (true, None)
            };
        }

        let entity = (w_index >> 8) as u8;
        let control = (w_value >> 8) as u8;
        if entity != 2 && entity != 5 {
            return (false, None);
        }
        let is_spk = entity == 2;

        if !is_get {
            if b_request != 0x01 {
                return (false, None); // SET_CUR only
            }
            let mut notify_vol: Option<(u8, bool)> = None;
            if let Ok(mut g) = self.audio_ctrl.lock() {
                if control == 1 && !out_data.is_empty() {
                    if is_spk {
                        g.spk_mute = out_data[0];
                    } else {
                        g.mic_mute = out_data[0];
                    }
                }
                if control == 2 && out_data.len() >= 2 {
                    let v = i16::from_le_bytes([out_data[0], out_data[1]]);
                    if is_spk {
                        g.spk_volume = v;
                    } else {
                        g.mic_volume = v;
                    }
                }
                if is_spk && (control == 1 || control == 2) {
                    let vol = (100 + (g.spk_volume as i32) / 256).clamp(0, 100) as u8;
                    let muted = g.spk_mute != 0;
                    self.spk_vol_pct.store(vol, AtomicOrd::Relaxed);
                    self.spk_muted.store(muted, AtomicOrd::Relaxed);
                    notify_vol = Some((vol, muted));
                }
            }
            if let Some((v, m)) = notify_vol {
                (self.hooks.volume_changed)(v, m);
            }
            return (true, None);
        }

        let g = match self.audio_ctrl.lock() {
            Ok(g) => g,
            Err(_) => return (false, None),
        };
        if control == 1 {
            return (true, Some(vec![if is_spk { g.spk_mute } else { g.mic_mute }]));
        }
        if control != 2 {
            return (false, None);
        }
        match b_request {
            0x81 => {
                // GET_CUR
                let v = if is_spk { g.spk_volume } else { g.mic_volume };
                (true, Some(v.to_le_bytes().to_vec()))
            }
            0x82 => {
                // GET_MIN (-100 dB for speaker, 0 dB for mic)
                (true, Some(if is_spk { vec![0x00, 0x9C] } else { vec![0x00, 0x00] }))
            }
            0x83 => {
                // GET_MAX (0 dB for speaker, +48 dB for mic)
                (true, Some(if is_spk { vec![0x00, 0x00] } else { vec![0x00, 0x30] }))
            }
            0x84 => {
                // GET_RES
                (true, Some(if is_spk { vec![0x00, 0x01] } else { vec![0x7A, 0x00] }))
            }
            _ => (false, None),
        }
    }
}

impl UsbIpDevice for VirtualDualSense {
    fn info(&self) -> UsbIpDeviceInfo {
        UsbIpDeviceInfo {
            bus_id: self.bus_id.clone(),
            vid: SONY_VID,
            pid: self.pid,
            bcd_device: 0x0100,
            num_interfaces: 4,
            interface_classes: INTERFACE_CLASSES.to_vec(),
        }
    }

    fn submit(&self, urb: Urb, conn: Arc<UsbIpConnection>) {
        let ep = urb.endpoint & 0x0F;
        if ep == 0 {
            self.handle_control(urb, conn);
            return;
        }

        if urb.is_iso() {
            if !urb.dir_in && ep == EP_AUDIO_OUT {
                // Fast zero-copy contiguity scan over ISO descriptors before any heap/stack copy
                let mut total = 0usize;
                let mut is_contiguous = true;
                for pkt in &urb.iso_packets {
                    let end = (pkt.offset + pkt.length).min(urb.out_data.len());
                    if pkt.offset < end {
                        if pkt.offset != total {
                            is_contiguous = false;
                        }
                        total += end - pkt.offset;
                    }
                }
                if total > 0 {
                    if is_contiguous && total <= urb.out_data.len() {
                        (self.hooks.audio_out_4ch)(&urb.out_data[..total]);
                    } else {
                        let mut gathered = Vec::with_capacity(total);
                        for pkt in &urb.iso_packets {
                            let end = (pkt.offset + pkt.length).min(urb.out_data.len());
                            if pkt.offset < end {
                                gathered.extend_from_slice(&urb.out_data[pkt.offset..end]);
                            }
                        }
                        (self.hooks.audio_out_4ch)(&gathered);
                    }
                }
            }
            let ep_key = ep | if urb.dir_in { 0x80 } else { 0 };
            let seq = urb.seq_num;
            let n_pkts = urb.iso_packets.len();
            let hooks = Arc::clone(&self.hooks);
            self.iso.schedule(ep_key, seq, n_pkts, move || {
                let mut actual = Vec::with_capacity(n_pkts);
                if urb.dir_in && ep == EP_MIC_IN {
                    let mut in_buf = vec![0u8; urb.buffer_length.max(1)];
                    for pkt in &urb.iso_packets {
                        let len = MIC_BYTES_PER_MS.min(pkt.length);
                        let end = (pkt.offset + len).min(in_buf.len());
                        if pkt.offset < end {
                            (hooks.mic_in_2ch)(&mut in_buf[pkt.offset..end]);
                        }
                        actual.push(len);
                    }
                    conn.complete_iso(&urb, &actual, Some(&in_buf));
                } else {
                    for pkt in &urb.iso_packets {
                        actual.push(pkt.length);
                    }
                    conn.complete_iso(&urb, &actual, None);
                }
            });
            return;
        }

        if urb.dir_in && ep == EP_HID_IN {
            let immediate = {
                let mut st = match self.hid_in.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if !st.latest_sent {
                    if let Some(latest) = st.latest {
                        st.latest_sent = true;
                        Some(latest)
                    } else {
                        st.pending.push_back(PendingHidIn { urb, conn: Arc::clone(&conn) });
                        return;
                    }
                } else {
                    st.pending.push_back(PendingHidIn { urb, conn: Arc::clone(&conn) });
                    return;
                }
            };
            if let Some(data) = immediate {
                conn.complete(&urb, STATUS_OK, &data, 0);
            }
            return;
        }

        if !urb.dir_in && ep == EP_HID_OUT {
            if !urb.out_data.is_empty() && urb.out_data[0] == 0x02 {
                (self.hooks.output_report)(&urb.out_data);
            }
            conn.complete(&urb, STATUS_OK, &[], urb.out_data.len());
            return;
        }

        conn.complete(&urb, STATUS_STALL, &[], 0);
    }

    fn unlink(&self, seq_num: u32) -> bool {
        if let Ok(mut st) = self.hid_in.lock() {
            let before = st.pending.len();
            st.pending.retain(|p| p.urb.seq_num != seq_num);
            if st.pending.len() != before {
                return true;
            }
        }
        self.iso.cancel(seq_num)
    }

    fn detached(&self) {
        if let Ok(mut st) = self.hid_in.lock() {
            st.pending.clear();
        }
        self.iso.clear();
        if let Ok(mut a) = self.audio_ctrl.lock() {
            a.alt = [0; 4];
        }
        let was_audio = self.audio_streaming.swap(false, AtomicOrd::Relaxed);
        let was_mic = self.mic_streaming.swap(false, AtomicOrd::Relaxed);
        if was_audio {
            (self.hooks.interface_changed)(1, 0);
        }
        if was_mic {
            (self.hooks.interface_changed)(2, 0);
        }
    }
}
