//! Windows Core Audio 4-channel Quadraphonic & Volume Mixer configurator (zero external crates).
//! Automates:
//! 1. `mmsys.cpl -> Speakers (DualSense Wireless Controller) -> Configure = Quadraphonic (0x33)`
//!    + Full-range speakers + 48 kHz 16-bit 4-ch PCM device format via `IPolicyConfig`.
//! 2. `Enhancements = OFF` & bypass Spatial APOs (`PKEY_AudioEndpoint_Disable_SysFx = 1`).
//! 3. Endpoint Master Volume = 100% unmuted + per-game Volume Mixer sliders = 100% unmuted.

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self {
            data1,
            data2,
            data3,
            data4,
        }
    }
}

#[repr(C, packed(1))]
#[derive(Clone, Copy, Debug)]
pub struct WaveFormatExtensible {
    pub w_format_tag: u16,
    pub n_channels: u16,
    pub n_samples_per_sec: u32,
    pub n_avg_bytes_per_sec: u32,
    pub n_block_align: u16,
    pub w_bits_per_sample: u16,
    pub cb_size: u16,
    pub w_valid_bits_per_sample: u16,
    pub dw_channel_mask: u32,
    pub sub_format: Guid,
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PropVariant {
    pub vt: u16,
    pub w_reserved1: u16,
    pub w_reserved2: u16,
    pub w_reserved3: u16,
    pub data: [u64; 2],
}

impl Default for PropVariant {
    fn default() -> Self {
        Self {
            vt: 0,
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            data: [0, 0],
        }
    }
}

#[allow(dead_code)]
const KSAUDIO_SPEAKER_QUAD: u32 = 0x0000_0033; // FL | FR | BL | BR

#[allow(dead_code)]
const KSDATAFORMAT_SUBTYPE_PCM: Guid = Guid::new(
    0x0000_0001,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
);

#[allow(dead_code)]
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid::new(
    0x0000_0003,
    0x0000,
    0x0010,
    [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
);

#[allow(dead_code)]
pub fn quad_pcm16_48khz() -> WaveFormatExtensible {
    WaveFormatExtensible {
        w_format_tag: 0xFFFE, // WAVE_FORMAT_EXTENSIBLE
        n_channels: 4,
        n_samples_per_sec: 48_000,
        n_avg_bytes_per_sec: 48_000 * 8,
        n_block_align: 8,
        w_bits_per_sample: 16,
        cb_size: 22,
        w_valid_bits_per_sample: 16,
        dw_channel_mask: KSAUDIO_SPEAKER_QUAD,
        sub_format: KSDATAFORMAT_SUBTYPE_PCM,
    }
}

#[allow(dead_code)]
pub fn quad_float32_48khz() -> WaveFormatExtensible {
    WaveFormatExtensible {
        w_format_tag: 0xFFFE,
        n_channels: 4,
        n_samples_per_sec: 48_000,
        n_avg_bytes_per_sec: 48_000 * 16,
        n_block_align: 16,
        w_bits_per_sample: 32,
        cb_size: 22,
        w_valid_bits_per_sample: 32,
        dw_channel_mask: KSAUDIO_SPEAKER_QUAD,
        sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

#[allow(dead_code)]
pub fn is_dualsense_audio_endpoint(name: &str, desc: &str, instance_id: &str) -> bool {
    let inst = instance_id.to_ascii_uppercase();
    if inst.contains("VID_054C") && (inst.contains("PID_0CE6") || inst.contains("PID_0DF2")) {
        return true;
    }
    let d = desc.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    d.contains("dualsense") || n.contains("dualsense")
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct AudioConfigResult {
    pub endpoints_configured: usize,
    pub sessions_fixed: usize,
    pub needs_elevation: bool,
    pub summary: String,
}

pub fn configure_dualsense_audio_all() -> Result<AudioConfigResult, String> {
    imp::configure_dualsense_audio_all()
}

pub fn configure_dualsense_audio_with_uac(hwnd_raw: usize) -> Result<String, String> {
    imp::configure_dualsense_audio_with_uac(hwnd_raw)
}

pub fn enforce_dualsense_sessions_100() -> usize {
    imp::enforce_dualsense_sessions_100()
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }

    const CLSID_MMDEVICE_ENUMERATOR: Guid = Guid::new(
        0xBCDE_0395,
        0xE52F,
        0x467C,
        [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    );
    const IID_IMMDEVICE_ENUMERATOR: Guid = Guid::new(
        0xA956_64D2,
        0x9614,
        0x4F35,
        [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    );
    const CLSID_POLICY_CONFIG_CLIENT: Guid = Guid::new(
        0x870A_F99C,
        0x171D,
        0x4F9E,
        [0xAF, 0x0D, 0xE6, 0x3D, 0xF4, 0x0C, 0x2B, 0xC9],
    );
    const IID_IPOLICY_CONFIG: Guid = Guid::new(
        0xF867_9F50,
        0x850A,
        0x41CF,
        [0x9C, 0x72, 0x43, 0x0F, 0x29, 0x02, 0x90, 0xC8],
    );
    const IID_IAUDIO_ENDPOINT_VOLUME: Guid = Guid::new(
        0x5CDF_2C82,
        0x841E,
        0x4546,
        [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
    );
    const IID_IAUDIO_SESSION_MANAGER2: Guid = Guid::new(
        0x77AA_99A0,
        0x1BD6,
        0x484F,
        [0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F],
    );
    const IID_ISIMPLE_AUDIO_VOLUME: Guid = Guid::new(
        0x87CE_5498,
        0x68D6,
        0x44E5,
        [0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8],
    );

    const PKEY_DEVICE_FRIENDLY_NAME: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0xA45C_254E,
            0xDF1C,
            0x4EFD,
            [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
        ),
        pid: 14,
    };
    const PKEY_DEVICE_DESC: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0xA45C_254E,
            0xDF1C,
            0x4EFD,
            [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
        ),
        pid: 2,
    };
    const PKEY_DEVICE_INSTANCE_ID: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0x78C3_4FC8,
            0x104A,
            0x4ACA,
            [0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57],
        ),
        pid: 256,
    };
    const PKEY_DEVICE_CONTAINER_PNP_ID: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0xB3F8_FA53,
            0x0004,
            0x438E,
            [0x90, 0x03, 0x51, 0xA4, 0x6E, 0x13, 0x9B, 0xFC],
        ),
        pid: 2,
    };
    const PKEY_DEVICE_INTERFACE_FRIENDLY_NAME: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0x026E_516E,
            0xB814,
            0x414B,
            [0x83, 0xCD, 0x85, 0x6D, 0x6F, 0xEF, 0x48, 0x22],
        ),
        pid: 2,
    };
    const PKEY_AUDIOENDPOINT_PHYSICAL_SPEAKERS: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0x1DA5_D803,
            0xD492,
            0x4EDD,
            [0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E],
        ),
        pid: 3,
    };
    const PKEY_AUDIOENDPOINT_DISABLE_SYSFX: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0x1DA5_D803,
            0xD492,
            0x4EDD,
            [0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E],
        ),
        pid: 5,
    };
    const PKEY_AUDIOENDPOINT_FULL_RANGE_SPEAKERS: PropertyKey = PropertyKey {
        fmtid: Guid::new(
            0x1DA5_D803,
            0xD492,
            0x4EDD,
            [0x8C, 0x23, 0xE0, 0xC0, 0xFF, 0xEE, 0x7F, 0x0E],
        ),
        pid: 6,
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 23;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
    const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;
    const ERROR_FILE_NOT_FOUND_HR: i32 = 0x8007_0002u32 as i32;
    const ERENDER: i32 = 0;
    const DEVICE_STATE_ACTIVE: u32 = 0x0000_0001;
    const STGM_READ: u32 = 0;
    const STGM_READWRITE: u32 = 2;
    const VT_UI4: u16 = 19;
    const VT_LPWSTR: u16 = 31;

    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut c_void,
        lp_id_list: *mut c_void,
        lp_class: *const u16,
        hkey_class: *mut c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut c_void,
        h_process: *mut c_void,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            pUnkOuter: *mut c_void,
            dwClsContext: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
        fn PropVariantClear(pvar: *mut PropVariant) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(pExecInfo: *mut ShellExecuteInfoW) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn WaitForSingleObject(hHandle: *mut c_void, dwMilliseconds: u32) -> u32;
        fn GetExitCodeProcess(hProcess: *mut c_void, lpExitCode: *mut u32) -> i32;
        fn CloseHandle(hObject: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            ProcessHandle: *mut c_void,
            DesiredAccess: u32,
            TokenHandle: *mut *mut c_void,
        ) -> i32;
        fn GetTokenInformation(
            TokenHandle: *mut c_void,
            TokenInformationClass: u32,
            TokenInformation: *mut c_void,
            TokenInformationLength: u32,
            ReturnLength: *mut u32,
        ) -> i32;
    }

    fn is_process_elevated() -> bool {
        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_ELEVATION: u32 = 20;
        let mut token: *mut c_void = null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 }
            || token.is_null()
        {
            return false;
        }
        let mut elevated: u32 = 0;
        let mut ret_len: u32 = 0;
        let ok = unsafe {
            GetTokenInformation(
                token,
                TOKEN_ELEVATION,
                &mut elevated as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
                &mut ret_len,
            ) != 0
        };
        unsafe { CloseHandle(token) };
        ok && elevated != 0
    }

    fn wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        fn init() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
            if hr >= 0 {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(format!("CoInitializeEx failed (HRESULT 0x{:08X})", hr as u32))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ComPtr(*mut c_void);
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 = com_fn(self.0, 2);
                    let _ = release(self.0);
                }
            }
        }
    }

    struct CoTaskWstr(*mut u16);
    impl Drop for CoTaskWstr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CoTaskMemFree(self.0 as *mut c_void) };
            }
        }
    }

    #[inline]
    unsafe fn com_fn<T: Copy>(obj: *mut c_void, slot: usize) -> T {
        let vtbl = *(obj as *const *const *const c_void);
        std::mem::transmute_copy(&*vtbl.add(slot))
    }

    unsafe fn read_prop_string(store: *mut c_void, key: &PropertyKey) -> String {
        let get_value: unsafe extern "system" fn(
            *mut c_void,
            *const PropertyKey,
            *mut PropVariant,
        ) -> i32 = com_fn(store, 5);
        let mut pv = PropVariant::default();
        let hr = get_value(store, key, &mut pv);
        let mut out = String::new();
        if hr >= 0 && pv.vt == VT_LPWSTR && pv.data[0] != 0 {
            let ptr = pv.data[0] as *const u16;
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 1024 {
                len += 1;
            }
            out = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        }
        let _ = PropVariantClear(&mut pv);
        out
    }

    fn make_ui4(val: u32) -> PropVariant {
        PropVariant {
            vt: VT_UI4,
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            data: [val as u64, 0],
        }
    }

    fn enumerator_create() -> Result<ComPtr, String> {
        let mut raw: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_MMDEVICE_ENUMERATOR,
                null_mut(),
                CLSCTX_ALL,
                &IID_IMMDEVICE_ENUMERATOR,
                &mut raw,
            )
        };
        if hr < 0 || raw.is_null() {
            return Err(format!(
                "MMDeviceEnumerator creation failed (0x{:08X})",
                hr as u32
            ));
        }
        Ok(ComPtr(raw))
    }

    unsafe fn find_dualsense_endpoints(
        enumerator: *mut c_void,
    ) -> Result<Vec<(ComPtr, Vec<u16>, String)>, String> {
        let enum_eps: unsafe extern "system" fn(
            *mut c_void,
            i32,
            u32,
            *mut *mut c_void,
        ) -> i32 = com_fn(enumerator, 3);
        let mut col_raw: *mut c_void = null_mut();
        let hr = enum_eps(enumerator, ERENDER, DEVICE_STATE_ACTIVE, &mut col_raw);
        if hr < 0 || col_raw.is_null() {
            return Err(format!(
                "EnumAudioEndpoints failed (0x{:08X})",
                hr as u32
            ));
        }
        let col = ComPtr(col_raw);
        let get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            com_fn(col.0, 3);
        let item_fn: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
            com_fn(col.0, 4);

        let mut count: u32 = 0;
        if get_count(col.0, &mut count) < 0 {
            return Ok(Vec::new());
        }

        let mut found = Vec::new();
        for idx in 0..count {
            let mut dev_raw: *mut c_void = null_mut();
            if item_fn(col.0, idx, &mut dev_raw) < 0 || dev_raw.is_null() {
                continue;
            }
            let dev = ComPtr(dev_raw);

            let get_id: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32 =
                com_fn(dev.0, 5);
            let mut id_raw: *mut u16 = null_mut();
            if get_id(dev.0, &mut id_raw) < 0 || id_raw.is_null() {
                continue;
            }
            let _id_guard = CoTaskWstr(id_raw);
            let mut id_len = 0usize;
            while *id_raw.add(id_len) != 0 && id_len < 1024 {
                id_len += 1;
            }
            let mut id_w = std::slice::from_raw_parts(id_raw, id_len).to_vec();
            id_w.push(0);

            let open_store: unsafe extern "system" fn(
                *mut c_void,
                u32,
                *mut *mut c_void,
            ) -> i32 = com_fn(dev.0, 4);
            let mut store_raw: *mut c_void = null_mut();
            if open_store(dev.0, STGM_READ, &mut store_raw) < 0 || store_raw.is_null() {
                continue;
            }
            let store = ComPtr(store_raw);
            let name = read_prop_string(store.0, &PKEY_DEVICE_FRIENDLY_NAME);
            let desc = read_prop_string(store.0, &PKEY_DEVICE_DESC);
            let iface_name = read_prop_string(store.0, &PKEY_DEVICE_INTERFACE_FRIENDLY_NAME);
            let inst = read_prop_string(store.0, &PKEY_DEVICE_INSTANCE_ID);
            let pnp_id = read_prop_string(store.0, &PKEY_DEVICE_CONTAINER_PNP_ID);

            let combined_desc = format!("{desc} {iface_name}");
            let combined_inst = format!("{inst} {pnp_id}");
            if is_dualsense_audio_endpoint(&name, &combined_desc, &combined_inst) {
                found.push((dev, id_w, name));
            }
        }
        Ok(found)
    }

    unsafe fn fix_endpoint_sessions_to_100(dev: *mut c_void) -> usize {
        let activate: unsafe extern "system" fn(
            *mut c_void,
            *const Guid,
            u32,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32 = com_fn(dev, 3);
        let mut mgr_raw: *mut c_void = null_mut();
        if activate(
            dev,
            &IID_IAUDIO_SESSION_MANAGER2,
            CLSCTX_ALL,
            null_mut(),
            &mut mgr_raw,
        ) < 0
            || mgr_raw.is_null()
        {
            return 0;
        }
        let mgr = ComPtr(mgr_raw);
        let get_sess_enum: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            com_fn(mgr.0, 5);
        let mut enum_raw: *mut c_void = null_mut();
        if get_sess_enum(mgr.0, &mut enum_raw) < 0 || enum_raw.is_null() {
            return 0;
        }
        let sess_enum = ComPtr(enum_raw);
        let get_count: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
            com_fn(sess_enum.0, 3);
        let get_sess: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 =
            com_fn(sess_enum.0, 4);

        let mut count = 0i32;
        if get_count(sess_enum.0, &mut count) < 0 {
            return 0;
        }
        let mut fixed = 0usize;
        for i in 0..count {
            let mut sc_raw: *mut c_void = null_mut();
            if get_sess(sess_enum.0, i, &mut sc_raw) < 0 || sc_raw.is_null() {
                continue;
            }
            let sc = ComPtr(sc_raw);
            let qi: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                *mut *mut c_void,
            ) -> i32 = com_fn(sc.0, 0);
            let mut sav_raw: *mut c_void = null_mut();
            if qi(sc.0, &IID_ISIMPLE_AUDIO_VOLUME, &mut sav_raw) < 0 || sav_raw.is_null() {
                continue;
            }
            let sav = ComPtr(sav_raw);
            let set_vol: unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> i32 =
                com_fn(sav.0, 3);
            let get_vol: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 =
                com_fn(sav.0, 4);
            let set_mute: unsafe extern "system" fn(*mut c_void, i32, *const Guid) -> i32 =
                com_fn(sav.0, 5);
            let get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
                com_fn(sav.0, 6);

            let mut cur_vol = 1.0f32;
            let mut cur_mute = 0i32;
            let _ = get_vol(sav.0, &mut cur_vol);
            let _ = get_mute(sav.0, &mut cur_mute);
            let mut changed = false;
            if cur_vol < 0.99 && set_vol(sav.0, 1.0, null()) >= 0 {
                changed = true;
            }
            if cur_mute != 0 && set_mute(sav.0, 0, null()) >= 0 {
                changed = true;
            }
            if changed {
                fixed += 1;
            }
        }
        fixed
    }

    pub fn enforce_dualsense_sessions_100() -> usize {
        let Ok(_com) = ComGuard::init() else {
            return 0;
        };
        let Ok(enumerator) = enumerator_create() else {
            return 0;
        };
        let Ok(endpoints) = (unsafe { find_dualsense_endpoints(enumerator.0) }) else {
            return 0;
        };
        let mut total = 0usize;
        for (dev, _, _) in endpoints {
            total += unsafe { fix_endpoint_sessions_to_100(dev.0) };
        }
        total
    }

    pub fn configure_dualsense_audio_all() -> Result<AudioConfigResult, String> {
        let _com = ComGuard::init()?;
        let enumerator = enumerator_create()?;
        let endpoints = unsafe { find_dualsense_endpoints(enumerator.0)? };
        if endpoints.is_empty() {
            return Err(
                "No active DualSense USB audio device found. Connect DualSense and ensure Virtual USB is attached first."
                    .into(),
            );
        }

        let mut pc_raw: *mut c_void = null_mut();
        let hr_pc = unsafe {
            CoCreateInstance(
                &CLSID_POLICY_CONFIG_CLIENT,
                null_mut(),
                CLSCTX_ALL,
                &IID_IPOLICY_CONFIG,
                &mut pc_raw,
            )
        };
        if hr_pc < 0 || pc_raw.is_null() {
            return Err(format!(
                "IPolicyConfig creation failed (0x{:08X})",
                hr_pc as u32
            ));
        }
        let pc = ComPtr(pc_raw);

        let set_fmt: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            *const WaveFormatExtensible,
            *const WaveFormatExtensible,
        ) -> i32 = unsafe { com_fn(pc.0, 6) };
        let set_prop: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            i32,
            *const PropertyKey,
            *const PropVariant,
        ) -> i32 = unsafe { com_fn(pc.0, 12) };

        let fmt_pcm = quad_pcm16_48khz();
        let fmt_flt = quad_float32_48khz();
        let already_elevated = is_process_elevated();
        let mut needs_elevation = false;
        let mut configured = 0usize;
        let mut sessions_fixed = 0usize;
        let mut names = Vec::new();
        let mut last_err_hr: i32 = 0;

        for (dev, id_w, friendly_name) in endpoints {
            unsafe {
                let mut ep_needs_elev = false;
                let mut ep_err_hr = 0i32;

                // 1. Disable Audio Enhancements / Spatial APO layers FIRST so APOs do not block 4-ch format
                let pv_one = make_ui4(1);
                let hr_fx = set_prop(
                    pc.0,
                    id_w.as_ptr(),
                    1,
                    &PKEY_AUDIOENDPOINT_DISABLE_SYSFX,
                    &pv_one,
                );
                let fx_denied_unprivileged = hr_fx == E_ACCESSDENIED && !already_elevated;
                if hr_fx < 0
                    && hr_fx != E_ACCESSDENIED
                    && hr_fx != ERROR_FILE_NOT_FOUND_HR
                    && last_err_hr == 0
                {
                    last_err_hr = hr_fx;
                }

                // 2. Physical & Full-Range Speakers = Quad (0x33)
                let pv_quad = make_ui4(KSAUDIO_SPEAKER_QUAD);
                let mut hr_phys = set_prop(
                    pc.0,
                    id_w.as_ptr(),
                    0,
                    &PKEY_AUDIOENDPOINT_PHYSICAL_SPEAKERS,
                    &pv_quad,
                );
                let mut hr_full = set_prop(
                    pc.0,
                    id_w.as_ptr(),
                    0,
                    &PKEY_AUDIOENDPOINT_FULL_RANGE_SPEAKERS,
                    &pv_quad,
                );

                // Fallback via IPropertyStore(STGM_READWRITE) if IPolicyConfig needed extra permission
                if hr_phys < 0 || hr_full < 0 {
                    let open_store: unsafe extern "system" fn(
                        *mut c_void,
                        u32,
                        *mut *mut c_void,
                    ) -> i32 = com_fn(dev.0, 4);
                    let mut st_raw: *mut c_void = null_mut();
                    let hr_open = open_store(dev.0, STGM_READWRITE, &mut st_raw);
                    if hr_open >= 0 && !st_raw.is_null() {
                        let st = ComPtr(st_raw);
                        let set_val: unsafe extern "system" fn(
                            *mut c_void,
                            *const PropertyKey,
                            *const PropVariant,
                        ) -> i32 = com_fn(st.0, 6);
                        let commit: unsafe extern "system" fn(*mut c_void) -> i32 =
                            com_fn(st.0, 7);
                        let s1 = set_val(st.0, &PKEY_AUDIOENDPOINT_PHYSICAL_SPEAKERS, &pv_quad);
                        let s2 = set_val(st.0, &PKEY_AUDIOENDPOINT_FULL_RANGE_SPEAKERS, &pv_quad);
                        let cm = commit(st.0);
                        if s1 >= 0 && cm >= 0 {
                            hr_phys = s1;
                        } else if s1 == E_ACCESSDENIED || cm == E_ACCESSDENIED {
                            hr_phys = E_ACCESSDENIED;
                        }
                        if s2 >= 0 && cm >= 0 {
                            hr_full = s2;
                        } else if s2 == E_ACCESSDENIED || cm == E_ACCESSDENIED {
                            hr_full = E_ACCESSDENIED;
                        }
                    } else if hr_open == E_ACCESSDENIED {
                        if hr_phys < 0 {
                            hr_phys = E_ACCESSDENIED;
                        }
                        if hr_full < 0 {
                            hr_full = E_ACCESSDENIED;
                        }
                    }
                }
                if (hr_phys == E_ACCESSDENIED || hr_full == E_ACCESSDENIED) && !already_elevated {
                    ep_needs_elev = true;
                }

                // 3. Quadraphonic 4-ch 48 kHz 16-bit format
                let mut hr_fmt = set_fmt(pc.0, id_w.as_ptr(), &fmt_pcm, &fmt_flt);
                if hr_fmt < 0 && hr_fmt != E_ACCESSDENIED {
                    hr_fmt = set_fmt(pc.0, id_w.as_ptr(), &fmt_pcm, &fmt_pcm);
                }
                if hr_fmt == E_ACCESSDENIED && !already_elevated {
                    ep_needs_elev = true;
                } else if hr_fmt < 0 {
                    ep_err_hr = hr_fmt;
                    last_err_hr = hr_fmt;
                }

                // 4. Master Endpoint Volume = 100% + Unmute
                let activate: unsafe extern "system" fn(
                    *mut c_void,
                    *const Guid,
                    u32,
                    *mut c_void,
                    *mut *mut c_void,
                ) -> i32 = com_fn(dev.0, 3);
                let mut ep_vol_raw: *mut c_void = null_mut();
                if activate(
                    dev.0,
                    &IID_IAUDIO_ENDPOINT_VOLUME,
                    CLSCTX_ALL,
                    null_mut(),
                    &mut ep_vol_raw,
                ) >= 0
                    && !ep_vol_raw.is_null()
                {
                    let ep_vol = ComPtr(ep_vol_raw);
                    let set_master: unsafe extern "system" fn(
                        *mut c_void,
                        f32,
                        *const Guid,
                    ) -> i32 = com_fn(ep_vol.0, 7);
                    let set_mute: unsafe extern "system" fn(
                        *mut c_void,
                        i32,
                        *const Guid,
                    ) -> i32 = com_fn(ep_vol.0, 14);
                    let _ = set_mute(ep_vol.0, 0, null());
                    let _ = set_master(ep_vol.0, 1.0, null());
                }

                // 5. All per-app Volume Mixer sliders on DualSense = 100% + Unmuted
                sessions_fixed += fix_endpoint_sessions_to_100(dev.0);

                if ep_needs_elev || fx_denied_unprivileged {
                    needs_elevation = true;
                }
                if !ep_needs_elev && ep_err_hr >= 0 {
                    configured += 1;
                    names.push(friendly_name);
                }
            }
        }

        if needs_elevation {
            return Ok(AudioConfigResult {
                endpoints_configured: configured,
                sessions_fixed,
                needs_elevation: true,
                summary: "Administrator permission (UAC) is required to set Quadraphonic & disable Enhancements.".into(),
            });
        }

        if configured == 0 {
            return Err(format!(
                "Failed configuring DualSense audio format (HRESULT 0x{:08X}).",
                last_err_hr as u32
            ));
        }

        let summary = format!(
            "Configured Quadraphonic 4-ch 48kHz, Full-Range Speakers, Enhancements OFF & Master 100% on {} ({} app mixer session(s) updated).",
            names.join(", "),
            sessions_fixed
        );
        Ok(AudioConfigResult {
            endpoints_configured: configured,
            sessions_fixed,
            needs_elevation: false,
            summary,
        })
    }

    pub fn configure_dualsense_audio_with_uac(hwnd_raw: usize) -> Result<String, String> {
        let res = configure_dualsense_audio_all()?;
        if !res.needs_elevation {
            return Ok(res.summary);
        }

        let self_exe =
            std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let out_path = std::env::temp_dir().join(format!(
            "dsbridge-audio-{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&out_path);

        let verb = wide_nul("runas");
        let file = wide_nul(&self_exe.display().to_string());
        let params_str = format!("--configure-audio --out \"{}\"", out_path.display());
        let params = wide_nul(&params_str);

        const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
        const SW_HIDE: i32 = 0;
        const INFINITE: u32 = 0xFFFF_FFFF;
        const ERROR_CANCELLED: u32 = 1223;
        const ERROR_ACCESS_DENIED: u32 = 5;

        let mut sei = ShellExecuteInfoW {
            cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
            f_mask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: hwnd_raw as *mut c_void,
            lp_verb: verb.as_ptr(),
            lp_file: file.as_ptr(),
            lp_parameters: params.as_ptr(),
            lp_directory: null(),
            n_show: SW_HIDE,
            h_inst_app: null_mut(),
            lp_id_list: null_mut(),
            lp_class: null(),
            hkey_class: null_mut(),
            dw_hot_key: 0,
            h_icon_or_monitor: null_mut(),
            h_process: null_mut(),
        };

        let ok = unsafe { ShellExecuteExW(&mut sei) != 0 };
        if !ok {
            let err = unsafe { GetLastError() };
            let _ = std::fs::remove_file(&out_path);
            if err == ERROR_CANCELLED || err == ERROR_ACCESS_DENIED {
                return Err("Audio configuration cancelled at UAC prompt.".into());
            }
            return Err(format!("Failed launching elevated audio configurator (error {err})."));
        }
        if sei.h_process.is_null() {
            let _ = std::fs::remove_file(&out_path);
            return Err("Elevated audio configurator did not return a process handle.".into());
        }

        let mut exit_code: u32 = 1;
        unsafe {
            WaitForSingleObject(sei.h_process, INFINITE);
            GetExitCodeProcess(sei.h_process, &mut exit_code);
            CloseHandle(sei.h_process);
        }

        let msg = std::fs::read_to_string(&out_path).unwrap_or_default();
        let _ = std::fs::remove_file(&out_path);
        let trimmed = msg.trim();
        if exit_code == 0 {
            Ok(if trimmed.is_empty() {
                "Configured DualSense 4-ch Quadraphonic audio & 100% volume.".into()
            } else {
                trimmed.to_string()
            })
        } else {
            Err(if trimmed.is_empty() {
                format!("Audio configuration exited with code {exit_code}.")
            } else {
                trimmed.to_string()
            })
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn configure_dualsense_audio_all() -> Result<AudioConfigResult, String> {
        Err("Windows Core Audio configuration is Windows-only.".into())
    }

    pub fn configure_dualsense_audio_with_uac(_hwnd_raw: usize) -> Result<String, String> {
        Err("Windows Core Audio configuration is Windows-only.".into())
    }

    pub fn enforce_dualsense_sessions_100() -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_quad_waveformat_and_endpoint_matching() {
        assert_eq!(std::mem::size_of::<WaveFormatExtensible>(), 40);
        assert_eq!(std::mem::size_of::<PropVariant>(), 24);

        let wf = quad_pcm16_48khz();
        let ch = wf.n_channels;
        let sr = wf.n_samples_per_sec;
        let ba = wf.n_block_align;
        let mask = wf.dw_channel_mask;
        let cb = wf.cb_size;
        assert_eq!(ch, 4);
        assert_eq!(sr, 48_000);
        assert_eq!(ba, 8);
        assert_eq!(mask, 0x33);
        assert_eq!(cb, 22);

        assert!(is_dualsense_audio_endpoint(
            "Speakers (DualSense Wireless Controller)",
            "DualSense Wireless Controller",
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{1234}"
        ));
        assert!(is_dualsense_audio_endpoint(
            "Headphones",
            "USB Audio",
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{1234} USB\VID_054C&PID_0CE6&MI_00\1-1"
        ));
        assert!(is_dualsense_audio_endpoint(
            "Headphones",
            "USB Audio",
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{1234} USB\VID_054C&PID_0DF2&MI_00\1-1"
        ));
        assert!(!is_dualsense_audio_endpoint(
            "Speakers (Realtek High Definition Audio)",
            "Realtek Audio",
            r"HDAUDIO\FUNC_01&VEN_10EC"
        ));
    }
}
