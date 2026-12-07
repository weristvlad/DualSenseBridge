//! DualSense Bluetooth Audio/Haptics Packet Builders, Audio-to-Haptics Biquad,
//! and Procedural HD Haptics + Showcase SFX Synthesizer (`SynthEngine`).

use core::f32::consts::{FRAC_1_SQRT_2, TAU};

use crate::crc::{fill_crc, SEED_BT_OUTPUT};
use crate::marbles::decimate_512_to_bt_64;

pub const REPORT_BT_0X32_SIZE: usize = 142;
pub const REPORT_BT_0X36_SIZE: usize = 398;
pub const REPORT_BT_0X39_SIZE: usize = 547;

pub const SYNTH_SILENT: u8 = 0;
pub const SYNTH_PURE_TONE: u8 = 1;
pub const SYNTH_FREQ_SWEEP: u8 = 2;
pub const SYNTH_FOOTSTEPS: u8 = 3;
pub const SYNTH_RAIN: u8 = 4;
pub const SYNTH_TERRAIN: u8 = 5;
pub const SYNTH_ENGINE: u8 = 6;
pub const SYNTH_IMPACT_LOOP: u8 = 7;

pub const EVT_PISTOL_SHOT: u8 = 1;
pub const EVT_SHOTGUN_BLAST: u8 = 2;
pub const EVT_MACHINE_GUN: u8 = 3;
pub const EVT_BOW_CREAK: u8 = 4;
pub const EVT_BOW_RELEASE: u8 = 5;
pub const EVT_SAFE_TUMBLER: u8 = 6;
pub const EVT_SAFE_PIN_LOCK: u8 = 7;
pub const EVT_SAFE_VAULT_OPEN: u8 = 8;
pub const EVT_TOUCHPAD_CLICK: u8 = 9;
pub const EVT_IMPACT_BOOM: u8 = 10;
pub const EVT_ABS_PULSE: u8 = 11;
pub const EVT_GEAR_SHIFT: u8 = 12;

const SAMPLE_RATE: f32 = 48_000.0;
const INV_SR: f32 = 1.0 / SAMPLE_RATE;
const EVENT_POOL_SIZE: usize = 16;

// =============================================================================
// Bluetooth Audio & Haptics Packet Builders
// =============================================================================

/// Build 142-byte Bluetooth `0x32` audio/haptic control initialization packet.
pub fn bt_build_audio_control(seq: u8, mic_enabled: bool) -> [u8; REPORT_BT_0X32_SIZE] {
    let mut pkt = [0u8; REPORT_BT_0X32_SIZE];
    pkt[0] = 0x32;
    pkt[1] = (seq & 0x0F) << 4;
    pkt[2] = 0x91;
    pkt[3] = 1;
    pkt[4] = if mic_enabled { 3 } else { 2 };
    fill_crc(SEED_BT_OUTPUT, &mut pkt);
    pkt
}

/// Build 142-byte Bluetooth `0x32` HD haptics-only packet carrying 64B (1 frame) or 128B (2 frames).
pub fn bt_build_haptics_0x32(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    mic_enabled: bool,
    frames: &[i8],
) -> [u8; REPORT_BT_0X32_SIZE] {
    let mut pkt = [0u8; REPORT_BT_0X32_SIZE];
    let copy_len = frames.len().min(128);
    let double = copy_len > 64;

    pkt[0] = 0x32;
    pkt[1] = (seq & 0x0F) << 4;
    pkt[2] = 0x91;
    pkt[3] = 4;
    pkt[4] = if mic_enabled { 0b0110_0111 } else { 0b0110_0110 };
    pkt[5] = buf_len;
    pkt[6] = buf_len;
    pkt[7] = pkt_counter;
    pkt[8] = 0x92 | if double { 0x40 } else { 0 };
    pkt[9] = 64;

    for i in 0..copy_len {
        pkt[10 + i] = frames[i] as u8;
    }

    fill_crc(SEED_BT_OUTPUT, &mut pkt);
    pkt
}

/// Build 398-byte Bluetooth `0x36` duplex audio + haptics packet (64B haptics + 200B Opus).
pub fn bt_build_audio_0x36(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    hap_64: &[i8; 64],
    opus_200: &[u8; 200],
) -> [u8; REPORT_BT_0X36_SIZE] {
    let mut pkt = [0u8; REPORT_BT_0X36_SIZE];
    pkt[0] = 0x36;
    pkt[1] = (seq & 0x0F) << 4;
    pkt[2] = 0x91;
    pkt[3] = 7;
    pkt[4] = if mic_enabled { 0xFF } else { 0xFE };
    pkt[5..10].fill(buf_len);
    pkt[10] = pkt_counter;
    pkt[11] = 0x92;
    pkt[12] = 64;
    for i in 0..64 {
        pkt[13 + i] = hap_64[i] as u8;
    }
    pkt[77] = if headphones { 0x96 } else { 0x93 };
    pkt[78] = 200;
    pkt[79..279].copy_from_slice(opus_200);
    fill_crc(SEED_BT_OUTPUT, &mut pkt);
    pkt
}

/// Build 398-byte Bluetooth `0x36` PS5-native hybrid packet carrying:
/// embedded `0x90 0x3F` SetStateData (63B) + `0x91 0x06` audio header + 64B HD haptics + optional 200B Opus.
/// Eliminates separate `0x31` Bluetooth HID writes that cause 33-45 ms L2CAP stalls on macOS.
#[allow(clippy::too_many_arguments)]
pub fn bt_build_audio_0x36_with_state(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    state_usb_63: &[u8; 63],
    hap_64: &[i8; 64],
    opus_200: Option<&[u8; 200]>,
) -> [u8; REPORT_BT_0X36_SIZE] {
    let mut pkt = [0u8; REPORT_BT_0X36_SIZE];
    pkt[0] = 0x36;
    pkt[1] = (seq & 0x0F) << 4;

    // Sub-packet 0x91 MUST come first at pkt[2] (0x36 single-frame audio header: len=7, 5x buf_len)
    pkt[2] = 0x91;
    pkt[3] = 7;
    pkt[4] = match (opus_200.is_some(), mic_enabled) {
        (true, true) => 0xFF,
        (true, false) => 0xFE,
        (false, true) => 0b0110_0111,
        (false, false) => 0b0110_0110,
    };
    pkt[5..10].fill(buf_len);
    pkt[10] = pkt_counter;

    // Sub-packet 0x90 (SetStateData, 63 bytes payload: USB output common payload bytes 1..63 + 0)
    pkt[11] = 0x90;
    pkt[12] = 63;
    pkt[13..75].copy_from_slice(&state_usb_63[1..63]);
    pkt[75] = 0;

    // Sub-packet 0x92 (1 frame = 64 bytes @ 3 kHz stereo int8 HD haptics)
    pkt[76] = 0x92;
    pkt[77] = 64;
    for i in 0..64 {
        pkt[78 + i] = hap_64[i] as u8;
    }

    // Optional Sub-packet 0x93 (Speaker) / 0x96 (Headphones): 1 frame = 200B CELT Opus
    if let Some(opus) = opus_200 {
        pkt[142] = if headphones { 0x96 } else { 0x93 };
        pkt[143] = 200;
        pkt[144..344].copy_from_slice(opus);
    }

    fill_crc(SEED_BT_OUTPUT, &mut pkt);
    pkt
}

/// Build 547-byte Bluetooth `0x39` double-frame audio + haptics packet (128B haptics + 400B Opus).
pub fn bt_build_audio_0x39(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    hap_128: &[i8; 128],
    opus_400: &[u8; 400],
) -> [u8; REPORT_BT_0X39_SIZE] {
    let mut pkt = [0u8; REPORT_BT_0X39_SIZE];
    pkt[0] = 0x39;
    pkt[1] = (seq & 0x0F) << 4;
    pkt[2] = 0x91;
    pkt[3] = 6;
    pkt[4] = if mic_enabled { 0b0111_1111 } else { 0b0111_1110 };
    pkt[5..9].fill(buf_len);
    pkt[9] = pkt_counter;
    pkt[10] = 0xD2;
    pkt[11] = 64;
    for i in 0..128 {
        pkt[12 + i] = hap_128[i] as u8;
    }
    pkt[140] = if headphones { 0xD6 } else { 0xD3 };
    pkt[141] = 200;
    pkt[142..542].copy_from_slice(opus_400);
    fill_crc(SEED_BT_OUTPUT, &mut pkt);
    pkt
}

/// Stateful exact 16:15 (512 -> 480) Blackman-windowed 16-tap polyphase sinc stereo resampler.
/// Maintains 16 stereo frames of overlap history across block boundaries for seamless phase continuity
/// and >70 dB anti-aliasing rejection without high-frequency linear-interpolation shimmer.
pub struct SincResampler512To480 {
    // 15 polyphase kernels x 16 taps, each normalized to sum = 1.0
    kernels: [[f32; 16]; 15],
    // Previous 16 stereo frames (32 floats) for cross-block convolution
    history: [f32; 32],
}

impl Default for SincResampler512To480 {
    fn default() -> Self {
        Self::new()
    }
}

impl SincResampler512To480 {
    pub fn new() -> Self {
        const TAPS: usize = 16;
        // Cutoff slightly below 15/16 Nyquist (0.425 * input_fs) to suppress imaging cleanly
        const CUTOFF: f64 = 0.425;
        let mut kernels = [[0.0f32; TAPS]; 15];

        for p in 0..15 {
            // Exact fractional position in [0, 1) for output index i = 15*k + p:
            // input pos = (15*k + p) * 16 / 15 = 16*k + p + p/15
            let frac = (p as f64) / 15.0;
            let mut sum = 0.0f64;
            let mut tmp = [0.0f64; TAPS];
            for t in 0..TAPS {
                // Sample offset relative to kernel center (tap 7 aligns with base index)
                let x = (t as f64 - 7.0) - frac;
                let sinc = if x.abs() < 1e-9 {
                    2.0 * CUTOFF
                } else {
                    let arg = core::f64::consts::PI * x;
                    (2.0 * CUTOFF * arg).sin() / arg
                };
                // Blackman window centered at HALF + frac across [0, TAPS-1]
                let u = ((t as f64) - frac + 0.5) / (TAPS as f64);
                let w = if (0.0..=1.0).contains(&u) {
                    0.42 - 0.5 * (core::f64::consts::TAU * u).cos()
                        + 0.08 * (2.0 * core::f64::consts::TAU * u).cos()
                } else {
                    0.0
                };
                let val = sinc * w;
                tmp[t] = val;
                sum += val;
            }
            let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
            for t in 0..TAPS {
                kernels[p][t] = (tmp[t] * inv) as f32;
            }
        }

        Self {
            kernels,
            history: [0.0; 32],
        }
    }

    pub fn reset(&mut self) {
        self.history.fill(0.0);
    }

    /// Resample 512 stereo frames (1024 floats) into 480 stereo frames (960 floats) with overlap continuity.
    pub fn process(&mut self, in_512: &[f32; 1024], out_480: &mut [f32; 960]) {
        // Combine 16 history frames + 512 new frames = 528 contiguous stereo frames on stack
        let mut buf = [0.0f32; (16 + 512) * 2];
        buf[0..32].copy_from_slice(&self.history);
        buf[32..].copy_from_slice(in_512);

        // Output sample i corresponds to input frame index (in history+new coordinates):
        // center = 8 + floor(i * 16 / 15), phase = i % 15; taps span [center - 7 .. center + 8] = [base .. base + 15]
        for i in 0..480 {
            let group = i / 15; // 0..31
            let phase = i % 15; // 0..14
            let base = 1 + group * 16 + phase; // max base = 1 + 31*16 + 14 = 511 -> base+15 = 526 < 528
            let k = &self.kernels[phase];
            let mut acc_l = 0.0f32;
            let mut acc_r = 0.0f32;
            for t in 0..16 {
                let idx = (base + t) * 2;
                let w = k[t];
                acc_l += buf[idx] * w;
                acc_r += buf[idx + 1] * w;
            }
            out_480[i * 2] = acc_l;
            out_480[i * 2 + 1] = acc_r;
        }

        // Save trailing 16 stereo frames for the next block
        self.history.copy_from_slice(&in_512[(512 - 16) * 2..]);
    }
}

/// Stateless linear fallback: resample 512 stereo frames to 480 stereo frames.
pub fn resample_512_to_480_stereo(in_512: &[f32; 1024], out_480: &mut [f32; 960]) {
    let step = 512.0f64 / 480.0f64;
    for i in 0..480 {
        let pos = i as f64 * step;
        let idx0 = (pos as usize).min(511);
        let idx1 = (idx0 + 1).min(511);
        let frac = (pos - idx0 as f64) as f32;
        let s0 = idx0 * 2;
        let s1 = idx1 * 2;
        out_480[i * 2] = in_512[s0] + (in_512[s1] - in_512[s0]) * frac;
        out_480[i * 2 + 1] = in_512[s0 + 1] + (in_512[s1 + 1] - in_512[s0 + 1]) * frac;
    }
}

// =============================================================================
// Biquad + DC Blocker for Audio-to-Haptics
// =============================================================================

#[derive(Debug, Clone, Copy)]
struct DcBlocker {
    r: f32,
    x_prev: f32,
    y_prev: f32,
}

impl DcBlocker {
    fn new(cutoff_hz: f32) -> Self {
        let r = (-TAU * cutoff_hz / SAMPLE_RATE).exp();
        Self {
            r,
            x_prev: 0.0,
            y_prev: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x_prev + self.r * self.y_prev;
        self.x_prev = x;
        self.y_prev = y;
        y
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct BiquadLpf {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl BiquadLpf {
    fn set_butterworth(&mut self, cutoff_hz: f32) {
        let fc = cutoff_hz.clamp(20.0, 2000.0);
        let w0 = TAU * fc * INV_SR;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / (2.0 * FRAC_1_SQRT_2);
        let a0_inv = 1.0 / (1.0 + alpha);

        let b1 = (1.0 - cos_w0) * a0_inv;
        self.b0 = 0.5 * b1;
        self.b1 = b1;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w0) * a0_inv;
        self.a2 = (1.0 - alpha) * a0_inv;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

// =============================================================================
// One-Shot Event Voice Pool
// =============================================================================

#[derive(Debug, Clone, Copy, Default)]
struct EventVoice {
    active: bool,
    event_id: u8,
    sample: u32,
    duration: u32,
    intensity: f32,
    pan_l: f32,
    pan_r: f32,
    hap_l: f32,
    hap_r: f32,
    phase_a: f32,
    phase_b: f32,
    phase_c: f32,
    phase_h: f32,
    lp_state: f32,
    hp_prev: f32,
    hp_y: f32,
}

impl EventVoice {
    fn trigger(event_id: u8, intensity: f32, pan: f32) -> Self {
        let amp = intensity.clamp(0.05, 1.5);
        let p = pan.clamp(-1.0, 1.0);
        let t = (p + 1.0) * 0.5;
        let angle = t * core::f32::consts::FRAC_PI_2;
        let (spk_r, spk_l) = angle.sin_cos();

        let hap_l = ((1.0 - t).powf(1.35) * 1.15).min(1.0);
        let hap_r = (t.powf(1.35) * 1.15).min(1.0);

        let dur_sec = match event_id {
            EVT_PISTOL_SHOT => 0.14,
            EVT_SHOTGUN_BLAST => 0.24,
            EVT_MACHINE_GUN => 0.075,
            EVT_BOW_CREAK => 0.16,
            EVT_BOW_RELEASE => 0.14,
            EVT_SAFE_TUMBLER => 0.032,
            EVT_SAFE_PIN_LOCK => 0.075,
            EVT_SAFE_VAULT_OPEN => 0.36,
            EVT_TOUCHPAD_CLICK => 0.018,
            EVT_IMPACT_BOOM => 0.38,
            EVT_ABS_PULSE => 0.065,
            EVT_GEAR_SHIFT => 0.095,
            _ => 0.08,
        };

        Self {
            active: true,
            event_id,
            sample: 0,
            duration: (dur_sec * SAMPLE_RATE) as u32,
            intensity: amp,
            pan_l: spk_l,
            pan_r: spk_r,
            hap_l,
            hap_r,
            phase_a: 0.0,
            phase_b: 0.0,
            phase_c: 0.0,
            phase_h: 0.0,
            lp_state: 0.0,
            hp_prev: 0.0,
            hp_y: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, noise: f32) -> (f32, f32, f32, f32) {
        if !self.active {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let t = self.sample as f32 * INV_SR;
        self.sample += 1;
        if self.sample >= self.duration {
            self.active = false;
        }

        let (spk, hap) = match self.event_id {
            EVT_PISTOL_SHOT => {
                // Crisp hammer click + sharp gunshot crack + punchy 135->50 Hz recoil
                let click = (-t / 0.0025).exp() * noise * 0.9;
                let crack = (-t / 0.022).exp() * self.bandpass_noise(noise, 0.18, 0.94) * 1.1;
                let f_spk = 55.0 + 170.0 * (-t / 0.014).exp();
                self.phase_a = (self.phase_a + f_spk * INV_SR).fract();
                let body = (self.phase_a * TAU).sin() * (-t / 0.028).exp() * 0.7;

                let f_hap = 52.0 + 95.0 * (-t / 0.016).exp();
                self.phase_h = (self.phase_h + f_hap * INV_SR).fract();
                let hap_env = (-t / 0.024).exp();
                let h = (self.phase_h * TAU).sin() * hap_env + (-t / 0.0025).exp() * 0.45;
                (click + crack + body, h)
            }
            EVT_SHOTGUN_BLAST => {
                // Heavy chest boom + wide noise tail + deep double-kick recoil
                let tail = (-t / 0.068).exp() * noise * 0.95;
                let boom_f = 40.0 + 135.0 * (-t / 0.028).exp();
                self.phase_a = (self.phase_a + boom_f * INV_SR).fract();
                let boom = (self.phase_a * TAU).sin() * (-t / 0.065).exp() * 0.9;
                self.phase_b = (self.phase_b + 1480.0 * INV_SR).fract();
                let shell = (self.phase_b * TAU).sin() * (-t / 0.04).exp() * 0.12;

                let hap_f = 38.0 + 82.0 * (-t / 0.032).exp();
                self.phase_h = (self.phase_h + hap_f * INV_SR).fract();
                let hap_env = (-t / 0.055).exp();
                let h = ((self.phase_h * TAU).sin() + 0.35 * (self.phase_h * 2.0 * TAU).sin())
                    * hap_env * 1.1;
                (tail * 0.7 + boom + shell, h)
            }
            EVT_MACHINE_GUN => {
                // Tight rapid-fire bolt snap
                let snap = (-t / 0.008).exp() * noise * 0.85;
                let f = 85.0 + 140.0 * (-t / 0.008).exp();
                self.phase_a = (self.phase_a + f * INV_SR).fract();
                let s = (self.phase_a * TAU).sin() * (-t / 0.014).exp() * 0.7;

                self.phase_h = (self.phase_h + 165.0 * INV_SR).fract();
                let h = (self.phase_h * TAU).sin() * (-t / 0.012).exp() * 1.05;
                (snap + s, h)
            }
            EVT_BOW_CREAK => {
                // Stick-slip wooden tension creak
                let mod_f = 18.0 + 10.0 * (t * 25.0).sin();
                self.phase_b = (self.phase_b + mod_f * INV_SR).fract();
                let grain = if self.phase_b < 0.25 { 1.0 } else { 0.15 };
                let f_spk = 290.0 + 70.0 * (t * 14.0).sin();
                self.phase_a = (self.phase_a + f_spk * INV_SR).fract();
                let env = (t / 0.03).min(1.0) * (-t / 0.09).exp();
                let spk = (self.phase_a * TAU).sin() * grain * env * 0.55;

                self.phase_h = (self.phase_h + 95.0 * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * grain * env * 0.8;
                (spk, hap)
            }
            EVT_BOW_RELEASE => {
                // Crisp string twang + air whoosh
                let f_twang = 200.0 + 260.0 * (-t / 0.035).exp();
                self.phase_a = (self.phase_a + f_twang * INV_SR).fract();
                self.phase_b = (self.phase_b + f_twang * 2.02 * INV_SR).fract();
                let env = (-t / 0.038).exp();
                let whoosh = (-t / 0.025).exp() * noise * 0.28;
                let spk = ((self.phase_a * TAU).sin() * 0.65 + (self.phase_b * TAU).sin() * 0.25)
                    * env + whoosh;

                let f_hap = 85.0 + 95.0 * (-t / 0.022).exp();
                self.phase_h = (self.phase_h + f_hap * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (-t / 0.026).exp() * 1.0;
                (spk, hap)
            }
            EVT_SAFE_TUMBLER => {
                // Razor-sharp brass tumbler click
                self.phase_a = (self.phase_a + 1950.0 * INV_SR).fract();
                self.phase_b = (self.phase_b + 3420.0 * INV_SR).fract();
                let spk = ((self.phase_a * TAU).sin() * 0.6 + (self.phase_b * TAU).sin() * 0.35)
                    * (-t / 0.006).exp()
                    + noise * (-t / 0.0015).exp() * 0.4;

                self.phase_h = (self.phase_h + 225.0 * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (-t / 0.0045).exp() * 1.1;
                (spk, hap)
            }
            EVT_SAFE_PIN_LOCK => {
                // Crisp double-detent metallic pin lock
                self.phase_a = (self.phase_a + 1420.0 * INV_SR).fract();
                self.phase_b = (self.phase_b + 2860.0 * INV_SR).fract();
                let e1 = (-t / 0.014).exp();
                let t2 = (t - 0.018).max(0.0);
                let e2 = if t >= 0.018 { (-t2 / 0.016).exp() } else { 0.0 };
                let spk = ((self.phase_a * TAU).sin() * 0.55 + (self.phase_b * TAU).sin() * 0.3)
                    * (e1 * 0.65 + e2 * 0.9);

                self.phase_h = (self.phase_h + 185.0 * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (e1 * 0.75 + e2 * 1.0);
                (spk, hap)
            }
            EVT_SAFE_VAULT_OPEN => {
                // Heavy bolt slide + victorious unlock triad chord
                self.phase_a = (self.phase_a + 523.25 * INV_SR).fract();
                self.phase_b = (self.phase_b + 659.25 * INV_SR).fract();
                self.phase_c = (self.phase_c + 783.99 * INV_SR).fract();
                let t_ch = (t - 0.06).max(0.0);
                let ch_env = if t >= 0.06 {
                    (t_ch / 0.015).min(1.0) * (-t_ch / 0.14).exp()
                } else {
                    0.0
                };
                let chord = ((self.phase_a * TAU).sin()
                    + (self.phase_b * TAU).sin() * 0.8
                    + (self.phase_c * TAU).sin() * 0.7)
                    * 0.25
                    * ch_env;
                let bolt = (-t / 0.045).exp() * noise * 0.4;

                self.phase_h = (self.phase_h + (75.0 + 45.0 * (-t / 0.08).exp()) * INV_SR).fract();
                let hap_bolt = (self.phase_h * TAU).sin() * (-t / 0.065).exp();
                let hap_chime = (self.phase_h * 2.0 * TAU).sin() * ch_env * 0.65;
                (bolt + chord, hap_bolt + hap_chime)
            }
            EVT_TOUCHPAD_CLICK => {
                // Ultra-crisp 6ms micro-switch click
                self.phase_a = (self.phase_a + 1600.0 * INV_SR).fract();
                let spk = (self.phase_a * TAU).sin() * (-t / 0.0028).exp() * 0.45
                    + noise * (-t / 0.0012).exp() * 0.35;

                self.phase_h = (self.phase_h + 235.0 * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (-t / 0.0032).exp() * 0.95;
                (spk, hap)
            }
            EVT_IMPACT_BOOM => {
                // Seismic shockwave 135 -> 36 Hz + filtered rumble
                let f = 36.0 + 105.0 * (-t / 0.055).exp();
                self.phase_a = (self.phase_a + f * INV_SR).fract();
                let sub = (self.phase_a * TAU).sin() * (-t / 0.14).exp();
                let debris = self.bandpass_noise(noise, 0.05, 0.95) * (-t / 0.16).exp() * 0.85;

                self.phase_h = (self.phase_h + f * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (-t / 0.12).exp() * 1.15;
                (sub * 0.75 + debris, hap)
            }
            EVT_ABS_PULSE => {
                // Tight brake-caliper dual pulse
                let p1 = (-t / 0.012).exp();
                let p2 = if t >= 0.025 { (-(t - 0.025) / 0.012).exp() } else { 0.0 };
                let env = p1 + p2 * 0.85;
                self.phase_a = (self.phase_a + 180.0 * INV_SR).fract();
                self.phase_h = (self.phase_h + 85.0 * INV_SR).fract();
                let spk = (self.phase_a * TAU).sin() * env * 0.35;
                let hap = (self.phase_h * TAU).sin() * env * 0.95;
                (spk, hap)
            }
            EVT_GEAR_SHIFT => {
                // Sequential gearbox synchromesh clunk + exhaust blip
                let e1 = (-t / 0.015).exp();
                let e2 = if t >= 0.028 { (-(t - 0.028) / 0.022).exp() } else { 0.0 };
                self.phase_a = (self.phase_a + 420.0 * INV_SR).fract();
                self.phase_b = (self.phase_b + 145.0 * INV_SR).fract();
                let spk = (self.phase_a * TAU).sin() * e1 * 0.35
                    + (self.phase_b * TAU).sin() * e2 * 0.55
                    + noise * (-t / 0.008).exp() * 0.25;

                self.phase_h = (self.phase_h + (140.0 * e1 + 95.0 * e2).max(80.0) * INV_SR).fract();
                let hap = (self.phase_h * TAU).sin() * (e1 * 0.75 + e2 * 1.0);
                (spk, hap)
            }
            _ => (0.0, 0.0),
        };

        let s_out = spk * self.intensity;
        let h_out = hap * self.intensity;
        (
            s_out * self.pan_l,
            s_out * self.pan_r,
            h_out * self.hap_l,
            h_out * self.hap_r,
        )
    }

    #[inline]
    fn bandpass_noise(&mut self, noise: f32, lp_alpha: f32, hp_r: f32) -> f32 {
        self.lp_state += lp_alpha * (noise - self.lp_state);
        let y = self.lp_state - self.hp_prev + hp_r * self.hp_y;
        self.hp_prev = self.lp_state;
        self.hp_y = y;
        y
    }
}

// =============================================================================
// SynthEngine (Continuous Modes + Live Engine + Polyphonic Events + Audio->Haptics)
// =============================================================================

pub struct SynthEngine {
    mode: u8,
    param1: f32,
    param2: f32,
    param3: f32,
    gain_l: f32,
    gain_r: f32,

    // Continuous oscillator & sequencer state
    phase_main: f32,
    phase_sub: f32,
    sweep_phase: f32,
    step_timer: f32,
    step_side: bool,
    step_env: f32,
    step_phase: f32,
    impact_timer: f32,
    impact_env: f32,
    impact_phase: f32,
    rain_env_l: f32,
    rain_env_r: f32,
    rain_phase_l: f32,
    rain_phase_r: f32,
    terrain_lp: f32,

    // Live Supercar Engine state
    eng_active: bool,
    eng_rpm_target: f32,
    eng_rpm_smooth: f32,
    eng_throttle: f32,
    eng_brake_abs: f32,
    eng_phase: f32,
    abs_phase: f32,
    abs_pulse_phase: f32,

    // Event pool
    voices: [EventVoice; EVENT_POOL_SIZE],
    next_voice_slot: usize,

    // Audio-to-Haptics filters (L/R independent)
    dc_l: DcBlocker,
    dc_r: DcBlocker,
    lpf_l: BiquadLpf,
    lpf_r: BiquadLpf,
    cached_cutoff_hz: f32,

    rng: u32,
}

impl Default for SynthEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SynthEngine {
    pub fn new() -> Self {
        let mut lpf_l = BiquadLpf::default();
        let mut lpf_r = BiquadLpf::default();
        lpf_l.set_butterworth(180.0);
        lpf_r.set_butterworth(180.0);

        Self {
            mode: SYNTH_SILENT,
            param1: 0.0,
            param2: 0.0,
            param3: 0.0,
            gain_l: 1.0,
            gain_r: 1.0,
            phase_main: 0.0,
            phase_sub: 0.0,
            sweep_phase: 0.0,
            step_timer: 0.0,
            step_side: false,
            step_env: 0.0,
            step_phase: 0.0,
            impact_timer: 0.0,
            impact_env: 0.0,
            impact_phase: 0.0,
            rain_env_l: 0.0,
            rain_env_r: 0.0,
            rain_phase_l: 0.0,
            rain_phase_r: 0.0,
            terrain_lp: 0.0,
            eng_active: false,
            eng_rpm_target: 0.15,
            eng_rpm_smooth: 0.15,
            eng_throttle: 0.0,
            eng_brake_abs: 0.0,
            eng_phase: 0.0,
            abs_phase: 0.0,
            abs_pulse_phase: 0.0,
            voices: [EventVoice::default(); EVENT_POOL_SIZE],
            next_voice_slot: 0,
            dc_l: DcBlocker::new(20.0),
            dc_r: DcBlocker::new(20.0),
            lpf_l,
            lpf_r,
            cached_cutoff_hz: 180.0,
            rng: 0x9E37_79B9,
        }
    }

    pub fn set_mode(
        &mut self,
        mode: u8,
        param1: f32,
        param2: f32,
        param3: f32,
        gain_l: f32,
        gain_r: f32,
    ) {
        let mode_changed = self.mode != mode;
        self.mode = mode;
        self.param1 = if param1.is_finite() { param1 } else { 0.0 };
        self.param2 = if param2.is_finite() { param2 } else { 0.0 };
        self.param3 = if param3.is_finite() { param3 } else { 0.0 };
        self.gain_l = if gain_l.is_finite() { gain_l.clamp(0.0, 2.0) } else { 1.0 };
        self.gain_r = if gain_r.is_finite() { gain_r.clamp(0.0, 2.0) } else { 1.0 };
        if mode_changed {
            if mode == SYNTH_FOOTSTEPS {
                self.step_timer = 10.0;
            } else if mode == SYNTH_IMPACT_LOOP {
                self.impact_timer = 10.0;
            }
        }
    }

    pub fn trigger_event(&mut self, event_id: u8, intensity: f32, pan: f32) {
        if event_id == 0 {
            return;
        }
        let mut slot = None;
        for i in 0..EVENT_POOL_SIZE {
            if !self.voices[i].active {
                slot = Some(i);
                break;
            }
        }
        let idx = slot.unwrap_or_else(|| {
            let s = self.next_voice_slot;
            self.next_voice_slot = (self.next_voice_slot + 1) % EVENT_POOL_SIZE;
            s
        });
        let amp = if intensity.is_finite() { intensity } else { 1.0 };
        let p = if pan.is_finite() { pan } else { 0.0 };
        self.voices[idx] = EventVoice::trigger(event_id, amp, p);
    }

    pub fn set_engine(&mut self, active: bool, rpm_norm: f32, throttle: f32, brake_abs: f32) {
        self.eng_active = active;
        self.eng_rpm_target = if rpm_norm.is_finite() { rpm_norm.clamp(0.0, 1.0) } else { 0.0 };
        self.eng_throttle = if throttle.is_finite() { throttle.clamp(0.0, 1.0) } else { 0.0 };
        self.eng_brake_abs = if brake_abs.is_finite() { brake_abs.clamp(0.0, 1.0) } else { 0.0 };
    }

    pub fn render_block(
        &mut self,
        speaker_stereo_512: &mut [f32; 1024],
        haptic_stereo_512: &mut [f32; 1024],
        bt_haptic_64: &mut [i8; 64],
    ) {
        for frame in 0..512 {
            let noise = self.next_rand_bipolar();
            let (mut spk_l, mut spk_r, mut hap_l, mut hap_r) = self.render_continuous_sample(noise);

            if self.eng_active {
                let (es_l, es_r, eh_l, eh_r) = self.render_live_engine_sample(noise);
                spk_l += es_l;
                spk_r += es_r;
                hap_l += eh_l;
                hap_r += eh_r;
            }

            for v in &mut self.voices {
                if v.active {
                    let (vs_l, vs_r, vh_l, vh_r) = v.tick(noise);
                    spk_l += vs_l;
                    spk_r += vs_r;
                    hap_l += vh_l;
                    hap_r += vh_r;
                }
            }

            let idx = frame * 2;
            speaker_stereo_512[idx] = spk_l.tanh();
            speaker_stereo_512[idx + 1] = spk_r.tanh();
            haptic_stereo_512[idx] = hap_l.tanh();
            haptic_stereo_512[idx + 1] = hap_r.tanh();
        }

        decimate_512_to_bt_64(haptic_stereo_512, bt_haptic_64);
    }

    pub fn audio_to_haptics(
        &mut self,
        in_stereo_512: &[f32; 1024],
        cutoff_hz: f32,
        gain: f32,
        amp_cap: u8,
        out_haptic_512: &mut [f32; 1024],
        out_bt_64: &mut [i8; 64],
    ) {
        let fc = if cutoff_hz.is_finite() && cutoff_hz > 0.0 {
            cutoff_hz.clamp(20.0, 500.0)
        } else {
            180.0
        };
        if (fc - self.cached_cutoff_hz).abs() > 0.25 {
            self.lpf_l.set_butterworth(fc);
            self.lpf_r.set_butterworth(fc);
            self.cached_cutoff_hz = fc;
        }

        let g = if gain.is_finite() { gain.clamp(0.0, 12.0) } else { 1.0 };
        let cap_norm = (amp_cap.min(127) as f32) / 127.0;

        for frame in 0..512 {
            let idx = frame * 2;
            let in_l = if in_stereo_512[idx].is_finite() { in_stereo_512[idx] } else { 0.0 };
            let in_r = if in_stereo_512[idx + 1].is_finite() { in_stereo_512[idx + 1] } else { 0.0 };

            let dc_clean_l = self.dc_l.process(in_l);
            let dc_clean_r = self.dc_r.process(in_r);

            let filt_l = self.lpf_l.process(dc_clean_l);
            let filt_r = self.lpf_r.process(dc_clean_r);

            out_haptic_512[idx] = ((filt_l * g).tanh() * cap_norm).clamp(-cap_norm, cap_norm);
            out_haptic_512[idx + 1] = ((filt_r * g).tanh() * cap_norm).clamp(-cap_norm, cap_norm);
        }

        decimate_512_to_bt_64(out_haptic_512, out_bt_64);
    }

    fn render_continuous_sample(&mut self, noise: f32) -> (f32, f32, f32, f32) {
        let (spk_l, spk_r, hap_l, hap_r) = match self.mode {
            SYNTH_PURE_TONE => {
                let freq = self.param1.clamp(20.0, 500.0);
                let wave_sel = self.param2.round() as i32;
                let spk_mix = self.param3.clamp(0.0, 1.0);

                self.phase_main = (self.phase_main + freq * INV_SR).fract();
                let w = match wave_sel {
                    1 => 4.0 * (self.phase_main - 0.5).abs() - 1.0, // triangle
                    2 => {
                        if self.phase_main < 0.5 { 0.75 } else { -0.75 }
                    } // square
                    _ => (self.phase_main * TAU).sin(), // sine
                };
                // Audible octave harmonic if pure tone is very low sub-bass so speaker remains audible
                let spk_freq = if freq < 70.0 { freq * 2.0 } else { freq };
                self.phase_sub = (self.phase_sub + spk_freq * INV_SR).fract();
                let spk_w = (self.phase_sub * TAU).sin() * 0.45 * spk_mix;
                (spk_w, spk_w, w * 0.85, w * 0.85)
            }
            SYNTH_FREQ_SWEEP => {
                let rate = if self.param1 > 0.05 { self.param1.clamp(0.05, 2.0) } else { 0.25 };
                let spk_mix = if self.param3 > 0.0 { self.param3.clamp(0.0, 1.0) } else { 0.35 };
                self.sweep_phase = (self.sweep_phase + rate * INV_SR).fract();
                // Triangle LFO 0..1..0 sweeping exponentially between 30 Hz and 350 Hz
                let tri = 1.0 - (self.sweep_phase * 2.0 - 1.0).abs();
                let freq = 30.0 * (350.0f32 / 30.0).powf(tri);
                self.phase_main = (self.phase_main + freq * INV_SR).fract();
                let s = (self.phase_main * TAU).sin();
                (s * 0.35 * spk_mix, s * 0.35 * spk_mix, s * 0.85, s * 0.85)
            }
            SYNTH_FOOTSTEPS => {
                let bpm = if self.param1 > 10.0 { self.param1.clamp(40.0, 240.0) } else { 112.0 };
                let surface = self.param2.round() as i32;
                let step_period = 60.0 / bpm;

                self.step_timer += INV_SR;
                if self.step_timer >= step_period {
                    self.step_timer = if self.step_timer > step_period * 2.0 {
                        0.0
                    } else {
                        self.step_timer - step_period
                    };
                    self.step_side = !self.step_side;
                    self.step_env = 1.0;
                    self.step_phase = 0.0;
                }

                let (hap_freq, env_tau, spk_sig) = match surface {
                    1 => {
                        // Gravel: punchy thud + crunchy pebble burst
                        self.phase_sub = (self.phase_sub + 620.0 * INV_SR).fract();
                        let crunch = noise * (0.4 + 0.6 * (self.phase_sub * TAU).sin().abs());
                        (115.0, 0.032, crunch * 0.55)
                    }
                    2 => {
                        // Metal: sharp clang + dual metallic partials
                        self.phase_sub = (self.phase_sub + 780.0 * INV_SR).fract();
                        self.phase_main = (self.phase_main + 1540.0 * INV_SR).fract();
                        let clang = (self.phase_sub * TAU).sin() * 0.45
                            + (self.phase_main * TAU).sin() * 0.35;
                        (155.0, 0.028, clang * 0.65)
                    }
                    _ => {
                        // Grass: soft muffled step + brush swish
                        self.terrain_lp += 0.14 * (noise - self.terrain_lp);
                        (80.0, 0.038, self.terrain_lp * 0.50)
                    }
                };

                self.step_phase = (self.step_phase + hap_freq * INV_SR).fract();
                let h = (self.step_phase * TAU).sin() * self.step_env * 0.95;
                let s = spk_sig * self.step_env;
                self.step_env *= (-INV_SR / env_tau).exp();

                let (wl, wr) = if self.step_side { (0.18, 1.0) } else { (1.0, 0.18) };
                (s * wl, s * wr, h * wl, h * wr)
            }
            SYNTH_RAIN => {
                let density = if self.param1 > 0.01 { self.param1.clamp(0.05, 1.0) } else { 0.55 };
                let intensity = if self.param2 > 0.01 { self.param2.clamp(0.05, 1.0) } else { 0.75 };

                // Stochastic crisp droplets across L and R coils
                let prob = density * 0.0045;
                if self.next_rand_u01() < prob {
                    self.rain_env_l = (0.45 + 0.55 * self.next_rand_u01()) * intensity;
                }
                if self.next_rand_u01() < prob {
                    self.rain_env_r = (0.45 + 0.55 * self.next_rand_u01()) * intensity;
                }

                self.rain_phase_l = (self.rain_phase_l + 210.0 * INV_SR).fract();
                self.rain_phase_r = (self.rain_phase_r + 235.0 * INV_SR).fract();
                self.phase_main = (self.phase_main + 1650.0 * INV_SR).fract();
                self.phase_sub = (self.phase_sub + 1920.0 * INV_SR).fract();

                let hl = (self.rain_phase_l * TAU).sin() * self.rain_env_l * 0.9;
                let hr = (self.rain_phase_r * TAU).sin() * self.rain_env_r * 0.9;

                self.terrain_lp += 0.25 * (noise - self.terrain_lp);
                let steady_rain = (noise - self.terrain_lp) * 0.08 * density * intensity;
                let sl = steady_rain + (self.phase_main * TAU).sin() * self.rain_env_l * 0.28;
                let sr = steady_rain * 0.9 + (self.phase_sub * TAU).sin() * self.rain_env_r * 0.28;

                let dec = (-INV_SR / 0.0055).exp();
                self.rain_env_l *= dec;
                self.rain_env_r *= dec;

                (sl, sr, hl, hr)
            }
            SYNTH_TERRAIN => {
                let roughness = self.param1.clamp(0.05, 1.0);
                let speed = if self.param2 > 0.01 { self.param2.clamp(0.05, 1.0) } else { 0.55 };

                let bump_rate = 7.0 + speed * 36.0;
                self.phase_main = (self.phase_main + bump_rate * INV_SR).fract();
                let bump_carrier = (self.phase_main * TAU).sin().abs().powf(2.0);
                self.terrain_lp += 0.025 * (noise - self.terrain_lp);

                let hap_freq = 68.0 + roughness * 55.0;
                self.phase_sub = (self.phase_sub + hap_freq * INV_SR).fract();
                let grain = (self.phase_sub * TAU).sin() * (0.45 + 0.55 * bump_carrier) * roughness;
                let micro_l = grain + self.terrain_lp * 1.4 * roughness;
                let micro_r = (self.phase_sub * TAU + 0.7).sin() * (0.45 + 0.55 * bump_carrier) * roughness
                    + self.terrain_lp * 1.4 * roughness;

                let spk = (self.terrain_lp * 0.9 + noise * 0.12 * bump_carrier) * roughness * 0.7;
                (spk, spk, micro_l * 0.85, micro_r * 0.85)
            }
            SYNTH_ENGINE => {
                let rpm = self.param1.clamp(0.0, 1.0);
                let rough = self.param2.clamp(0.0, 1.0);
                let firing_hz = 28.0 + rpm * 145.0;
                self.phase_main = (self.phase_main + firing_hz * INV_SR).fract();

                let p = self.phase_main * TAU;
                let h1 = p.sin();
                let h2 = (2.0 * p).sin() * (0.45 + 0.25 * rough);
                let h3 = (3.0 * p).sin() * (0.20 + 0.20 * rough);
                let sub = (0.5 * p).sin() * (0.35 * rough + 0.25);

                let hap = (h1 * 0.65 + sub * 0.45 + h2 * 0.2) * 0.65;
                let spk = (h1 * 0.35 + h2 * 0.38 + h3 * 0.25 + sub * 0.25 + noise * 0.05 * rpm) * 0.55;
                (spk, spk, hap, hap * 0.96)
            }
            SYNTH_IMPACT_LOOP => {
                let period = if self.param1 > 0.1 {
                    (1.5 / self.param1.clamp(0.2, 4.0)).clamp(0.25, 2.5)
                } else {
                    1.05
                };
                self.impact_timer += INV_SR;
                if self.impact_timer >= period {
                    self.impact_timer = if self.impact_timer > period * 2.0 {
                        0.0
                    } else {
                        self.impact_timer - period
                    };
                    self.impact_env = 1.0;
                    self.impact_phase = 0.0;
                }
                let f = 40.0 + 100.0 * self.impact_env * self.impact_env;
                self.impact_phase = (self.impact_phase + f * INV_SR).fract();
                let sub = (self.impact_phase * TAU).sin() * self.impact_env;
                let spk = sub * 0.65 + noise * self.impact_env * self.impact_env * 0.45;
                self.impact_env *= (-INV_SR / 0.13).exp();
                (spk, spk, sub * 1.1, sub * 1.1)
            }
            _ => (0.0, 0.0, 0.0, 0.0),
        };

        (
            spk_l * self.gain_l,
            spk_r * self.gain_r,
            hap_l * self.gain_l,
            hap_r * self.gain_r,
        )
    }

    fn render_live_engine_sample(&mut self, noise: f32) -> (f32, f32, f32, f32) {
        self.eng_rpm_smooth += (self.eng_rpm_target - self.eng_rpm_smooth) * 0.0025;
        let rpm = self.eng_rpm_smooth;
        let throttle = self.eng_throttle;

        // V8/V10 firing fundamental: ~28 Hz idle -> ~175 Hz redline
        let firing_hz = 28.0 + rpm * 147.0;
        self.eng_phase = (self.eng_phase + firing_hz * INV_SR).fract();
        let p = self.eng_phase * TAU;

        // Cross-plane V8 uneven rumble + sharp intake harmonics when throttle opens
        let burble = (0.5 * p).sin() * (0.38 - 0.12 * rpm);
        let fund = p.sin();
        let h2 = (2.0 * p).sin() * (0.42 + 0.35 * throttle);
        let h3 = (3.0 * p).sin() * (0.20 + 0.38 * throttle);
        let h4 = (4.0 * p).sin() * (0.08 + 0.26 * throttle * rpm);
        let intake = noise * (0.04 + 0.14 * throttle * rpm);

        let spk = (fund * 0.30 + burble * 0.30 + h2 * 0.34 + h3 * 0.25 + h4 * 0.15 + intake)
            * (0.45 + 0.55 * throttle);
        let mut hap_l = (fund * 0.55 + burble * 0.45 + h2 * 0.15) * (0.35 + 0.65 * throttle);
        let mut hap_r = (fund * 0.52 + burble * 0.48 + h2 * 0.15) * (0.35 + 0.65 * throttle);

        let mut spk_l = spk;
        let mut spk_r = spk;

        // ABS rapid hydraulic pulse shudder (~16 Hz envelope modulating ~85 Hz carrier)
        if self.eng_brake_abs > 0.01 {
            self.abs_pulse_phase = (self.abs_pulse_phase + 16.0 * INV_SR).fract();
            self.abs_phase = (self.abs_phase + 85.0 * INV_SR).fract();
            let pulse = if self.abs_pulse_phase < 0.42 { 1.0 } else { 0.12 };
            let abs_h = (self.abs_phase * TAU).sin() * pulse * self.eng_brake_abs * 0.85;
            let abs_s = (self.abs_phase * 2.0 * TAU).sin() * pulse * self.eng_brake_abs * 0.22;
            hap_l += abs_h;
            hap_r += abs_h;
            spk_l += abs_s;
            spk_r += abs_s;
        }

        (spk_l, spk_r, hap_l, hap_r)
    }

    #[inline]
    fn next_rand_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    #[inline]
    fn next_rand_u01(&mut self) -> f32 {
        (self.next_rand_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    #[inline]
    fn next_rand_bipolar(&mut self) -> f32 {
        self.next_rand_u01() * 2.0 - 1.0
    }
}
