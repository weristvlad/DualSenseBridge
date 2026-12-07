//! Native Win32 HID driver interface for Sony DualSense (0x0CE6) & DualSense Edge (0x0DF2).
//! Uses separate Read and Write handles so blocking `ReadFile` input reads never serialize
//! time-critical Bluetooth audio/haptics/trigger `WriteFile` packets.

use std::io;

use dualsense_core::reports::encode_power_off_feature_0x08;
#[cfg(target_os = "windows")]
use dualsense_usbip::{DUALSENSE_EDGE_PID, DUALSENSE_PID, SONY_VID};

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct DiscoveredController {
    pub path: String,
    pub instance_id: String,
    pub pid: u16,
    pub product_name: String,
    pub is_bluetooth: bool,
    pub is_virtual_usbip: bool,
    pub input_len: usize,
    pub output_len: usize,
    pub feature_len: usize,
}

pub trait PhysicalDualSense: Send + Sync {
    fn info(&self) -> &DiscoveredController;
    fn get_feature(&self, report_id: u8) -> Option<Vec<u8>>;
    fn set_feature(&self, report: &[u8]) -> io::Result<()>;
    fn read_input(&self) -> io::Result<Vec<u8>>;
    fn write_output(&self, report: &[u8]) -> io::Result<()>;
    fn power_off_bt(&self, bt_mac_u64: u64) -> bool;
}

/// Extracts the 48-bit Bluetooth MAC integer (for `IOCTL_BTH_DISCONNECT_DEVICE`) from Feature Report `0x09`.
pub fn bt_address_from_pairing_0x09(pairing: &[u8]) -> u64 {
    if pairing.len() < 7 {
        return 0;
    }
    let mut addr = 0u64;
    for i in (1..=6).rev() {
        addr = (addr << 8) | (pairing[i] as u64);
    }
    addr
}

/// Formats 6 LE MAC bytes from Feature Report `0x09[1..7]` as `AA:BB:CC:DD:EE:FF`.
pub fn format_mac_from_pairing(pairing: &[u8]) -> String {
    if pairing.len() < 7 {
        return "—".to_string();
    }
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        pairing[6], pairing[5], pairing[4], pairing[3], pairing[2], pairing[1]
    )
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::collections::BTreeSet;
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const OPEN_EXISTING: u32 = 3;
    const HIDP_OUTPUT: i32 = 1;
    const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
    const CAPS_STRUCT_SIZE: usize = 72;
    const CAPS_REPORT_ID_OFFSET: usize = 2;
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HiddAttributes {
        size: u32,
        vendor_id: u16,
        product_id: u16,
        version_number: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HidpCaps {
        usage: u16,
        usage_page: u16,
        input_report_byte_length: u16,
        output_report_byte_length: u16,
        feature_report_byte_length: u16,
        reserved: [u16; 17],
        number_link_collection_nodes: u16,
        number_input_button_caps: u16,
        number_input_value_caps: u16,
        number_input_data_indices: u16,
        number_output_button_caps: u16,
        number_output_value_caps: u16,
        number_output_data_indices: u16,
        number_feature_button_caps: u16,
        number_feature_value_caps: u16,
        number_feature_data_indices: u16,
    }

    #[repr(C)]
    struct BluetoothFindRadioParams {
        dw_size: u32,
    }

    #[link(name = "hid")]
    extern "system" {
        fn HidD_GetHidGuid(hid_guid: *mut Guid);
        fn HidD_GetAttributes(hid_dev: Handle, attrs: *mut HiddAttributes) -> i32;
        fn HidD_GetPreparsedData(hid_dev: Handle, pp: *mut *mut c_void) -> i32;
        fn HidD_FreePreparsedData(pp: *mut c_void) -> i32;
        fn HidD_GetFeature(hid_dev: Handle, buf: *mut u8, len: u32) -> i32;
        fn HidD_SetFeature(hid_dev: Handle, buf: *const u8, len: u32) -> i32;
        fn HidD_GetProductString(hid_dev: Handle, buf: *mut u16, byte_len: u32) -> i32;
        fn HidP_GetCaps(pp: *mut c_void, caps: *mut HidpCaps) -> i32;
        fn HidP_GetValueCaps(rep_type: i32, caps: *mut u8, len: *mut u16, pp: *mut c_void) -> i32;
        fn HidP_GetButtonCaps(rep_type: i32, caps: *mut u8, len: *mut u16, pp: *mut c_void) -> i32;
    }

    #[link(name = "cfgmgr32")]
    extern "system" {
        fn CM_Get_Device_Interface_List_SizeW(
            len: *mut u32,
            class_guid: *const Guid,
            dev_id: *const u16,
            flags: u32,
        ) -> u32;
        fn CM_Get_Device_Interface_ListW(
            class_guid: *const Guid,
            dev_id: *const u16,
            buf: *mut u16,
            buf_len: u32,
            flags: u32,
        ) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sec: *const c_void,
            disp: u32,
            flags: u32,
            tmpl: Handle,
        ) -> Handle;
        fn ReadFile(
            h: Handle,
            buf: *mut u8,
            len: u32,
            read: *mut u32,
            ovl: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h: Handle,
            buf: *const u8,
            len: u32,
            written: *mut u32,
            ovl: *mut c_void,
        ) -> i32;
        fn DeviceIoControl(
            h: Handle,
            code: u32,
            in_buf: *const c_void,
            in_size: u32,
            out_buf: *mut c_void,
            out_size: u32,
            returned: *mut u32,
            ovl: *mut c_void,
        ) -> i32;
        fn CloseHandle(h: Handle) -> i32;
        fn CancelIoEx(h: Handle, ovl: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "bthprops")]
    extern "system" {
        fn BluetoothFindFirstRadio(
            params: *const BluetoothFindRadioParams,
            radio: *mut Handle,
        ) -> Handle;
        fn BluetoothFindNextRadio(find: Handle, radio: *mut Handle) -> i32;
        fn BluetoothFindRadioClose(find: Handle) -> i32;
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn instance_id_from_hid_path(path: &str) -> String {
        let stripped = path.trim_start_matches(r"\\?\");
        let without_guid = match stripped.rfind("#{") {
            Some(idx) => &stripped[..idx],
            None => stripped,
        };
        without_guid.replace('#', r"\").to_ascii_uppercase()
    }

    fn is_virtual_usbip_path(path: &str) -> bool {
        let up = path.to_ascii_uppercase();
        up.contains("USBIP") || up.contains("VHCI")
    }

    fn enumerate_hid_paths() -> Vec<String> {
        let mut guid = Guid::default();
        unsafe { HidD_GetHidGuid(&mut guid) };
        let mut len = 0u32;
        let cr = unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut len, &guid, std::ptr::null(), 0)
        };
        if cr != 0 || len <= 1 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        let cr2 = unsafe {
            CM_Get_Device_Interface_ListW(&guid, std::ptr::null(), buf.as_mut_ptr(), len, 0)
        };
        if cr2 != 0 {
            return Vec::new();
        }
        let mut paths = Vec::new();
        for slice in buf.split(|&c| c == 0) {
            if !slice.is_empty() {
                paths.push(String::from_utf16_lossy(slice));
            }
        }
        paths
    }

    pub struct WinHidDevice {
        info: DiscoveredController,
        write_handle: Handle,
        read_handle: Handle,
        write_lock: Mutex<()>,
    }

    unsafe impl Send for WinHidDevice {}
    unsafe impl Sync for WinHidDevice {}

    impl WinHidDevice {
        pub fn enumerate() -> Vec<DiscoveredController> {
            let mut out = Vec::new();
            for path in enumerate_hid_paths() {
                let w = wide_nul(&path);
                let h = unsafe {
                    CreateFileW(
                        w.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        std::ptr::null(),
                        OPEN_EXISTING,
                        0,
                        std::ptr::null_mut(),
                    )
                };
                if h == INVALID_HANDLE_VALUE || h.is_null() {
                    continue;
                }
                let mut attrs = HiddAttributes {
                    size: std::mem::size_of::<HiddAttributes>() as u32,
                    vendor_id: 0,
                    product_id: 0,
                    version_number: 0,
                };
                let ok_attr = unsafe { HidD_GetAttributes(h, &mut attrs) != 0 };
                if !ok_attr
                    || attrs.vendor_id != SONY_VID
                    || (attrs.product_id != DUALSENSE_PID && attrs.product_id != DUALSENSE_EDGE_PID)
                {
                    unsafe { CloseHandle(h) };
                    continue;
                }

                let mut pp: *mut c_void = std::ptr::null_mut();
                if unsafe { HidD_GetPreparsedData(h, &mut pp) == 0 } || pp.is_null() {
                    unsafe { CloseHandle(h) };
                    continue;
                }

                let mut caps: HidpCaps = unsafe { std::mem::zeroed() };
                unsafe { HidP_GetCaps(pp, &mut caps) };

                let mut out_ids = BTreeSet::<u8>::new();
                collect_ids(pp, caps.number_output_value_caps, HidP_GetValueCaps, &mut out_ids);
                collect_ids(pp, caps.number_output_button_caps, HidP_GetButtonCaps, &mut out_ids);
                unsafe { HidD_FreePreparsedData(pp) };

                let mut name_buf = [0u16; 128];
                let product_name = if unsafe {
                    HidD_GetProductString(h, name_buf.as_mut_ptr(), (name_buf.len() * 2) as u32) != 0
                } {
                    let end = name_buf.iter().position(|&c| c == 0).unwrap_or(name_buf.len());
                    String::from_utf16_lossy(&name_buf[..end])
                } else if attrs.product_id == DUALSENSE_EDGE_PID {
                    "DualSense Edge Wireless Controller".into()
                } else {
                    "DualSense Wireless Controller".into()
                };

                unsafe { CloseHandle(h) };

                let is_bt = caps.input_report_byte_length >= 78 || out_ids.contains(&0x31);
                let is_virtual = !is_bt && is_virtual_usbip_path(&path);
                let instance_id = instance_id_from_hid_path(&path);

                out.push(DiscoveredController {
                    path,
                    instance_id,
                    pid: attrs.product_id,
                    product_name,
                    is_bluetooth: is_bt,
                    is_virtual_usbip: is_virtual,
                    input_len: caps.input_report_byte_length as usize,
                    output_len: caps.output_report_byte_length as usize,
                    feature_len: caps.feature_report_byte_length as usize,
                });
            }
            out
        }

        pub fn open(info: DiscoveredController) -> io::Result<Self> {
            let w = wide_nul(&info.path);
            let write_handle = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if write_handle == INVALID_HANDLE_VALUE || write_handle.is_null() {
                return Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }));
            }
            let read_handle = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if read_handle == INVALID_HANDLE_VALUE || read_handle.is_null() {
                let err = unsafe { GetLastError() as i32 };
                unsafe { CloseHandle(write_handle) };
                return Err(io::Error::from_raw_os_error(err));
            }
            Ok(Self {
                info,
                write_handle,
                read_handle,
                write_lock: Mutex::new(()),
            })
        }

        pub fn cancel_pending_reads(&self) {
            unsafe {
                CancelIoEx(self.read_handle, std::ptr::null_mut());
            }
        }
    }

    fn collect_ids(
        pp: *mut c_void,
        count: u16,
        f: unsafe extern "system" fn(i32, *mut u8, *mut u16, *mut c_void) -> i32,
        out: &mut BTreeSet<u8>,
    ) {
        if count == 0 {
            return;
        }
        let mut buf = vec![0u8; (count as usize) * CAPS_STRUCT_SIZE];
        let mut n = count;
        if unsafe { f(HIDP_OUTPUT, buf.as_mut_ptr(), &mut n, pp) } == HIDP_STATUS_SUCCESS {
            for i in 0..(n as usize) {
                out.insert(buf[i * CAPS_STRUCT_SIZE + CAPS_REPORT_ID_OFFSET]);
            }
        }
    }

    impl PhysicalDualSense for WinHidDevice {
        fn info(&self) -> &DiscoveredController {
            &self.info
        }

        fn get_feature(&self, report_id: u8) -> Option<Vec<u8>> {
            let len = self.info.feature_len.max(64);
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            let _g = self.write_lock.lock().ok()?;
            let ok = unsafe { HidD_GetFeature(self.write_handle, buf.as_mut_ptr(), len as u32) != 0 };
            if ok { Some(buf) } else { None }
        }

        fn set_feature(&self, report: &[u8]) -> io::Result<()> {
            let len = self.info.feature_len.max(report.len());
            let mut buf = vec![0u8; len];
            buf[..report.len()].copy_from_slice(report);
            let _g = self.write_lock.lock().map_err(|_| io::Error::other("lock"))?;
            let ok = unsafe { HidD_SetFeature(self.write_handle, buf.as_ptr(), len as u32) != 0 };
            if ok {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }))
            }
        }

        fn read_input(&self) -> io::Result<Vec<u8>> {
            let len = self.info.input_len.max(78);
            let mut buf = vec![0u8; len];
            let mut got = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.read_handle,
                    buf.as_mut_ptr(),
                    len as u32,
                    &mut got,
                    std::ptr::null_mut(),
                ) != 0
            };
            if ok {
                buf.truncate(got as usize);
                Ok(buf)
            } else {
                Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }))
            }
        }

        fn write_output(&self, report: &[u8]) -> io::Result<()> {
            let len = self.info.output_len.max(report.len());
            let mut buf = vec![0u8; len];
            buf[..report.len()].copy_from_slice(report);
            let mut written = 0u32;
            let _g = self.write_lock.lock().map_err(|_| io::Error::other("lock"))?;
            let ok = unsafe {
                WriteFile(
                    self.write_handle,
                    buf.as_ptr(),
                    len as u32,
                    &mut written,
                    std::ptr::null_mut(),
                ) != 0
            };
            if ok {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }))
            }
        }

        fn power_off_bt(&self, bt_mac_u64: u64) -> bool {
            let feat = encode_power_off_feature_0x08();
            if self.set_feature(&feat).is_ok() {
                return true;
            }
            if bt_mac_u64 == 0 {
                return false;
            }
            let params = BluetoothFindRadioParams {
                dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32,
            };
            let mut radio: Handle = std::ptr::null_mut();
            let find = unsafe { BluetoothFindFirstRadio(&params, &mut radio) };
            if find.is_null() {
                return false;
            }
            let mut ok = false;
            loop {
                let mut returned = 0u32;
                let res = unsafe {
                    DeviceIoControl(
                        radio,
                        IOCTL_BTH_DISCONNECT_DEVICE,
                        &bt_mac_u64 as *const u64 as *const c_void,
                        std::mem::size_of::<u64>() as u32,
                        std::ptr::null_mut(),
                        0,
                        &mut returned,
                        std::ptr::null_mut(),
                    ) != 0
                };
                unsafe { CloseHandle(radio) };
                if res {
                    ok = true;
                    break;
                }
                if unsafe { BluetoothFindNextRadio(find, &mut radio) == 0 } {
                    break;
                }
            }
            unsafe { BluetoothFindRadioClose(find) };
            ok
        }
    }

    impl Drop for WinHidDevice {
        fn drop(&mut self) {
            unsafe {
                CancelIoEx(self.read_handle, std::ptr::null_mut());
                CloseHandle(self.read_handle);
                CloseHandle(self.write_handle);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub struct WinHidDevice {
        info: DiscoveredController,
    }

    impl WinHidDevice {
        pub fn enumerate() -> Vec<DiscoveredController> {
            Vec::new()
        }
        pub fn open(_info: DiscoveredController) -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "WinHidDevice requires Windows",
            ))
        }
        pub fn cancel_pending_reads(&self) {}
    }

    impl PhysicalDualSense for WinHidDevice {
        fn info(&self) -> &DiscoveredController {
            &self.info
        }
        fn get_feature(&self, _report_id: u8) -> Option<Vec<u8>> {
            None
        }
        fn set_feature(&self, _report: &[u8]) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "not Windows"))
        }
        fn read_input(&self) -> io::Result<Vec<u8>> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "not Windows"))
        }
        fn write_output(&self, _report: &[u8]) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::Unsupported, "not Windows"))
        }
        fn power_off_bt(&self, _bt_mac_u64: u64) -> bool {
            let _ = encode_power_off_feature_0x08();
            false
        }
    }
}

pub use imp::WinHidDevice;
