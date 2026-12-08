//! Native Win32 HID driver interface for Sony DualSense (0x0CE6) & DualSense Edge (0x0DF2)
//! plus zero-dependency Windows Bluetooth radio hardware & co-connected device diagnostics.
//!
//! Uses separate Read, Overlapped Write (bounded 45 ms timeout), and Sync Control handles so
//! blocking `ReadFile` input reads never serialize time-critical Bluetooth audio/haptics/trigger
//! `WriteFile` packets, and RF fades never freeze shutdown or BT TX indefinitely.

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

/// Hardware & active-link profile of the PC's local Bluetooth radio serving DualSense.
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct BluetoothRadioProfile {
    pub found: bool,
    pub name: String,
    pub vendor_name: String,
    pub manufacturer_id: u16,
    pub lmp_version: Option<u8>,
    pub lmp_subversion: u16,
    pub hardware_id: String,
    pub driver_provider: String,
    pub is_usb: bool,
    pub is_usb3_hub: bool,
    pub is_fake_csr: bool,
    pub is_budget_usb_dongle: bool,
    pub co_connected_devices: u32,
    pub co_connected_audio: u32,
    pub missing_edr_5slot: bool,
}

impl BluetoothRadioProfile {
    #[allow(dead_code)]
    pub fn bt_spec_label(&self) -> String {
        match self.lmp_version {
            Some(v) if v <= 5 => format!("BT 2.x/3.0 (LMP {v})"),
            Some(6) => "BT 4.0 (LMP 6)".to_string(),
            Some(7) => "BT 4.1 (LMP 7)".to_string(),
            Some(8) => "BT 4.2 (LMP 8)".to_string(),
            Some(9) => "BT 5.0 (LMP 9)".to_string(),
            Some(10) => "BT 5.1 (LMP 10)".to_string(),
            Some(11) => "BT 5.2 (LMP 11)".to_string(),
            Some(12) => "BT 5.3 (LMP 12)".to_string(),
            Some(13) => "BT 5.4 (LMP 13)".to_string(),
            Some(14) => "BT 6.0 (LMP 14)".to_string(),
            Some(v) => format!("BT 6+ (LMP {v})"),
            None => "BT ?".to_string(),
        }
    }

    #[allow(dead_code)]
    pub fn is_legacy_spec(&self) -> bool {
        matches!(self.lmp_version, Some(v) if v <= 8)
    }

    #[allow(dead_code)]
    pub fn is_modern_spec(&self) -> bool {
        matches!(self.lmp_version, Some(v) if v >= 11)
    }
}

#[allow(dead_code)]
pub fn bt_vendor_name(mfg: u16) -> &'static str {
    match mfg {
        2 => "Intel",
        10 => "CSR / Qualcomm",
        15 => "Broadcom",
        29 => "Qualcomm",
        70 => "MediaTek",
        72 => "Marvell",
        76 => "Apple",
        93 => "Realtek",
        992 => "Actions (Budget)",
        2279 => "Barrot (CSR Clone)",
        0 => "Unknown",
        _ => "Bluetooth Radio",
    }
}

pub trait PhysicalDualSense: Send + Sync {
    fn info(&self) -> &DiscoveredController;
    fn get_feature(&self, report_id: u8) -> Option<Vec<u8>>;
    fn set_feature(&self, report: &[u8]) -> io::Result<()>;
    #[allow(dead_code)]
    fn read_input(&self) -> io::Result<Vec<u8>>;
    fn read_input_into(&self, buf: &mut [u8]) -> io::Result<usize> {
        let v = self.read_input()?;
        let n = v.len().min(buf.len());
        buf[..n].copy_from_slice(&v[..n]);
        Ok(n)
    }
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
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = (-1isize) as Handle;

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const ERROR_IO_PENDING: u32 = 997;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;
    const WRITE_TIMEOUT_MS: u32 = 45;

    const HIDP_OUTPUT: i32 = 1;
    const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
    const CAPS_STRUCT_SIZE: usize = 72;
    const CAPS_REPORT_ID_OFFSET: usize = 2;

    const IOCTL_BTH_GET_LOCAL_INFO: u32 = 0x0041_0000;
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

    const CR_SUCCESS: u32 = 0;
    const CR_BUFFER_SMALL: u32 = 0x0000_001A;
    const DEVPROP_TYPE_BYTE: u32 = 0x0000_0003;
    const DEVPROP_TYPE_UINT16: u32 = 0x0000_0005;
    const DEVPROP_TYPE_UINT32: u32 = 0x0000_0007;
    const DEVPROP_TYPE_STRING: u32 = 0x0000_0012;
    const DEVPROP_TYPE_STRING_LIST: u32 = 0x0000_2012;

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
    struct DevPropKey {
        fmtid: Guid,
        pid: u32,
    }

    // Verified against Windows SDK & MinGW bthdef.h / devpkey.h
    const GUID_BTHPORT_DEVICE_INTERFACE: Guid = Guid {
        data1: 0x0850_302A,
        data2: 0xB344,
        data3: 0x4FDA,
        data4: [0x9B, 0xE9, 0x90, 0x57, 0x6B, 0x8D, 0x46, 0xF0],
    };
    const DEVPKEY_DEVICE_INSTANCE_ID: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0x78C3_4FC8,
            data2: 0x104A,
            data3: 0x4ACA,
            data4: [0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57],
        },
        pid: 256,
    };
    const DEVPKEY_BLUETOOTH_RADIO_LMP_VERSION: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0xA92F_26CA,
            data2: 0xEDA7,
            data3: 0x4B1D,
            data4: [0x9D, 0xB2, 0x27, 0xB6, 0x8A, 0xA5, 0xA2, 0xEB],
        },
        pid: 4,
    };
    const DEVPKEY_DEVICE_DRIVER_DESC: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0xA8B8_65DD,
            data2: 0x2E3D,
            data3: 0x4094,
            data4: [0xAD, 0x97, 0xE5, 0x93, 0xA7, 0x0C, 0x75, 0xD6],
        },
        pid: 4,
    };
    const DEVPKEY_DEVICE_DRIVER_PROVIDER: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0xA8B8_65DD,
            data2: 0x2E3D,
            data3: 0x4094,
            data4: [0xAD, 0x97, 0xE5, 0x93, 0xA7, 0x0C, 0x75, 0xD6],
        },
        pid: 9,
    };
    const DEVPKEY_DEVICE_HARDWARE_IDS: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0xA45C_254E,
            data2: 0xDF1C,
            data3: 0x4EFD,
            data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
        },
        pid: 3,
    };
    const DEVPKEY_DEVICE_ENUMERATOR_NAME: DevPropKey = DevPropKey {
        fmtid: Guid {
            data1: 0xA45C_254E,
            data2: 0xDF1C,
            data3: 0x4EFD,
            data4: [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
        },
        pid: 24,
    };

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
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: Handle,
    }

    #[repr(C)]
    struct BluetoothFindRadioParams {
        dw_size: u32,
    }

    // Verified 520 bytes pure #[repr(C)] (bluetoothapis.h)
    #[repr(C)]
    struct BluetoothRadioInfo {
        dw_size: u32,
        address: u64,
        sz_name: [u16; 248],
        ul_class_of_device: u32,
        lmp_subversion: u16,
        manufacturer: u16,
    }

    #[repr(C)]
    struct BluetoothDeviceSearchParams {
        dw_size: u32,
        f_return_authenticated: i32,
        f_return_remembered: i32,
        f_return_unknown: i32,
        f_return_connected: i32,
        f_issue_inquiry: i32,
        c_timeout_multiplier: u8,
        h_radio: Handle,
    }

    #[repr(C)]
    struct SystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    // Verified 560 bytes pure #[repr(C)] (bluetoothapis.h)
    #[repr(C)]
    struct BluetoothDeviceInfo {
        dw_size: u32,
        address: u64,
        ul_class_of_device: u32,
        f_connected: i32,
        f_remembered: i32,
        f_authenticated: i32,
        st_last_seen: SystemTime,
        st_last_used: SystemTime,
        sz_name: [u16; 248],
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
        fn HidD_GetSerialNumberString(hid_dev: Handle, buf: *mut u16, byte_len: u32) -> i32;
        fn HidD_SetNumInputBuffers(hid_dev: Handle, number_buffers: u32) -> i32;
        fn HidD_FlushQueue(hid_dev: Handle) -> i32;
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
        fn CM_Get_Device_Interface_PropertyW(
            psz_device_interface: *const u16,
            property_key: *const DevPropKey,
            property_type: *mut u32,
            property_buffer: *mut u8,
            property_buffer_size: *mut u32,
            ul_flags: u32,
        ) -> u32;
        fn CM_Locate_DevNodeW(
            pdn_dev_inst: *mut u32,
            p_device_id: *const u16,
            ul_flags: u32,
        ) -> u32;
        fn CM_Get_DevNode_PropertyW(
            dn_dev_inst: u32,
            property_key: *const DevPropKey,
            property_type: *mut u32,
            property_buffer: *mut u8,
            property_buffer_size: *mut u32,
            ul_flags: u32,
        ) -> u32;
        fn CM_Get_Parent(pdn_dev_inst: *mut u32, dn_dev_inst: u32, ul_flags: u32) -> u32;
        fn CM_Get_Device_IDW(
            dn_dev_inst: u32,
            buffer: *mut u16,
            buffer_len: u32,
            ul_flags: u32,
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
        fn CreateEventW(
            sec: *const c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> Handle;
        fn ResetEvent(h: Handle) -> i32;
        fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
        fn GetOverlappedResult(
            h: Handle,
            ovl: *mut Overlapped,
            transferred: *mut u32,
            wait: i32,
        ) -> i32;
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
        fn BluetoothGetRadioInfo(h_radio: Handle, p_radio_info: *mut BluetoothRadioInfo) -> u32;
        fn BluetoothFindFirstDevice(
            pbtsp: *const BluetoothDeviceSearchParams,
            pbtdi: *mut BluetoothDeviceInfo,
        ) -> Handle;
        fn BluetoothFindNextDevice(h_find: Handle, pbtdi: *mut BluetoothDeviceInfo) -> i32;
        fn BluetoothFindDeviceClose(h_find: Handle) -> i32;
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn utf16_z_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn instance_id_from_hid_path(path: &str) -> String {
        let stripped = path.trim_start_matches(r"\\?\");
        let without_guid = match stripped.rfind("#{") {
            Some(idx) => &stripped[..idx],
            None => stripped,
        };
        without_guid.replace('#', r"\").to_ascii_uppercase()
    }

    fn is_virtual_usbip_path(path: &str, serial: &str) -> bool {
        if serial.starts_with("DSB-DS5-") || serial.starts_with("DSB-EDGE-") {
            return true;
        }
        let up = path.to_ascii_uppercase();
        up.contains("USBIP") || up.contains("VHCI")
    }

    fn enumerate_interface_paths(guid: &Guid) -> Vec<String> {
        let mut len = 0u32;
        let cr = unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, guid, null(), 0) };
        if cr != CR_SUCCESS || len <= 1 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        let cr2 = unsafe {
            CM_Get_Device_Interface_ListW(guid, null(), buf.as_mut_ptr(), len, 0)
        };
        if cr2 != CR_SUCCESS {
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

    fn cm_get_interface_string(iface_path: &str, key: &DevPropKey) -> Option<String> {
        let w = wide_nul(iface_path);
        let mut prop_type = 0u32;
        let mut size = 0u32;
        let cr = unsafe {
            CM_Get_Device_Interface_PropertyW(
                w.as_ptr(),
                key,
                &mut prop_type,
                null_mut(),
                &mut size,
                0,
            )
        };
        if (cr != CR_BUFFER_SMALL && cr != CR_SUCCESS) || size < 2 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let cr2 = unsafe {
            CM_Get_Device_Interface_PropertyW(
                w.as_ptr(),
                key,
                &mut prop_type,
                buf.as_mut_ptr(),
                &mut size,
                0,
            )
        };
        if cr2 != CR_SUCCESS || prop_type != DEVPROP_TYPE_STRING {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if prop_type == DEVPROP_TYPE_STRING_LIST {
            let joined: Vec<String> = u16s
                .split(|&c| c == 0)
                .filter(|seg| !seg.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
            if joined.is_empty() {
                None
            } else {
                Some(joined.join(";"))
            }
        } else {
            Some(utf16_z_to_string(&u16s))
        }
    }

    fn cm_get_devnode_string(devnode: u32, key: &DevPropKey) -> Option<String> {
        let mut prop_type = 0u32;
        let mut size = 0u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(devnode, key, &mut prop_type, null_mut(), &mut size, 0)
        };
        if (cr != CR_BUFFER_SMALL && cr != CR_SUCCESS) || size < 2 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let cr2 = unsafe {
            CM_Get_DevNode_PropertyW(devnode, key, &mut prop_type, buf.as_mut_ptr(), &mut size, 0)
        };
        if cr2 != CR_SUCCESS
            || (prop_type != DEVPROP_TYPE_STRING && prop_type != DEVPROP_TYPE_STRING_LIST)
        {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        if prop_type == DEVPROP_TYPE_STRING_LIST {
            let joined: Vec<String> = u16s
                .split(|&c| c == 0)
                .filter(|seg| !seg.is_empty())
                .map(String::from_utf16_lossy)
                .collect();
            if joined.is_empty() {
                None
            } else {
                Some(joined.join(";"))
            }
        } else {
            Some(utf16_z_to_string(&u16s))
        }
    }

    fn cm_get_devnode_u8(devnode: u32, key: &DevPropKey) -> Option<u8> {
        let mut prop_type = 0u32;
        let mut buf = [0u8; 8];
        let mut size = buf.len() as u32;
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(devnode, key, &mut prop_type, buf.as_mut_ptr(), &mut size, 0)
        };
        if cr == CR_SUCCESS
            && size >= 1
            && matches!(
                prop_type,
                DEVPROP_TYPE_BYTE | DEVPROP_TYPE_UINT16 | DEVPROP_TYPE_UINT32
            )
        {
            Some(buf[0])
        } else {
            None
        }
    }

    fn cm_device_id(devnode: u32) -> Option<String> {
        let mut buf = [0u16; 260];
        let cr = unsafe { CM_Get_Device_IDW(devnode, buf.as_mut_ptr(), buf.len() as u32, 0) };
        if cr == CR_SUCCESS {
            Some(utf16_z_to_string(&buf))
        } else {
            None
        }
    }

    /// Walks up the PnP tree from `active_hid_instance_id` to find which radio DEVINST owns the DualSense.
    fn collect_ancestors(instance_id: &str) -> Vec<u32> {
        let mut out = Vec::new();
        let w = wide_nul(instance_id);
        let mut cur = 0u32;
        if unsafe { CM_Locate_DevNodeW(&mut cur, w.as_ptr(), 0) } != CR_SUCCESS {
            return out;
        }
        out.push(cur);
        for _ in 0..8 {
            let mut parent = 0u32;
            if unsafe { CM_Get_Parent(&mut parent, cur, 0) } != CR_SUCCESS || parent == 0 {
                break;
            }
            out.push(parent);
            cur = parent;
        }
        out
    }

    /// Probes the PC's local Bluetooth radio (hardware spec, LMP version, vendor, fake-CSR detection,
    /// USB 3.0 hub check, and co-connected Bluetooth audio/HID devices) using zero external crates.
    pub fn probe_bluetooth_radio(
        active_hid_instance_id: Option<&str>,
        controller_bt_mac: u64,
    ) -> BluetoothRadioProfile {
        let ancestors = active_hid_instance_id
            .map(collect_ancestors)
            .unwrap_or_default();
        let paths = enumerate_interface_paths(&GUID_BTHPORT_DEVICE_INTERFACE);

        let mut best: Option<(bool, BluetoothRadioProfile)> = None;

        for iface_path in &paths {
            let mut prof = BluetoothRadioProfile {
                found: true,
                ..Default::default()
            };
            let mut radio_devnode = 0u32;
            let mut matched_controller = false;

            if let Some(inst_id) = cm_get_interface_string(iface_path, &DEVPKEY_DEVICE_INSTANCE_ID)
            {
                let w_id = wide_nul(&inst_id);
                if unsafe { CM_Locate_DevNodeW(&mut radio_devnode, w_id.as_ptr(), 0) } == CR_SUCCESS
                {
                    if ancestors.contains(&radio_devnode) {
                        matched_controller = true;
                    }
                    prof.lmp_version =
                        cm_get_devnode_u8(radio_devnode, &DEVPKEY_BLUETOOTH_RADIO_LMP_VERSION);
                    if let Some(desc) = cm_get_devnode_string(radio_devnode, &DEVPKEY_DEVICE_DRIVER_DESC)
                    {
                        prof.name = desc;
                    }
                    if let Some(prov) =
                        cm_get_devnode_string(radio_devnode, &DEVPKEY_DEVICE_DRIVER_PROVIDER)
                    {
                        prof.driver_provider = prov;
                    }
                    if let Some(hwid) =
                        cm_get_devnode_string(radio_devnode, &DEVPKEY_DEVICE_HARDWARE_IDS)
                    {
                        prof.hardware_id = hwid.to_ascii_uppercase();
                    }
                    if let Some(en) =
                        cm_get_devnode_string(radio_devnode, &DEVPKEY_DEVICE_ENUMERATOR_NAME)
                    {
                        prof.is_usb = en.eq_ignore_ascii_case("USB");
                    }
                    // Inspect parent USB controller/hub for USB 3.0 xHCI proximity
                    if prof.is_usb {
                        let mut p = radio_devnode;
                        for _ in 0..2 {
                            let mut next = 0u32;
                            if unsafe { CM_Get_Parent(&mut next, p, 0) } != CR_SUCCESS || next == 0
                            {
                                break;
                            }
                            if let Some(pid) = cm_device_id(next) {
                                let up = pid.to_ascii_uppercase();
                                if up.contains("ROOT_HUB30") || up.contains("USBXHCI") {
                                    prof.is_usb3_hub = true;
                                }
                            }
                            if let Some(pdesc) =
                                cm_get_devnode_string(next, &DEVPKEY_DEVICE_DRIVER_DESC)
                            {
                                let up = pdesc.to_ascii_uppercase();
                                if up.contains("USB 3.") || up.contains("XHCI") {
                                    prof.is_usb3_hub = true;
                                }
                            }
                            p = next;
                        }
                    }
                }
            }

            // Open the exact radio handle for BluetoothGetRadioInfo + IOCTL + connected devices
            let w_iface = wide_nul(iface_path);
            let mut h_radio = unsafe {
                CreateFileW(
                    w_iface.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    0,
                    null_mut(),
                )
            };
            if h_radio == INVALID_HANDLE_VALUE || h_radio.is_null() {
                h_radio = unsafe {
                    CreateFileW(
                        w_iface.as_ptr(),
                        GENERIC_READ,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        null(),
                        OPEN_EXISTING,
                        0,
                        null_mut(),
                    )
                };
            }
            if h_radio == INVALID_HANDLE_VALUE || h_radio.is_null() {
                h_radio = unsafe {
                    CreateFileW(
                        w_iface.as_ptr(),
                        0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        null(),
                        OPEN_EXISTING,
                        0,
                        null_mut(),
                    )
                };
            }
            if h_radio != INVALID_HANDLE_VALUE && !h_radio.is_null() {
                enrich_profile_from_radio_handle(h_radio, controller_bt_mac, &mut prof);
                unsafe { CloseHandle(h_radio) };
            }

            classify_adapter_fingerprints(&mut prof);

            let replace = match &best {
                None => true,
                Some((prev_matched, _)) => matched_controller && !*prev_matched,
            };
            if replace {
                best = Some((matched_controller, prof));
            }
            if matched_controller {
                break;
            }
        }

        // Fallback via BluetoothFindFirstRadio if cfgmgr32 interface enumeration returned nothing
        // OR if CreateFileW failed to enrich manufacturer_id on the discovered interface
        if best.as_ref().map(|(_, p)| p.manufacturer_id == 0).unwrap_or(true) {
            let params = BluetoothFindRadioParams {
                dw_size: std::mem::size_of::<BluetoothFindRadioParams>() as u32,
            };
            let mut h_radio: Handle = null_mut();
            let find = unsafe { BluetoothFindFirstRadio(&params, &mut h_radio) };
            if !find.is_null() {
                if !h_radio.is_null() {
                    let mut prof = best.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
                    prof.found = true;
                    enrich_profile_from_radio_handle(h_radio, controller_bt_mac, &mut prof);
                    classify_adapter_fingerprints(&mut prof);
                    unsafe { CloseHandle(h_radio) };
                    let prev_matched = best.as_ref().map(|(m, _)| *m).unwrap_or(false);
                    best = Some((prev_matched, prof));
                }
                unsafe { BluetoothFindRadioClose(find) };
            }
        }

        best.map(|(_, p)| p).unwrap_or_default()
    }

    fn enrich_profile_from_radio_handle(
        h_radio: Handle,
        controller_bt_mac: u64,
        prof: &mut BluetoothRadioProfile,
    ) {
        let mut rinfo: BluetoothRadioInfo = unsafe { std::mem::zeroed() };
        rinfo.dw_size = std::mem::size_of::<BluetoothRadioInfo>() as u32;
        if unsafe { BluetoothGetRadioInfo(h_radio, &mut rinfo) } == 0 {
            prof.manufacturer_id = rinfo.manufacturer;
            prof.lmp_subversion = rinfo.lmp_subversion;
            prof.vendor_name = bt_vendor_name(rinfo.manufacturer).to_string();
            if prof.name.is_empty() {
                let n = utf16_z_to_string(&rinfo.sz_name);
                if !n.is_empty() {
                    prof.name = n;
                }
            }
        }

        // Self-verifying IOCTL_BTH_GET_LOCAL_INFO tail parser (immune to 284B vs 292B struct packing!)
        let mut buf = [0u8; 512];
        let mut returned = 0u32;
        let ok_ioctl = unsafe {
            DeviceIoControl(
                h_radio,
                IOCTL_BTH_GET_LOCAL_INFO,
                null(),
                0,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                &mut returned,
                null_mut(),
            ) != 0
        };
        if ok_ioctl && (returned == 284 || returned == 292) {
            let tail = &buf[(returned as usize) - 16..returned as usize];
            let lmp_features = u64::from_le_bytes(tail[3..11].try_into().unwrap_or([0; 8]));
            let mfg = u16::from_le_bytes([tail[11], tail[12]]);
            let sub = u16::from_le_bytes([tail[13], tail[14]]);
            let lmp_ver = tail[15];
            let verified = (prof.manufacturer_id == 0 || mfg == prof.manufacturer_id)
                && (prof.lmp_subversion == 0 || sub == prof.lmp_subversion);
            if verified {
                if prof.lmp_version.is_none() && lmp_ver > 0 {
                    prof.lmp_version = Some(lmp_ver);
                }
                if prof.manufacturer_id == 0 && mfg != 0 {
                    prof.manufacturer_id = mfg;
                    prof.vendor_name = bt_vendor_name(mfg).to_string();
                }
                // Bits 25 (EDR 2M), 26 (EDR 3M), 39 (3-slot EDR), 40 (5-slot EDR)
                let has_edr = (lmp_features & ((1u64 << 25) | (1u64 << 26))) != 0;
                let has_5slot = (lmp_features & (1u64 << 40)) != 0;
                if lmp_features != 0 && (!has_edr || !has_5slot) {
                    prof.missing_edr_5slot = true;
                }
            }
        }

        // Count other actively connected Bluetooth devices sharing this radio (<1 ms, zero RF scan)
        let sp = BluetoothDeviceSearchParams {
            dw_size: std::mem::size_of::<BluetoothDeviceSearchParams>() as u32,
            f_return_authenticated: 0,
            f_return_remembered: 0,
            f_return_unknown: 0,
            f_return_connected: 1,
            f_issue_inquiry: 0,
            c_timeout_multiplier: 0,
            h_radio,
        };
        let mut dev: BluetoothDeviceInfo = unsafe { std::mem::zeroed() };
        dev.dw_size = std::mem::size_of::<BluetoothDeviceInfo>() as u32;
        let find = unsafe { BluetoothFindFirstDevice(&sp, &mut dev) };
        if !find.is_null() {
            loop {
                if dev.f_connected != 0 {
                    let is_our_pad = controller_bt_mac != 0 && dev.address == controller_bt_mac;
                    if !is_our_pad {
                        prof.co_connected_devices = prof.co_connected_devices.saturating_add(1);
                        let major_class = (dev.ul_class_of_device >> 8) & 0x1F;
                        if major_class == 0x04 {
                            // Major Device Class 0x04 = Audio/Video (A2DP headphones, headsets, speakers)
                            prof.co_connected_audio = prof.co_connected_audio.saturating_add(1);
                        }
                    }
                }
                if unsafe { BluetoothFindNextDevice(find, &mut dev) } == 0 {
                    break;
                }
            }
            unsafe { BluetoothFindDeviceClose(find) };
        }
    }

    fn classify_adapter_fingerprints(prof: &mut BluetoothRadioProfile) {
        let hw = &prof.hardware_id;
        let is_csr_vid = hw.contains("VID_0A12&PID_0001");
        let fake_sub = matches!(
            prof.lmp_subversion,
            0x22BB | 0x0C5C | 0x0811 | 0x0000 | 0x1000
        );
        // Genuine CSR8510 A10 is strictly BT 4.0 (LMP 6); Barrot/Actions clones spoof VID_0A12 or claim BT 5.0+
        if prof.manufacturer_id == 2279
            || prof.manufacturer_id == 992
            || hw.contains("VID_10D7&PID_B012")
            || hw.contains("VID_33FA&PID_0001")
            || (is_csr_vid && (fake_sub || matches!(prof.lmp_version, Some(v) if v >= 9)))
            || (prof.manufacturer_id == 10 && matches!(prof.lmp_version, Some(v) if v >= 9))
        {
            prof.is_fake_csr = true;
        }
        // Budget Realtek RTL8761B/BU USB 5.0 nano dongles (sensitive to rear USB 3.0 placement)
        if hw.contains("VID_2357&PID_0604")
            || hw.contains("VID_0B05&PID_190E")
            || hw.contains("VID_0BDA&PID_8771")
            || hw.contains("VID_0BDA&PID_A725")
        {
            prof.is_budget_usb_dongle = true;
        }
        if prof.vendor_name.is_empty() {
            prof.vendor_name = bt_vendor_name(prof.manufacturer_id).to_string();
        }
        if prof.name.is_empty() {
            prof.name = format!("{} Bluetooth Adapter", prof.vendor_name);
        }
    }

    pub struct WinHidDevice {
        info: DiscoveredController,
        write_handle: Handle,
        write_event: Handle,
        ctrl_handle: Handle,
        read_handle: Handle,
        read_event: Handle,
        cancelled: AtomicBool,
        write_lock: Mutex<()>,
        ctrl_lock: Mutex<()>,
    }

    unsafe impl Send for WinHidDevice {}
    unsafe impl Sync for WinHidDevice {}

    impl WinHidDevice {
        pub fn enumerate() -> Vec<DiscoveredController> {
            let mut hid_guid = Guid::default();
            unsafe { HidD_GetHidGuid(&mut hid_guid) };
            let mut out = Vec::new();
            for path in enumerate_interface_paths(&hid_guid) {
                let w = wide_nul(&path);
                // Access = 0 avoids allocating unused kernel HID input rings or hitting exclusive-open locks!
                let h = unsafe {
                    CreateFileW(
                        w.as_ptr(),
                        0,
                        FILE_SHARE_READ | FILE_SHARE_WRITE,
                        null(),
                        OPEN_EXISTING,
                        0,
                        null_mut(),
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

                let mut pp: *mut c_void = null_mut();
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
                    utf16_z_to_string(&name_buf)
                } else if attrs.product_id == DUALSENSE_EDGE_PID {
                    "DualSense Edge Wireless Controller".into()
                } else {
                    "DualSense Wireless Controller".into()
                };

                let mut serial_buf = [0u16; 64];
                let serial = if unsafe {
                    HidD_GetSerialNumberString(
                        h,
                        serial_buf.as_mut_ptr(),
                        (serial_buf.len() * 2) as u32,
                    ) != 0
                } {
                    utf16_z_to_string(&serial_buf)
                } else {
                    String::new()
                };

                unsafe { CloseHandle(h) };

                let is_bt = caps.input_report_byte_length >= 78 || out_ids.contains(&0x31);
                let is_virtual = !is_bt && is_virtual_usbip_path(&path, &serial);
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
                    GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    null_mut(),
                )
            };
            if write_handle == INVALID_HANDLE_VALUE || write_handle.is_null() {
                return Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }));
            }
            let write_event = unsafe { CreateEventW(null(), 1, 0, null()) };
            if write_event.is_null() {
                let err = unsafe { GetLastError() as i32 };
                unsafe { CloseHandle(write_handle) };
                return Err(io::Error::from_raw_os_error(err));
            }
            let ctrl_handle = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    0,
                    null_mut(),
                )
            };
            if ctrl_handle == INVALID_HANDLE_VALUE || ctrl_handle.is_null() {
                let err = unsafe { GetLastError() as i32 };
                unsafe {
                    CloseHandle(write_event);
                    CloseHandle(write_handle);
                }
                return Err(io::Error::from_raw_os_error(err));
            }
            let read_event = unsafe { CreateEventW(null(), 1, 0, null()) };
            if read_event.is_null() {
                let err = unsafe { GetLastError() as i32 };
                unsafe {
                    CloseHandle(ctrl_handle);
                    CloseHandle(write_event);
                    CloseHandle(write_handle);
                }
                return Err(io::Error::from_raw_os_error(err));
            }
            let read_handle = unsafe {
                CreateFileW(
                    w.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    null_mut(),
                )
            };
            if read_handle == INVALID_HANDLE_VALUE || read_handle.is_null() {
                let err = unsafe { GetLastError() as i32 };
                unsafe {
                    CloseHandle(read_event);
                    CloseHandle(ctrl_handle);
                    CloseHandle(write_event);
                    CloseHandle(write_handle);
                }
                return Err(io::Error::from_raw_os_error(err));
            }
            // Minimize kernel HID input ring to 2 reports & flush stale packets (saves 4..128 ms lag!)
            unsafe {
                let _ = HidD_SetNumInputBuffers(read_handle, 2);
                let _ = HidD_FlushQueue(read_handle);
            }
            Ok(Self {
                info,
                write_handle,
                write_event,
                ctrl_handle,
                read_handle,
                read_event,
                cancelled: AtomicBool::new(false),
                write_lock: Mutex::new(()),
                ctrl_lock: Mutex::new(()),
            })
        }

        pub fn flush_input_queue(&self) {
            unsafe {
                let _ = HidD_FlushQueue(self.read_handle);
            }
        }

        pub fn cancel_pending_reads(&self) {
            self.cancelled.store(true, Ordering::Release);
            unsafe {
                CancelIoEx(self.read_handle, null_mut());
                CancelIoEx(self.write_handle, null_mut());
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
            let _g = self.ctrl_lock.lock().ok()?;
            let ok = unsafe { HidD_GetFeature(self.ctrl_handle, buf.as_mut_ptr(), len as u32) != 0 };
            if ok { Some(buf) } else { None }
        }

        fn set_feature(&self, report: &[u8]) -> io::Result<()> {
            let len = self.info.feature_len.max(report.len());
            let mut buf = vec![0u8; len];
            buf[..report.len()].copy_from_slice(report);
            let _g = self.ctrl_lock.lock().map_err(|_| io::Error::other("lock"))?;
            let ok = unsafe { HidD_SetFeature(self.ctrl_handle, buf.as_ptr(), len as u32) != 0 };
            if ok {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(unsafe { GetLastError() as i32 }))
            }
        }

        fn read_input(&self) -> io::Result<Vec<u8>> {
            let len = self.info.input_len.max(78);
            let mut buf = vec![0u8; len];
            let got = self.read_input_into(&mut buf)?;
            buf.truncate(got);
            Ok(buf)
        }

        fn read_input_into(&self, buf: &mut [u8]) -> io::Result<usize> {
            if self.cancelled.load(Ordering::Acquire) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "HID read cancelled"));
            }
            let req_len = self.info.input_len.max(78).min(buf.len());
            unsafe {
                let _ = ResetEvent(self.read_event);
                let mut ovl = Overlapped {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: self.read_event,
                };
                let mut got = 0u32;
                let ok = ReadFile(
                    self.read_handle,
                    buf.as_mut_ptr(),
                    req_len as u32,
                    &mut got,
                    &mut ovl as *mut Overlapped as *mut c_void,
                ) != 0;
                if ok {
                    return Ok(got as usize);
                }
                let err = GetLastError();
                if err != ERROR_IO_PENDING {
                    return Err(io::Error::from_raw_os_error(err as i32));
                }
                loop {
                    let wait = WaitForSingleObject(self.read_event, 200);
                    if wait == WAIT_OBJECT_0 {
                        if GetOverlappedResult(self.read_handle, &mut ovl, &mut got, 0) != 0 {
                            return Ok(got as usize);
                        }
                        return Err(io::Error::from_raw_os_error(GetLastError() as i32));
                    }
                    if wait == WAIT_TIMEOUT {
                        if self.cancelled.load(Ordering::Acquire) {
                            let _ = CancelIoEx(
                                self.read_handle,
                                &mut ovl as *mut Overlapped as *mut c_void,
                            );
                            let _ = GetOverlappedResult(self.read_handle, &mut ovl, &mut got, 1);
                            return Err(io::Error::new(
                                io::ErrorKind::Interrupted,
                                "HID read cancelled",
                            ));
                        }
                        continue;
                    }
                    let wait_err = GetLastError();
                    let _ = CancelIoEx(
                        self.read_handle,
                        &mut ovl as *mut Overlapped as *mut c_void,
                    );
                    let _ = GetOverlappedResult(self.read_handle, &mut ovl, &mut got, 1);
                    return Err(io::Error::from_raw_os_error(wait_err as i32));
                }
            }
        }

        fn write_output(&self, report: &[u8]) -> io::Result<()> {
            let len = self.info.output_len.max(report.len());
            let mut stack_buf = [0u8; 547];
            let mut heap_buf = Vec::new();
            let ptr = if len <= stack_buf.len() {
                stack_buf[..report.len()].copy_from_slice(report);
                stack_buf.as_ptr()
            } else {
                heap_buf.resize(len, 0);
                heap_buf[..report.len()].copy_from_slice(report);
                heap_buf.as_ptr()
            };

            let _g = self.write_lock.lock().map_err(|_| io::Error::other("lock"))?;
            unsafe {
                let _ = ResetEvent(self.write_event);
                let mut ovl = Overlapped {
                    internal: 0,
                    internal_high: 0,
                    offset: 0,
                    offset_high: 0,
                    h_event: self.write_event,
                };
                let mut written = 0u32;
                let ok = WriteFile(
                    self.write_handle,
                    ptr,
                    len as u32,
                    &mut written,
                    &mut ovl as *mut Overlapped as *mut c_void,
                ) != 0;
                if ok {
                    return Ok(());
                }
                let err = GetLastError();
                if err != ERROR_IO_PENDING {
                    return Err(io::Error::from_raw_os_error(err as i32));
                }
                let wait = WaitForSingleObject(self.write_event, WRITE_TIMEOUT_MS);
                if wait == WAIT_OBJECT_0 {
                    if GetOverlappedResult(self.write_handle, &mut ovl, &mut written, 0) != 0 {
                        Ok(())
                    } else {
                        Err(io::Error::from_raw_os_error(GetLastError() as i32))
                    }
                } else {
                    let wait_err = GetLastError();
                    // Cancel stalled overlapped write and wait for kernel completion before stack buffer drops!
                    let _ = CancelIoEx(self.write_handle, &mut ovl as *mut Overlapped as *mut c_void);
                    if GetOverlappedResult(self.write_handle, &mut ovl, &mut written, 1) != 0 {
                        return Ok(());
                    }
                    if wait == WAIT_TIMEOUT {
                        Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "Bluetooth HID write timed out",
                        ))
                    } else {
                        Err(io::Error::from_raw_os_error(wait_err as i32))
                    }
                }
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
            let mut radio: Handle = null_mut();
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
                        null_mut(),
                        0,
                        &mut returned,
                        null_mut(),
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
            self.cancelled.store(true, Ordering::Release);
            unsafe {
                CancelIoEx(self.read_handle, null_mut());
                CancelIoEx(self.write_handle, null_mut());
                CloseHandle(self.read_handle);
                CloseHandle(self.read_event);
                CloseHandle(self.ctrl_handle);
                CloseHandle(self.write_handle);
                CloseHandle(self.write_event);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn probe_bluetooth_radio(
        _active_hid_instance_id: Option<&str>,
        _controller_bt_mac: u64,
    ) -> BluetoothRadioProfile {
        BluetoothRadioProfile::default()
    }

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
        pub fn flush_input_queue(&self) {}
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

pub use imp::{probe_bluetooth_radio, WinHidDevice};
