//! Dynamic runtime loader for standard `opus.dll` / `libopus-0.dll` on Windows.
//! Configures exact Sony DualSense Bluetooth audio parameters:
//! - Encoder: 48 kHz Stereo, `OPUS_APPLICATION_RESTRICTED_LOWDELAY` (CELT 10 ms), CBR 160 kbps (exact 200B, `TOC = 0xF4`)
//! - Decoder: 48 kHz Mono (`TOC = 0xD4` BT microphone duplex frames -> 480 i16 PCM samples)
//!
//! Zero build-time C/CMake dependencies; if `opus.dll` is not placed next to `DualSenseBridge.exe`,
//! HD haptics (`0x32`), adaptive triggers, gyro, touchpad, and lighting continue working cleanly.

#[derive(Debug, Clone)]
pub enum OpusLoadStatus {
    Loaded(String),
    Missing,
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    type HModule = *mut c_void;
    type FarProc = *const c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(lpLibFileName: *const u16) -> HModule;
        fn FreeLibrary(hLibModule: HModule) -> i32;
        fn GetProcAddress(hModule: HModule, lpProcName: *const u8) -> FarProc;
    }

    type FnEncoderCreate = unsafe extern "C" fn(i32, i32, i32, *mut i32) -> *mut c_void;
    type FnEncoderDestroy = unsafe extern "C" fn(*mut c_void);
    type FnEncoderCtl = unsafe extern "C" fn(*mut c_void, i32, ...) -> i32;
    type FnEncodeFloat = unsafe extern "C" fn(*mut c_void, *const f32, i32, *mut u8, i32) -> i32;
    type FnDecoderCreate = unsafe extern "C" fn(i32, i32, *mut i32) -> *mut c_void;
    type FnDecoderDestroy = unsafe extern "C" fn(*mut c_void);
    type FnDecode = unsafe extern "C" fn(*mut c_void, *const u8, i32, *mut i16, i32, i32) -> i32;

    const OPUS_APPLICATION_RESTRICTED_LOWDELAY: i32 = 2051;
    const OPUS_SET_BITRATE_REQUEST: i32 = 4002;
    const OPUS_SET_VBR_REQUEST: i32 = 4006;
    const OPUS_SET_COMPLEXITY_REQUEST: i32 = 4010;
    const OPUS_SET_EXPERT_FRAME_DURATION_REQUEST: i32 = 4040;
    const OPUS_FRAMESIZE_10_MS: i32 = 5003; // 5002 is OPUS_FRAMESIZE_5_MS in opus_defines.h!

    fn wide_nul(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub struct DynOpusLib {
        module: HModule,
        loaded_from: String,
        encoder_create: FnEncoderCreate,
        encoder_destroy: FnEncoderDestroy,
        encoder_ctl: FnEncoderCtl,
        encode_float: FnEncodeFloat,
        decoder_create: FnDecoderCreate,
        decoder_destroy: FnDecoderDestroy,
        decode: FnDecode,
    }

    unsafe impl Send for DynOpusLib {}
    unsafe impl Sync for DynOpusLib {}

    impl DynOpusLib {
        pub fn try_load() -> Option<Self> {
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    candidates.push(dir.join("opus.dll"));
                    candidates.push(dir.join("libopus-0.dll"));
                    candidates.push(dir.join("libopus.dll"));
                }
            }
            candidates.push(PathBuf::from("opus.dll"));
            candidates.push(PathBuf::from("libopus-0.dll"));
            candidates.push(PathBuf::from("libopus.dll"));

            for path in candidates {
                let w = wide_nul(path.as_os_str());
                let h = unsafe { LoadLibraryW(w.as_ptr()) };
                if h.is_null() {
                    continue;
                }
                unsafe {
                    let p_ec = GetProcAddress(h, b"opus_encoder_create\0".as_ptr());
                    let p_ed = GetProcAddress(h, b"opus_encoder_destroy\0".as_ptr());
                    let p_ctl = GetProcAddress(h, b"opus_encoder_ctl\0".as_ptr());
                    let p_ef = GetProcAddress(h, b"opus_encode_float\0".as_ptr());
                    let p_dc = GetProcAddress(h, b"opus_decoder_create\0".as_ptr());
                    let p_dd = GetProcAddress(h, b"opus_decoder_destroy\0".as_ptr());
                    let p_dec = GetProcAddress(h, b"opus_decode\0".as_ptr());
                    if !p_ec.is_null()
                        && !p_ed.is_null()
                        && !p_ctl.is_null()
                        && !p_ef.is_null()
                        && !p_dc.is_null()
                        && !p_dd.is_null()
                        && !p_dec.is_null()
                    {
                        return Some(Self {
                            module: h,
                            loaded_from: path.display().to_string(),
                            encoder_create: std::mem::transmute(p_ec),
                            encoder_destroy: std::mem::transmute(p_ed),
                            encoder_ctl: std::mem::transmute(p_ctl),
                            encode_float: std::mem::transmute(p_ef),
                            decoder_create: std::mem::transmute(p_dc),
                            decoder_destroy: std::mem::transmute(p_dd),
                            decode: std::mem::transmute(p_dec),
                        });
                    }
                    FreeLibrary(h);
                }
            }
            None
        }

        pub fn path(&self) -> &str {
            &self.loaded_from
        }

        pub fn create_speaker_encoder(self: &std::sync::Arc<Self>) -> Option<DynOpusSpeakerEncoder> {
            let mut err = 0i32;
            let raw = unsafe {
                (self.encoder_create)(48_000, 2, OPUS_APPLICATION_RESTRICTED_LOWDELAY, &mut err)
            };
            if raw.is_null() || err != 0 {
                return None;
            }
            let ok = unsafe {
                (self.encoder_ctl)(raw, OPUS_SET_EXPERT_FRAME_DURATION_REQUEST, OPUS_FRAMESIZE_10_MS) == 0
                    && (self.encoder_ctl)(raw, OPUS_SET_BITRATE_REQUEST, 200 * 8 * 100) == 0
                    && (self.encoder_ctl)(raw, OPUS_SET_VBR_REQUEST, 0) == 0
                    && (self.encoder_ctl)(raw, OPUS_SET_COMPLEXITY_REQUEST, 5) == 0
            };
            if !ok {
                unsafe { (self.encoder_destroy)(raw) };
                return None;
            }
            // Pre-encode a guaranteed valid 200-byte TOC=0xF4 silence frame once using Nyquist dither
            // so runtime encode_480_stereo NEVER has to double-encode and corrupt CELT overlap/oldBandE!
            let mut silence_frame = [0u8; 200];
            let mut silence_ok = false;
            for amp in [1.5e-5f32, 3.5e-5f32] {
                let mut pcm_sil = [0.0f32; 960];
                for (i, s) in pcm_sil.iter_mut().enumerate() {
                    *s = if ((i >> 1) & 1) == 0 { amp } else { -amp };
                }
                let mut tmp = [0u8; 200];
                let n = unsafe { (self.encode_float)(raw, pcm_sil.as_ptr(), 480, tmp.as_mut_ptr(), 200) };
                if n == 200 && tmp[0] == 0xF4 {
                    silence_frame = tmp;
                    silence_ok = true;
                    break;
                }
            }
            if !silence_ok {
                silence_frame[0] = 0xF4;
            }
            Some(DynOpusSpeakerEncoder {
                _lib: std::sync::Arc::clone(self),
                raw,
                destroy: self.encoder_destroy,
                encode_float: self.encode_float,
                silence_frame,
            })
        }

        pub fn create_mic_decoder(self: &std::sync::Arc<Self>) -> Option<DynOpusMicDecoder> {
            let mut err = 0i32;
            let raw = unsafe { (self.decoder_create)(48_000, 1, &mut err) };
            if raw.is_null() || err != 0 {
                return None;
            }
            Some(DynOpusMicDecoder {
                _lib: std::sync::Arc::clone(self),
                raw,
                destroy: self.decoder_destroy,
                decode: self.decode,
            })
        }
    }

    impl Drop for DynOpusLib {
        fn drop(&mut self) {
            if !self.module.is_null() {
                unsafe {
                    FreeLibrary(self.module);
                }
            }
        }
    }

    pub struct DynOpusSpeakerEncoder {
        _lib: std::sync::Arc<DynOpusLib>,
        raw: *mut c_void,
        destroy: FnEncoderDestroy,
        encode_float: FnEncodeFloat,
        silence_frame: [u8; 200],
    }

    unsafe impl Send for DynOpusSpeakerEncoder {}

    impl DynOpusSpeakerEncoder {
        pub fn encode_480_stereo(&mut self, pcm_480: &[f32; 960]) -> Option<[u8; 200]> {
            // Interleaved stereo `[L0, R0, L1, R1, ...]`: alternate sign per *stereo frame* `(i >> 1) & 1`
            // (Nyquist @ 24 kHz, NOT DC `(i & 1)`!) so CELT pre-emphasis boosts rather than cancels dither.
            let mut peak = 0.0f32;
            for &s in pcm_480.iter() {
                peak = peak.max(s.abs());
            }
            let mut dithered = [0.0f32; 960];
            let src_ptr = if peak < 5.0e-4 {
                for (i, (&s, d)) in pcm_480.iter().zip(dithered.iter_mut()).enumerate() {
                    let dit = if ((i >> 1) & 1) == 0 { 1.5e-5 } else { -1.5e-5 };
                    *d = (s + dit).clamp(-0.98, 0.98);
                }
                dithered.as_ptr()
            } else {
                pcm_480.as_ptr()
            };
            let mut out = [0u8; 200];
            let n = unsafe { (self.encode_float)(self.raw, src_ptr, 480, out.as_mut_ptr(), 200) };
            // DualSense strictly requires exact 200-byte single-frame 10 ms CBR CELT packets (TOC=0xF4).
            // Never accept TOC=0xF7 CBR-padded silence, and NEVER double-encode the same frame!
            if n == 200 && out[0] == 0xF4 {
                Some(out)
            } else {
                Some(self.silence_frame)
            }
        }
    }

    impl Drop for DynOpusSpeakerEncoder {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe { (self.destroy)(self.raw) };
            }
        }
    }

    pub struct DynOpusMicDecoder {
        _lib: std::sync::Arc<DynOpusLib>,
        raw: *mut c_void,
        destroy: FnDecoderDestroy,
        decode: FnDecode,
    }

    unsafe impl Send for DynOpusMicDecoder {}

    impl DynOpusMicDecoder {
        pub fn decode_mono_480(&mut self, opus_bytes: &[u8]) -> Vec<i16> {
            let mut pcm = vec![0i16; 480];
            let n = unsafe {
                (self.decode)(
                    self.raw,
                    opus_bytes.as_ptr(),
                    opus_bytes.len() as i32,
                    pcm.as_mut_ptr(),
                    480,
                    0,
                )
            };
            if n > 0 {
                pcm.truncate(n as usize);
                pcm
            } else {
                Vec::new()
            }
        }
    }

    impl Drop for DynOpusMicDecoder {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe { (self.destroy)(self.raw) };
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub struct DynOpusLib;
    pub struct DynOpusSpeakerEncoder;
    pub struct DynOpusMicDecoder;

    impl DynOpusLib {
        pub fn try_load() -> Option<Self> {
            None
        }
        pub fn path(&self) -> &str {
            ""
        }
        pub fn create_speaker_encoder(self: &std::sync::Arc<Self>) -> Option<DynOpusSpeakerEncoder> {
            None
        }
        pub fn create_mic_decoder(self: &std::sync::Arc<Self>) -> Option<DynOpusMicDecoder> {
            None
        }
    }

    impl DynOpusSpeakerEncoder {
        pub fn encode_480_stereo(&mut self, _pcm_480: &[f32; 960]) -> Option<[u8; 200]> {
            None
        }
    }

    impl DynOpusMicDecoder {
        pub fn decode_mono_480(&mut self, _opus_bytes: &[u8]) -> Vec<i16> {
            Vec::new()
        }
    }
}

pub use imp::DynOpusLib;

pub fn probe_opus_status() -> OpusLoadStatus {
    match DynOpusLib::try_load() {
        Some(lib) => OpusLoadStatus::Loaded(lib.path().to_string()),
        None => OpusLoadStatus::Missing,
    }
}
