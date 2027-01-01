//! Real-time 4-channel 48 kHz UAC -> Bluetooth DualSense Audio/Haptics Pipeline
//! plus PS5-Native State Piggybacking (`0x90 0x3F` embedded in `0x36` while streaming!).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use dualsense_core::crc::{fill_crc, SEED_BT_OUTPUT};
use dualsense_core::{
    bt_build_audio_0x36, bt_build_audio_0x36_with_state, bt_build_audio_0x39,
    bt_build_audio_control, bt_build_haptics_0x32, SincResampler512To480,
};

/// Authentic pure PlayStation Blue RGB (matches DualSense firmware blue without cyan tint).
pub const PLAYSTATION_BLUE_RGB: (u8, u8, u8) = (0, 0, 255);

/// Lightbar indicator shown when connected over Bluetooth and NOT actively driven by a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleLightbarMode {
    /// Show a single solid color (default: PlayStation Blue `(0, 0, 255)`).
    StaticRgb(u8, u8, u8),
    /// Live battery charge indicator (Green >=60%, Amber 25-59%, Red <25%).
    BatteryCharge,
}

#[inline]
pub fn battery_gradient_rgb(battery_percent: u8) -> (u8, u8, u8) {
    if battery_percent >= 60 {
        (20, 220, 120)
    } else if battery_percent >= 25 {
        (255, 170, 20)
    } else {
        (255, 30, 30)
    }
}

impl IdleLightbarMode {
    #[inline]
    pub fn resolve_rgb(self, battery_percent: u8) -> (u8, u8, u8) {
        match self {
            Self::StaticRgb(r, g, b) => (r, g, b),
            Self::BatteryCharge => battery_gradient_rgb(battery_percent),
        }
    }
}

/// Optional user overrides applied transparently to Death Stranding 2 / game `0x02` output reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightbarMode {
    /// Pass game-driven RGB straight through (e.g., Death Stranding 2 BB mood / chiral alert).
    GameNative,
    /// Override lightbar with a fixed custom RGB color.
    StaticRgb(u8, u8, u8),
    /// Automatically color lightbar green -> amber -> red based on live battery percentage.
    BatteryGradient,
}

#[derive(Debug, Clone, Copy)]
pub struct BridgeAudioOptions {
    pub haptics_gain: f32,
    /// Enhances subtle 8-bit BT footsteps & surface textures with soft-knee micro-boost + soft-limiter.
    pub footstep_boost: bool,
    pub speaker_enabled: bool,
    pub mute_amp_when_silent: bool,
    pub double_frame_0x39: bool,
    pub bt_buffer_length: u8,
    pub max_haptic_latency_ms: usize,
    pub mic_duplex_enabled: bool,
    /// Optional trigger force reduction cap (0 = full 100% native force, 1..7 = -12.5% per step).
    pub trigger_power_cap: u8,
    pub lightbar_mode: LightbarMode,
    /// Color / battery charge indicator kept visible when no game is controlling the lightbar.
    pub idle_lightbar_mode: IdleLightbarMode,
    /// Player LED brightness (0 = High, 1 = Medium, 2 = Low).
    pub led_brightness: u8,
}

impl Default for BridgeAudioOptions {
    fn default() -> Self {
        Self {
            haptics_gain: 1.0,
            footstep_boost: true,
            speaker_enabled: true,
            mute_amp_when_silent: true,
            double_frame_0x39: true,
            bt_buffer_length: 48,
            max_haptic_latency_ms: 60,
            mic_duplex_enabled: false,
            trigger_power_cap: 0,
            lightbar_mode: LightbarMode::GameNative,
            idle_lightbar_mode: IdleLightbarMode::StaticRgb(
                PLAYSTATION_BLUE_RGB.0,
                PLAYSTATION_BLUE_RGB.1,
                PLAYSTATION_BLUE_RGB.2,
            ),
            led_brightness: 0,
        }
    }
}

/// Callback type for encoding 480 stereo f32 frames @ 48 kHz into a 200-byte CELT 10ms CBR Opus frame.
pub type OpusEncodeCallback = Box<dyn FnMut(&[f32; 960]) -> Option<[u8; 200]> + Send>;

/// Lock-free-friendly elastic 4-channel UAC audio -> BT haptics + Opus speaker + BT mic pipeline.
pub struct BridgeAudioPipeline {
    haptics_in: Mutex<HapticsRing>,
    haptic_ready: Condvar,
    speaker_pcm_in: Mutex<VecDeque<f32>>,
    speaker_enc: Mutex<SpeakerEncState>,
    speaker_out: Mutex<SpeakerOutQueue>,
    mic_out: Mutex<VecDeque<i16>>,
    has_opus_flag: AtomicBool,
    speaker_activity_flag: AtomicBool,
    drop_counter: AtomicU64,
}

// 4th-order Butterworth LPF @ fc = 850 Hz, fs = 48,000 Hz (2 cascaded DF-II Transposed biquads).
// Response: 10..400 Hz >= -0.01 dB, 850 Hz = -3.01 dB, 1.5 kHz Nyquist = -19.85 dB, 2.85 kHz = -42.40 dB.
const BW_S1_B0: f32 = 2.9657501749e-3;
const BW_S1_B1: f32 = 5.9315003499e-3;
const BW_S1_B2: f32 = 2.9657501749e-3;
const BW_S1_A1: f32 = -1.9066181031;
const BW_S1_A2: f32 = 9.1848110384e-1;

const BW_S2_B0: f32 = 2.8041138615e-3;
const BW_S2_B1: f32 = 5.6082277229e-3;
const BW_S2_B2: f32 = 2.8041138615e-3;
const BW_S2_A1: f32 = -1.8027055336;
const BW_S2_A2: f32 = 8.1392198901e-1;

#[inline(always)]
fn biquad_df2t(
    x: f32,
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: &mut f32,
    z2: &mut f32,
) -> f32 {
    let y = b0 * x + *z1;
    *z1 = b1 * x - a1 * y + *z2;
    *z2 = b2 * x - a2 * y;
    y
}

struct HapticsRing {
    /// Interleaved stereo f32 samples resampled 16:1 to 3 kHz (Ch 3 & Ch 4 from USB)
    /// via a shift-invariant 4th-order Butterworth IIR LPF (zero high-freq VCM aliasing crackle).
    samples_3khz: VecDeque<f32>,
    max_samples_3khz: usize,
    decim_phase: usize,
    s1_z1_l: f32,
    s1_z2_l: f32,
    s1_z1_r: f32,
    s1_z2_r: f32,
    s2_z1_l: f32,
    s2_z2_l: f32,
    s2_z1_r: f32,
    s2_z2_r: f32,
    primed: bool,
    last_audible: Option<Instant>,
    last_push: Option<Instant>,
    peak_meter: f32,
}

struct SpeakerEncState {
    /// Accumulates 512 stereo frames (1024 floats) at 48 kHz before sinc-resampling to 480 & Opus encoding.
    /// Kept in a separate mutex from `SpeakerOutQueue` so `bt_audio_streamer_loop` NEVER blocks on Opus encoding!
    accum: [f32; 1024],
    accum_pos: usize,
    block_above_cnt: usize,
    block_peak: f32,
    resampler: SincResampler512To480,
    encoder: Option<OpusEncodeCallback>,
    fade_gain: f32,
    last_audible: Option<Instant>,
    was_encoding: bool,
}

struct SpeakerOutQueue {
    has_encoder: bool,
    encoded_frames: VecDeque<[u8; 200]>,
    primed: bool,
    last_audible: Option<Instant>,
}

impl BridgeAudioPipeline {
    pub fn new(max_latency_ms: usize, opus_encoder: Option<OpusEncodeCallback>) -> Self {
        // 3 kHz = 3 stereo frames/ms -> * 2 floats/frame = 6 floats/ms
        // Floor at 160 stereo frames (53.3 ms) so 96-sample double-frame priming + USB bursts never drop frames!
        let max_frames_3khz = (max_latency_ms.clamp(20, 200) * 3).max(160);
        let has_encoder = opus_encoder.is_some();
        Self {
            haptics_in: Mutex::new(HapticsRing {
                samples_3khz: VecDeque::with_capacity(max_frames_3khz * 2),
                max_samples_3khz: max_frames_3khz * 2,
                decim_phase: 0,
                s1_z1_l: 0.0,
                s1_z2_l: 0.0,
                s1_z1_r: 0.0,
                s1_z2_r: 0.0,
                s2_z1_l: 0.0,
                s2_z2_l: 0.0,
                s2_z1_r: 0.0,
                s2_z2_r: 0.0,
                primed: false,
                last_audible: None,
                last_push: None,
                peak_meter: 0.0,
            }),
            haptic_ready: Condvar::new(),
            speaker_pcm_in: Mutex::new(VecDeque::with_capacity(6144)),
            speaker_enc: Mutex::new(SpeakerEncState {
                accum: [0.0; 1024],
                accum_pos: 0,
                block_above_cnt: 0,
                block_peak: 0.0,
                resampler: SincResampler512To480::new(),
                encoder: opus_encoder,
                fade_gain: 0.0,
                last_audible: None,
                was_encoding: false,
            }),
            speaker_out: Mutex::new(SpeakerOutQueue {
                has_encoder,
                encoded_frames: VecDeque::with_capacity(6),
                primed: false,
                last_audible: None,
            }),
            mic_out: Mutex::new(VecDeque::with_capacity(9600)),
            has_opus_flag: AtomicBool::new(has_encoder),
            speaker_activity_flag: AtomicBool::new(false),
            drop_counter: AtomicU64::new(0),
        }
    }

    pub fn drop_count(&self) -> u64 {
        self.drop_counter.load(Ordering::Relaxed)
    }

    pub fn notify_all(&self) {
        self.haptic_ready.notify_all();
    }

    /// Blocks cleanly in a deadline loop until at least `needed_stereo` 3 kHz stereo frames are ready
    /// or `timeout` elapses (prevents spurious early wakeups).
    pub fn wait_haptic_ready(&self, needed_stereo: usize, timeout: Duration) -> usize {
        let deadline = Instant::now() + timeout;
        let Ok(mut guard) = self.haptics_in.lock() else {
            return 0;
        };
        loop {
            let avail = guard.samples_3khz.len() / 2;
            if avail >= needed_stereo {
                return avail;
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return avail;
            };
            if rem.is_zero() {
                return avail;
            }
            guard = match self.haptic_ready.wait_timeout(guard, rem) {
                Ok((g, res)) => {
                    if res.timed_out() {
                        return g.samples_3khz.len() / 2;
                    }
                    g
                }
                Err(_) => return 0,
            };
        }
    }

    pub fn is_haptics_primed(&self) -> bool {
        self.haptics_in
            .lock()
            .map(|h| h.primed)
            .unwrap_or(false)
    }

    /// Trims excess idle silence frames without bumping `drop_counter` so paused streams never accumulate 60 ms lag.
    pub fn trim_haptics_to(&self, max_stereo: usize) {
        if let Ok(mut h) = self.haptics_in.lock() {
            let target_floats = max_stereo * 2;
            while h.samples_3khz.len() > target_floats {
                h.samples_3khz.pop_front();
                h.samples_3khz.pop_front();
            }
            if max_stereo == 0 || h.samples_3khz.is_empty() {
                h.primed = false;
            }
        }
    }

    /// Blocks on `haptic_ready` with 0% CPU while an open USB stream is silent until either real haptic energy
    /// arrives or speaker audio becomes active (`spk_allowed`).
    pub fn wait_for_audio_activity(&self, spk_allowed: bool, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let Ok(mut guard) = self.haptics_in.lock() else {
            return false;
        };
        loop {
            let hap_active = guard
                .last_audible
                .map(|t| t.elapsed() < Duration::from_millis(250))
                .unwrap_or(false);
            let spk_active = spk_allowed && self.speaker_activity_flag.load(Ordering::Acquire);
            if hap_active || spk_active {
                return true;
            }
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            if rem.is_zero() {
                return false;
            }
            guard = match self.haptic_ready.wait_timeout(guard, rem) {
                Ok((g, res)) => {
                    if res.timed_out() {
                        let hap_after = g
                            .last_audible
                            .map(|t| t.elapsed() < Duration::from_millis(250))
                            .unwrap_or(false);
                        let spk_after =
                            spk_allowed && self.speaker_activity_flag.load(Ordering::Acquire);
                        return hap_after || spk_after;
                    }
                    g
                }
                Err(_) => return false,
            };
        }
    }

    pub fn set_max_latency_ms(&self, max_latency_ms: usize) {
        if let Ok(mut h) = self.haptics_in.lock() {
            h.max_samples_3khz = (max_latency_ms.clamp(20, 200) * 3).max(160) * 2;
        }
    }

    pub fn has_opus_encoder(&self) -> bool {
        self.speaker_out
            .lock()
            .map(|s| s.has_encoder)
            .unwrap_or(false)
    }

    /// Ingests one 1-ms (or N-frame) USB 4-channel 16-bit 48 kHz PCM packet (`[spkL, spkR, hapL, hapR]`).
    pub fn push_usb_4ch_pcm(&self, bytes: &[u8], speaker_enabled: bool) {
        self.push_usb_4ch_pcm_ex(bytes, speaker_enabled, true);
    }

    /// Ingests 4-channel 48 kHz PCM synchronously (runs haptics LPF + speaker Sinc/Opus).
    /// Used by CLI/tests and `test_play_sound`.
    pub fn push_usb_4ch_pcm_ex(&self, bytes: &[u8], speaker_enabled: bool, mute_amp_when_silent: bool) {
        let should_notify = self.push_usb_4ch_pcm_inner(bytes, speaker_enabled, false);
        let encoded_any = if speaker_enabled {
            self.drain_speaker_encoder(mute_amp_when_silent)
        } else {
            false
        };
        if should_notify || encoded_any {
            self.haptic_ready.notify_one();
        }
    }

    /// Ultra-fast 4-channel 48 kHz PCM ingestion for the USB/IP TCP reader thread (`urb_loop`):
    /// runs Ch 3/4 Butterworth haptics decimation and buffers raw Ch 1/2 speaker PCM without
    /// blocking `urb_loop` on Sinc resampling or CELT Opus encoding.
    pub fn push_usb_4ch_pcm_fast(&self, bytes: &[u8], speaker_enabled: bool) {
        let _ = self.push_usb_4ch_pcm_inner(bytes, speaker_enabled, true);
    }

    fn push_usb_4ch_pcm_inner(&self, bytes: &[u8], speaker_enabled: bool, notify_now: bool) -> bool {
        let frames = bytes.len() / 8;
        if frames == 0 {
            return false;
        }
        let now = Instant::now();
        let mut notify_hap = false;
        let mut spk_audible = false;

        // 1. Haptics path (Channels 3 & 4 -> 3 kHz Voice Coil Actuators via 4th-order Butterworth IIR LPF)
        if let Ok(mut h_guard) = self.haptics_in.lock() {
            let h = &mut *h_guard;
            let mut audible = false;
            let mut block_peak: f32 = 0.0;
            for i in 0..frames {
                let o = i * 8;
                let hl = i16::from_le_bytes([bytes[o + 4], bytes[o + 5]]) as f32 / 32768.0;
                let hr = i16::from_le_bytes([bytes[o + 6], bytes[o + 7]]) as f32 / 32768.0;
                let al = hl.abs();
                let ar = hr.abs();
                if al > 1.0 / 256.0 || ar > 1.0 / 256.0 {
                    audible = true;
                }
                block_peak = block_peak.max(al).max(ar);

                let y1_l = biquad_df2t(
                    hl,
                    BW_S1_B0,
                    BW_S1_B1,
                    BW_S1_B2,
                    BW_S1_A1,
                    BW_S1_A2,
                    &mut h.s1_z1_l,
                    &mut h.s1_z2_l,
                );
                let y2_l = biquad_df2t(
                    y1_l,
                    BW_S2_B0,
                    BW_S2_B1,
                    BW_S2_B2,
                    BW_S2_A1,
                    BW_S2_A2,
                    &mut h.s2_z1_l,
                    &mut h.s2_z2_l,
                );
                let y1_r = biquad_df2t(
                    hr,
                    BW_S1_B0,
                    BW_S1_B1,
                    BW_S1_B2,
                    BW_S1_A1,
                    BW_S1_A2,
                    &mut h.s1_z1_r,
                    &mut h.s1_z2_r,
                );
                let y2_r = biquad_df2t(
                    y1_r,
                    BW_S2_B0,
                    BW_S2_B1,
                    BW_S2_B2,
                    BW_S2_A1,
                    BW_S2_A2,
                    &mut h.s2_z1_r,
                    &mut h.s2_z2_r,
                );

                h.decim_phase += 1;
                if h.decim_phase == 16 {
                    h.samples_3khz.push_back(y2_l.clamp(-1.0, 1.0));
                    h.samples_3khz.push_back(y2_r.clamp(-1.0, 1.0));
                    h.decim_phase = 0;
                }
            }
            if !audible {
                // Flush decaying DF2T states below 1e-20 to 0.0 to prevent x86 IEEE-754 subnormal stalls
                for z in [
                    &mut h.s1_z1_l,
                    &mut h.s1_z2_l,
                    &mut h.s1_z1_r,
                    &mut h.s1_z2_r,
                    &mut h.s2_z1_l,
                    &mut h.s2_z2_l,
                    &mut h.s2_z1_r,
                    &mut h.s2_z2_r,
                ] {
                    if z.abs() < 1e-20 {
                        *z = 0.0;
                    }
                }
            }
            h.last_push = Some(now);
            if audible {
                h.last_audible = Some(now);
            }
            // Fast attack / smooth release peak meter for live diagnostics
            h.peak_meter = (h.peak_meter * 0.92).max(block_peak);
            let mut dropped_h = false;
            while h.samples_3khz.len() > h.max_samples_3khz {
                h.samples_3khz.pop_front();
                h.samples_3khz.pop_front();
                dropped_h = true;
            }
            if dropped_h {
                self.drop_counter.fetch_add(1, Ordering::Relaxed);
            }
            notify_hap = audible || h.samples_3khz.len() >= 64;
        }

        // 2. Buffer raw Ch 1 & 2 speaker PCM cleanly (<2 us) so Opus encoding runs on BT streamer thread
        if speaker_enabled && self.has_opus_flag.load(Ordering::Relaxed) {
            if let Ok(mut q) = self.speaker_pcm_in.lock() {
                for i in 0..frames {
                    let o = i * 8;
                    let sl = i16::from_le_bytes([bytes[o], bytes[o + 1]]) as f32 / 32768.0;
                    let sr = i16::from_le_bytes([bytes[o + 2], bytes[o + 3]]) as f32 / 32768.0;
                    if sl.abs() > 1.0 / 512.0 || sr.abs() > 1.0 / 512.0 {
                        spk_audible = true;
                    }
                    q.push_back(sl);
                    q.push_back(sr);
                }
                while q.len() > 6144 {
                    q.pop_front();
                    q.pop_front();
                }
            }
            if spk_audible {
                self.speaker_activity_flag.store(true, Ordering::Release);
            }
        }

        let should_notify = notify_hap || spk_audible;
        if notify_now && should_notify {
            self.haptic_ready.notify_one();
        }
        should_notify
    }

    /// Encodes all pending Ch 1 & 2 speaker PCM from `speaker_pcm_in` through Sinc512->480 + CELT Opus.
    /// Called on `ds-win-bt-audio` right after waking so `urb_loop` never stalls on Opus DSP.
    pub fn drain_speaker_encoder(&self, mute_amp_when_silent: bool) -> bool {
        if !self.has_opus_flag.load(Ordering::Relaxed) {
            return false;
        }
        let mut raw_samples = [0.0f32; 6144];
        let count = if let Ok(mut q) = self.speaker_pcm_in.lock() {
            let n = q.len().min(raw_samples.len());
            for dst in raw_samples.iter_mut().take(n) {
                *dst = q.pop_front().unwrap_or(0.0);
            }
            n
        } else {
            0
        };
        if count == 0 {
            return false;
        }

        let now = Instant::now();
        let mut produced_pkts: [Option<[u8; 200]>; 8] = [None; 8];
        let mut produced_cnt = 0usize;
        let mut cleared = false;
        let mut saw_audible = false;
        let mut active_window_elapsed = false;

        if let Ok(mut s) = self.speaker_enc.lock() {
            if s.encoder.is_none() {
                return false;
            }
            for pair in raw_samples[..count].chunks_exact(2) {
                let sl = pair[0];
                let sr = pair[1];
                let al = sl.abs();
                let ar = sr.abs();
                s.block_peak = s.block_peak.max(al).max(ar);
                if al > 1.0 / 512.0 || ar > 1.0 / 512.0 {
                    s.block_above_cnt += 1;
                }
                let pos = s.accum_pos;
                s.accum[pos] = sl;
                s.accum[pos + 1] = sr;
                s.accum_pos += 2;
                if s.accum_pos == 1024 {
                    s.accum_pos = 0;
                    let block_audible = s.block_above_cnt >= 4 || s.block_peak > 1.0 / 256.0;
                    s.block_above_cnt = 0;
                    s.block_peak = 0.0;
                    if block_audible {
                        s.last_audible = Some(now);
                        saw_audible = true;
                    }
                    let elapsed = s.last_audible.map(|t| now.duration_since(t));
                    active_window_elapsed = !block_audible
                        && elapsed
                            .map(|d| d >= Duration::from_millis(250))
                            .unwrap_or(true);
                    let keep_encoding = !mute_amp_when_silent
                        || elapsed
                            .map(|d| d < Duration::from_millis(650))
                            .unwrap_or(false);
                    if !keep_encoding {
                        s.resampler.reset();
                        s.fade_gain = 0.0;
                        if s.was_encoding {
                            cleared = true;
                            s.was_encoding = false;
                        }
                        produced_cnt = 0;
                        continue;
                    }
                    s.was_encoding = true;
                    cleared = false;
                    let mut out_480 = [0.0f32; 960];
                    let accum_copy = s.accum;
                    s.resampler.process(&accum_copy, &mut out_480);

                    // Software fade-out begins at 380 ms (70 ms BEFORE hardware 0x31 mute at 450 ms)
                    // so the 4 ms ramp & silence clear the BT jitter buffer with zero click!
                    let target_gain = if !mute_amp_when_silent
                        || elapsed
                            .map(|d| d < Duration::from_millis(380))
                            .unwrap_or(false)
                    {
                        1.0f32
                    } else {
                        0.0f32
                    };
                    let start_gain = s.fade_gain;
                    if (target_gain - start_gain).abs() > 1e-4 {
                        let ramp_frames = 192usize;
                        for idx in 0..480 {
                            let frac = ((idx + 1) as f32 / ramp_frames as f32).min(1.0);
                            let g = start_gain + (target_gain - start_gain) * frac;
                            out_480[idx * 2] = (out_480[idx * 2] * g).clamp(-0.98, 0.98);
                            out_480[idx * 2 + 1] =
                                (out_480[idx * 2 + 1] * g).clamp(-0.98, 0.98);
                        }
                    } else {
                        for sample in out_480.iter_mut() {
                            *sample = (*sample * target_gain).clamp(-0.98, 0.98);
                        }
                    }
                    s.fade_gain = target_gain;

                    if let Some(ref mut enc) = s.encoder {
                        if let Some(pkt) = enc(&out_480) {
                            if produced_cnt < produced_pkts.len() {
                                produced_pkts[produced_cnt] = Some(pkt);
                                produced_cnt += 1;
                            }
                        }
                    }
                }
            }
            if s.block_peak > 1.0 / 256.0 || s.block_above_cnt >= 4 {
                active_window_elapsed = false;
            }
        }

        let mut out_empty = true;
        if saw_audible || cleared || produced_cnt > 0 {
            if let Ok(mut out) = self.speaker_out.lock() {
                if saw_audible {
                    out.last_audible = Some(now);
                }
                if cleared {
                    out.encoded_frames.clear();
                    out.primed = false;
                }
                let mut dropped_s = false;
                for slot in produced_pkts.iter().take(produced_cnt) {
                    if let Some(pkt) = *slot {
                        out.encoded_frames.push_back(pkt);
                        while out.encoded_frames.len() > 6 {
                            out.encoded_frames.pop_front();
                            dropped_s = true;
                        }
                    }
                }
                out_empty = out.encoded_frames.is_empty();
                if dropped_s {
                    self.drop_counter.fetch_add(1, Ordering::Relaxed);
                }
            }
        } else if active_window_elapsed {
            if let Ok(out) = self.speaker_out.lock() {
                out_empty = out.encoded_frames.is_empty();
            }
        }

        if saw_audible {
            self.speaker_activity_flag.store(true, Ordering::Release);
        } else if cleared || (active_window_elapsed && out_empty) {
            self.speaker_activity_flag.store(false, Ordering::Release);
        }

        saw_audible || produced_cnt > 0
    }

    pub fn clear_speaker(&self) {
        self.speaker_activity_flag.store(false, Ordering::Release);
        if let Ok(mut q) = self.speaker_pcm_in.lock() {
            q.clear();
        }
        if let Ok(mut enc) = self.speaker_enc.lock() {
            enc.accum.fill(0.0);
            enc.accum_pos = 0;
            enc.block_above_cnt = 0;
            enc.block_peak = 0.0;
            enc.resampler.reset();
            enc.fade_gain = 0.0;
            enc.last_audible = None;
            enc.was_encoding = false;
        }
        if let Ok(mut out) = self.speaker_out.lock() {
            out.encoded_frames.clear();
            out.primed = false;
            out.last_audible = None;
        }
    }

    /// True if real haptic energy arrived within the last `window`.
    pub fn is_haptics_active(&self, window: Duration) -> bool {
        self.haptics_in
            .lock()
            .ok()
            .and_then(|h| h.last_audible)
            .map(|t| t.elapsed() < window)
            .unwrap_or(false)
    }

    /// True if real speaker/headphone audio arrived within the last `window`.
    pub fn is_speaker_active(&self, window: Duration) -> bool {
        self.speaker_out
            .lock()
            .ok()
            .and_then(|s| s.last_audible)
            .map(|t| t.elapsed() < window)
            .unwrap_or(false)
    }

    /// Live Ch 3/4 HD Haptics peak level (`0..=100%`) for diagnostic display.
    pub fn haptics_peak_percent(&self) -> u8 {
        self.haptics_in
            .lock()
            .ok()
            .map(|h| {
                let stale = h
                    .last_push
                    .map(|t| t.elapsed() > Duration::from_millis(250))
                    .unwrap_or(true);
                if stale {
                    0
                } else {
                    (h.peak_meter * 100.0).round().clamp(0.0, 100.0) as u8
                }
            })
            .unwrap_or(0)
    }

    /// Number of 3 kHz stereo haptic samples currently buffered.
    pub fn haptic_samples_3khz_ready(&self) -> usize {
        self.haptics_in
            .lock()
            .ok()
            .map(|h| h.samples_3khz.len() / 2)
            .unwrap_or(0)
    }

    /// Pops one 10.6667 ms haptic frame (32 stereo 3 kHz signed int8 = 64 bytes) using linear scaling.
    pub fn pop_haptic_frame_64(&self, gain: f32) -> ([i8; 64], bool) {
        self.pop_haptic_frame_64_shaped(gain, false)
    }

    /// Pops one 10.6667 ms haptic frame (64 bytes) with optional soft-knee micro-haptics detail boost.
    pub fn pop_haptic_frame_64_shaped(&self, gain: f32, footstep_boost: bool) -> ([i8; 64], bool) {
        let g = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 1.0 };
        let mut out = [0i8; 64];
        let mut has_signal = false;

        let Ok(mut h) = self.haptics_in.lock() else {
            return (out, false);
        };

        for f in 0..32 {
            let sl = h.samples_3khz.pop_front().unwrap_or(0.0);
            let sr = h.samples_3khz.pop_front().unwrap_or(0.0);
            if sl.abs() > 1.0 / 256.0 || sr.abs() > 1.0 / 256.0 {
                has_signal = true;
            }
            let il = shape_haptic_sample(sl, g, footstep_boost);
            let ir = shape_haptic_sample(sr, g, footstep_boost);
            if il != 0 || ir != 0 {
                has_signal = true;
            }
            out[f * 2] = il;
            out[f * 2 + 1] = ir;
        }
        (out, has_signal)
    }

    /// Pops `frames_64_count` (1 or 2) complete 64-byte haptic frames into a stack array (`[i8; 128], len_bytes, has_signal`)
    /// using an explicit `prime_target_stereo` cushion so 1-frame fallbacks cannot prematurely prime double-frame streams!
    pub fn pop_haptic_frames_if_ready(
        &self,
        frames_64_count: usize,
        prime_target_stereo: usize,
        gain: f32,
        footstep_boost: bool,
        allow_short_flush: bool,
    ) -> Option<([i8; 128], usize, bool)> {
        let count = frames_64_count.clamp(1, 2);
        let needed_stereo = count * 32;
        let prime_need = prime_target_stereo.max(needed_stereo);
        let g = if gain.is_finite() { gain.clamp(0.0, 4.0) } else { 1.0 };

        let Ok(mut h) = self.haptics_in.lock() else {
            return None;
        };

        let avail_stereo = h.samples_3khz.len() / 2;
        let usb_stalled = h
            .last_push
            .map(|t| t.elapsed() >= Duration::from_millis(25))
            .unwrap_or(true);
        if !h.primed {
            if avail_stereo < prime_need {
                if !(allow_short_flush && usb_stalled && avail_stereo > 0) {
                    return None;
                }
            } else {
                h.primed = true;
            }
        } else if avail_stereo < needed_stereo {
            if !(allow_short_flush && usb_stalled) {
                return None;
            }
            h.primed = false;
        }

        let mut out = [0i8; 128];
        let mut has_signal = false;
        for f in 0..needed_stereo {
            let sl = h.samples_3khz.pop_front().unwrap_or(0.0);
            let sr = h.samples_3khz.pop_front().unwrap_or(0.0);
            if sl.abs() > 1.0 / 256.0 || sr.abs() > 1.0 / 256.0 {
                has_signal = true;
            }
            let il = shape_haptic_sample(sl, g, footstep_boost);
            let ir = shape_haptic_sample(sr, g, footstep_boost);
            if il != 0 || ir != 0 {
                has_signal = true;
            }
            out[f * 2] = il;
            out[f * 2 + 1] = ir;
        }
        Some((out, count * 64, has_signal))
    }

    /// Single-lock snapshot for `bt_audio_streamer_loop`: `(has_opus, opus_ready, opus_primed, active_450ms)`.
    pub fn speaker_snapshot(&self) -> (bool, usize, bool, bool) {
        self.speaker_out
            .lock()
            .ok()
            .map(|s| {
                let active_450 = s
                    .last_audible
                    .map(|t| t.elapsed() < Duration::from_millis(450))
                    .unwrap_or(false);
                (s.has_encoder, s.encoded_frames.len(), s.primed, active_450)
            })
            .unwrap_or((false, 0, false, false))
    }

    pub fn opus_frames_ready(&self) -> usize {
        self.speaker_out
            .lock()
            .ok()
            .map(|s| s.encoded_frames.len())
            .unwrap_or(0)
    }

    pub fn is_opus_primed(&self) -> bool {
        self.speaker_out
            .lock()
            .ok()
            .map(|s| s.primed)
            .unwrap_or(false)
    }

    /// Takes `count` consecutive 200-byte CELT Opus frames into a stack array (`([u8; 400], len_bytes)`).
    /// Avoids dropping `primed` back to a 3-frame wait on a 1 ms jitter miss while speaker audio is active.
    pub fn take_opus_frames(&self, count: usize) -> Option<([u8; 400], usize)> {
        let mut s = self.speaker_out.lock().ok()?;
        let prime_target = (count + 1).clamp(2, 3);
        if !s.primed && s.encoded_frames.len() < prime_target {
            return None;
        }
        let actively_streaming = s
            .last_audible
            .map(|t| t.elapsed() < Duration::from_millis(450))
            .unwrap_or(false);
        let req = count.clamp(1, 2);
        if s.encoded_frames.len() < req {
            if s.encoded_frames.is_empty() && !actively_streaming {
                s.primed = false;
            }
            return None;
        }
        s.primed = true;
        let mut out = [0u8; 400];
        for i in 0..req {
            if let Some(frame) = s.encoded_frames.pop_front() {
                out[i * 200..(i + 1) * 200].copy_from_slice(&frame);
            }
        }
        Some((out, req * 200))
    }

    /// Pushes decoded 48 kHz mono mic PCM samples from BT `0xD4` Opus frames into the USB mic ring.
    pub fn push_bt_mic_mono_pcm(&self, samples: &[i16]) {
        if let Ok(mut q) = self.mic_out.lock() {
            for &s in samples {
                q.push_back(s);
            }
            while q.len() > 9600 {
                q.pop_front();
            }
        }
    }

    /// Reads 2-channel 16-bit 48 kHz stereo PCM into USB Isochronous IN buffer (duplicates mono mic to L/R).
    pub fn read_usb_mic_2ch_pcm(&self, out_bytes: &mut [u8]) {
        let frames = out_bytes.len() / 4;
        if let Ok(mut q) = self.mic_out.lock() {
            for i in 0..frames {
                let s = q.pop_front().unwrap_or(0);
                let le = s.to_le_bytes();
                let o = i * 4;
                out_bytes[o] = le[0];
                out_bytes[o + 1] = le[1];
                out_bytes[o + 2] = le[0];
                out_bytes[o + 3] = le[1];
            }
        } else {
            out_bytes.fill(0);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut h) = self.haptics_in.lock() {
            h.samples_3khz.clear();
            h.decim_phase = 0;
            h.s1_z1_l = 0.0;
            h.s1_z2_l = 0.0;
            h.s1_z1_r = 0.0;
            h.s1_z2_r = 0.0;
            h.s2_z1_l = 0.0;
            h.s2_z2_l = 0.0;
            h.s2_z1_r = 0.0;
            h.s2_z2_r = 0.0;
            h.primed = false;
            h.peak_meter = 0.0;
            h.last_audible = None;
            h.last_push = None;
        }
        self.clear_speaker();
        if let Ok(mut m) = self.mic_out.lock() {
            m.clear();
        }
    }
}

/// Converts a normalized 3 kHz haptic sample `x` (`-1.0..=1.0`) into DualSense BT signed `i8`.
/// When `footstep_boost` is enabled, applies a smooth soft-knee low-level tactile lift so subtle
/// `-32..-20 dBFS` Death Stranding 2 footsteps/gravel rise cleanly above the 8-bit VCM deadzone
/// while soft-limiting loud explosions above 0.85 to avoid harsh square-wave buzzing.
#[inline]
pub fn shape_haptic_sample(x: f32, gain: f32, footstep_boost: bool) -> i8 {
    let u = x * gain;
    if !footstep_boost {
        return (u * 127.0).round().clamp(-128.0, 127.0) as i8;
    }
    let a = u.abs();
    if a < 0.003 {
        return 0;
    }
    let gate = ((a - 0.003) / 0.009).clamp(0.0, 1.0);
    let r = a / 0.14;
    let mut y = a * (1.0 + (0.65 * gate) / (1.0 + r * r));
    if y > 0.85 {
        y = 0.85 + 0.15 * ((y - 0.85) / 0.15).tanh();
    }
    (u.signum() * y * 127.0).round().clamp(-128.0, 127.0) as i8
}

/// Shared BT packet sequence + packet counter manager with PS5-native state embedding.
pub struct BtProtocolState {
    seq: u8,
    pkt_counter: u8,
}

impl Default for BtProtocolState {
    fn default() -> Self {
        Self::new()
    }
}

impl BtProtocolState {
    pub fn new() -> Self {
        Self {
            seq: 0,
            pkt_counter: 0,
        }
    }

    #[inline]
    pub fn next_seq(&mut self) -> u8 {
        let s = self.seq & 0x0F;
        self.seq = self.seq.wrapping_add(1) & 0x0F;
        s
    }

    pub fn build_audio_control(&mut self, mic_enabled: bool) -> [u8; 142] {
        let seq = self.next_seq();
        bt_build_audio_control(seq, mic_enabled)
    }

    /// Converts a raw 48..64-byte USB Output Report `0x02` (from Death Stranding 2 / `libScePad`)
    /// into a 78-byte Bluetooth `0x31` output report with user overrides applied cleanly.
    pub fn build_bt_0x31_from_usb(
        &mut self,
        usb_0x02: &[u8],
        opts: &BridgeAudioOptions,
        battery_percent: u8,
    ) -> [u8; 78] {
        self.build_bt_0x31_from_usb_guarded(
            usb_0x02,
            opts,
            battery_percent,
            false,
            false,
            false,
            false,
            false,
            false,
        )
    }

    /// Full 63-byte `SetStateData` USB `0x02` -> BT `0x31` conversion (preserving Edge bytes `48..63`
    /// like `DS5Dongle`), active-HD-haptics guard against classic-rumble takeover,
    /// and strict speaker mute / MicMute / HeadphoneMute preservation!
    #[allow(clippy::too_many_arguments)]
    pub fn build_bt_0x31_from_usb_guarded(
        &mut self,
        usb_0x02: &[u8],
        opts: &BridgeAudioOptions,
        battery_percent: u8,
        haptics_active: bool,
        real_haptics_signal: bool,
        force_mute_speaker: bool,
        headphones_plugged: bool,
        mic_muted_hw: bool,
        mute_headphones: bool,
    ) -> [u8; 78] {
        let usb_patched = patch_usb_output_0x02_ext(
            usb_0x02,
            opts,
            battery_percent,
            haptics_active,
            real_haptics_signal,
            force_mute_speaker,
            headphones_plugged,
            mic_muted_hw,
            mute_headphones,
        );
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[1] = self.next_seq() << 4;
        pkt[2] = 0x10; // DS_OUTPUT_TAG
        pkt[3..66].copy_from_slice(&usb_patched[1..64]);
        fill_crc(SEED_BT_OUTPUT, &mut pkt);
        pkt
    }

    /// Builds a PS5-native 398-byte `0x36` carrying an embedded `0x90 0x3F` USB `0x02` state block
    /// alongside 1 frame of HD haptics (and optional 200B Opus speaker audio).
    pub fn build_bt_0x36_embedded_usb_state(
        &mut self,
        usb_0x02: &[u8],
        opts: &BridgeAudioOptions,
        battery_percent: u8,
        headphones: bool,
        hap_64: &[i8; 64],
        opus_200: Option<&[u8; 200]>,
    ) -> [u8; 398] {
        self.build_bt_0x36_embedded_usb_state_full(
            usb_0x02,
            opts,
            battery_percent,
            headphones,
            !opts.speaker_enabled || opus_200.is_none(),
            false,
            false,
            opts.bt_buffer_length,
            true,
            hap_64,
            opus_200,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_bt_0x36_embedded_usb_state_full(
        &mut self,
        usb_0x02: &[u8],
        opts: &BridgeAudioOptions,
        battery_percent: u8,
        headphones: bool,
        force_mute_speaker: bool,
        mic_muted_hw: bool,
        mute_headphones: bool,
        buf_len: u8,
        real_haptics_signal: bool,
        hap_64: &[i8; 64],
        opus_200: Option<&[u8; 200]>,
    ) -> [u8; 398] {
        let full = patch_usb_output_0x02_ext(
            usb_0x02,
            opts,
            battery_percent,
            true,
            real_haptics_signal,
            force_mute_speaker,
            headphones,
            mic_muted_hw,
            mute_headphones,
        );
        let seq = self.next_seq();
        // Consistent pre-increment across ALL audio/haptics builders (0x32, 0x36, 0x39)
        // so transitions never jump +4 or repeat delta=0!
        self.pkt_counter = self.pkt_counter.wrapping_add(1);
        let ctr = self.pkt_counter;
        bt_build_audio_0x36_with_state(
            seq,
            ctr,
            buf_len,
            headphones,
            opts.mic_duplex_enabled,
            &full,
            hap_64,
            opus_200,
        )
    }

    pub fn build_bt_0x36(
        &mut self,
        buf_len: u8,
        headphones: bool,
        mic_enabled: bool,
        hap_64: &[i8; 64],
        opus_200: &[u8; 200],
    ) -> [u8; 398] {
        let seq = self.next_seq();
        self.pkt_counter = self.pkt_counter.wrapping_add(1);
        let ctr = self.pkt_counter;
        bt_build_audio_0x36(seq, ctr, buf_len, headphones, mic_enabled, hap_64, opus_200)
    }

    pub fn build_bt_0x39(
        &mut self,
        buf_len: u8,
        headphones: bool,
        mic_enabled: bool,
        hap_128: &[i8; 128],
        opus_400: &[u8; 400],
    ) -> [u8; 547] {
        let seq = self.next_seq();
        self.pkt_counter = self.pkt_counter.wrapping_add(2);
        let ctr = self.pkt_counter;
        bt_build_audio_0x39(seq, ctr, buf_len, headphones, mic_enabled, hap_128, opus_400)
    }

    pub fn build_bt_0x32_haptics(
        &mut self,
        buf_len: u8,
        mic_enabled: bool,
        frames: &[i8],
    ) -> [u8; 142] {
        let seq = self.next_seq();
        let step = if frames.len() > 64 { 2 } else { 1 };
        self.pkt_counter = self.pkt_counter.wrapping_add(step);
        let ctr = self.pkt_counter;
        bt_build_haptics_0x32(seq, ctr, buf_len, mic_enabled, frames)
    }

    /// Builds a `0x31` speaker/headphone volume + mute packet synced from Windows UAC Feature Unit 2.
    pub fn build_bt_volume_0x31(&mut self, spk_vol_0_100: u8, muted: bool) -> [u8; 78] {
        self.build_bt_volume_0x31_full(spk_vol_0_100, muted, false, muted, true)
    }

    /// Extended volume/mute `0x31` builder that preserves hardware `MicMute` (bit 4 of `c[9]`) so
    /// silent-amp toggling NEVER unmutes the controller mic or overwrites game-set speaker volume!
    pub fn build_bt_volume_0x31_ex(
        &mut self,
        spk_vol_0_100: u8,
        muted: bool,
        mic_muted: bool,
        include_volume: bool,
    ) -> [u8; 78] {
        self.build_bt_volume_0x31_full(spk_vol_0_100, muted, mic_muted, muted, include_volume)
    }

    /// Full volume/mute `0x31` builder with explicit headphone mute control:
    /// - Scales 3.5 mm headphone gain to full DualSense range (`0..=127`)
    /// - Maps speaker volume above DualSense's audible floor (`0` or `0x3D..=0x64`)
    /// - Never clicks or mutes 3.5 mm headphones unless `mute_headphones` is explicitly true!
    pub fn build_bt_volume_0x31_full(
        &mut self,
        spk_vol_0_100: u8,
        mute_speaker: bool,
        mic_muted: bool,
        mute_headphones: bool,
        include_volume: bool,
    ) -> [u8; 78] {
        let v = spk_vol_0_100.min(100) as u16;
        let hp_reg = ((v * 127) / 100) as u8;
        let spk_reg = if v == 0 {
            0
        } else {
            (61 + ((v * 39) / 100)) as u8
        };
        self.build_bt_volume_regs_0x31(
            spk_reg,
            hp_reg,
            mute_speaker,
            mic_muted,
            mute_headphones,
            false,
            include_volume,
        )
    }

    /// Builds a `0x31` audio volume + mute packet using exact DualSense hardware register values:
    /// `spk_reg` (`0..=0x64`), `hp_reg` (`0..=0x7F`), plus `SpeakerMute`/`HeadphoneMute`/`MicMute`/`AudioOff`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_bt_volume_regs_0x31(
        &mut self,
        spk_reg: u8,
        hp_reg: u8,
        mute_speaker: bool,
        mic_muted: bool,
        mute_headphones: bool,
        audio_off: bool,
        include_volume: bool,
    ) -> [u8; 78] {
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[1] = self.next_seq() << 4;
        pkt[2] = 0x10;
        let c = &mut pkt[3..50];
        if include_volume {
            c[0] = 0x10 | 0x20; // AllowHeadphoneVolume | AllowSpeakerVolume
            c[4] = hp_reg.min(0x7F);
            c[5] = spk_reg.min(0x64);
        }
        c[1] = 0x02; // AllowAudioMute
        c[9] = (if audio_off { 0x08 } else { 0x00 })
            | (if mic_muted { 0x10 } else { 0x00 })
            | (if mute_speaker { 0x20 } else { 0x00 })
            | (if mute_headphones { 0x40 } else { 0x00 });
        fill_crc(SEED_BT_OUTPUT, &mut pkt);
        pkt
    }

    /// Unlocks Bluetooth lightbar control (`lightbar_setup = 0x02` LightOut) so USB-targeted
    /// games can immediately set custom RGB without sending `valid_flag2 = 0x02`.
    pub fn build_bt_lightbar_unlock_0x31(&mut self) -> [u8; 78] {
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[1] = self.next_seq() << 4;
        pkt[2] = 0x10;
        let c = &mut pkt[3..50];
        c[38] = 0x02; // valid_flag2: AllowLightbarSetup
        c[41] = 0x02; // lightbar_setup: LightOut (unlocks RGB control)
        fill_crc(SEED_BT_OUTPUT, &mut pkt);
        pkt
    }

    /// Builds a `0x31` AudioControl packet enabling NoiseCancelEnable (`0x08`) so the speaker is never attenuated.
    pub fn build_bt_speaker_init_0x31(&mut self) -> [u8; 78] {
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[1] = self.next_seq() << 4;
        pkt[2] = 0x10;
        let c = &mut pkt[3..50];
        c[0] = 0x80; // AllowAudioControl
        c[7] = 0x08; // NoiseCancelEnable (keeps BT speaker full-level; DS5Dongle #263/#281)
        fill_crc(SEED_BT_OUTPUT, &mut pkt);
        pkt
    }

    /// Builds an initial `0x31` packet resetting Trigger & Haptic motor power to 100% (0 reduction)
    /// and disabling `HapticLowPassFilter` so every BT session starts with full crisp tactile force!
    pub fn build_bt_init_motor_power_0x31(&mut self) -> [u8; 78] {
        let mut pkt = [0u8; 78];
        pkt[0] = 0x31;
        pkt[1] = self.next_seq() << 4;
        pkt[2] = 0x10;
        let c = &mut pkt[3..50];
        c[1] = 0x40 | 0x20; // AllowMotorPowerLevel | AllowHapticLowPassFilter
        c[36] = 0x00;       // 0% haptic reduction (low nibble) | 0% trigger reduction (high nibble)
        c[39] = 0x00;       // HapticLowPassFilter = OFF
        fill_crc(SEED_BT_OUTPUT, &mut pkt);
        pkt
    }
}

/// Applies non-destructive user preferences onto a 63-byte USB Output Report `0x02`
/// without breaking Death Stranding 2 adaptive triggers or audio routing.
pub fn patch_usb_output_0x02(
    usb_0x02: &[u8],
    opts: &BridgeAudioOptions,
    battery_percent: u8,
) -> [u8; 63] {
    let full = patch_usb_output_0x02_ext(
        usb_0x02,
        opts,
        battery_percent,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    let mut out = [0u8; 63];
    out.copy_from_slice(&full[..63]);
    out
}

/// Full 64-byte USB Output Report `0x02` patcher (1B report ID + 63B `SetStateData` for DS5 & Edge),
/// with active-HD-haptics guard, PS5 speaker overdrive clamping (`<= 0x64`), and safe Mic/HP mute preservation.
#[allow(clippy::too_many_arguments)]
pub fn patch_usb_output_0x02_ext(
    usb_0x02: &[u8],
    opts: &BridgeAudioOptions,
    battery_percent: u8,
    haptics_active: bool,
    real_haptics_signal: bool,
    force_mute_speaker: bool,
    headphones_plugged: bool,
    mic_muted_hw: bool,
    mute_headphones: bool,
) -> [u8; 64] {
    let mut out = [0u8; 64];
    out[0] = 0x02;
    let copy_len = usb_0x02.len().min(64);
    out[..copy_len].copy_from_slice(&usb_0x02[..copy_len]);
    let c = &mut out[1..48];
    let orig_touched_audio = (c[1] & 0x02) != 0 || (c[0] & 0x20) != 0 || (c[0] & 0x80) != 0;

    // Protect live 3 kHz VCM HD haptics from classic-rumble takeover (`UseRumbleNotHaptics`):
    // - While real Ch 3/4 haptics energy is flowing, NEVER let a classic rumble poll mute VCM audio!
    // - While only audio stream is open (Ch 3/4 silent), keep guarding against zero-motor idle polls.
    if real_haptics_signal || (haptics_active && c[2] == 0 && c[3] == 0) {
        c[0] &= !0x03;  // Clear EnableRumbleEmulation | UseRumbleNotHaptics
        c[38] &= !0x0C; // Clear UseRumbleNotHaptics2 | EnableImprovedRumbleEmulation
        if (c[1] & 0x02) != 0 {
            c[9] &= !0x84; // Clear HapticPowerSave | HapticMute
        }
    }

    // Clamp speaker gain to PS5 safe ceiling (`<= 0x64` = 100; values >0x64 overdrive/crackle speaker amp!)
    if (c[0] & 0x20) != 0 {
        c[5] = c[5].min(0x64);
    }

    // Enforce SpeakerMute only when speaker is disabled or the incoming packet touched audio flags
    // (avoids overwriting PowerSaveControl on every trigger/LED poll and preserves MicMute + HeadphoneMute!).
    if !opts.speaker_enabled || (force_mute_speaker && orig_touched_audio) {
        c[1] |= 0x02; // AllowAudioMute
        c[9] |= 0x20; // SpeakerMute
        if !opts.speaker_enabled && !headphones_plugged {
            c[0] |= 0x20; // AllowSpeakerVolume
            c[5] = 0;     // Zero speaker hardware gain so games can never unmute/crackle it!
        }
    }
    if (c[1] & 0x02) != 0 {
        if mic_muted_hw {
            c[9] |= 0x10; // Preserve hardware MicMute
        }
        if mute_headphones {
            c[9] |= 0x40; // Preserve HeadphoneMute
        }
    }

    // Keep NoiseCancelEnable set whenever host updates AudioControl so speaker is never attenuated
    if (c[0] & 0x80) != 0 {
        c[7] |= 0x08;
    }

    // Optional trigger power reduction cap (0 = full native Death Stranding 2 trigger strength!)
    // c[36] low nibble (bits 0..3) = haptic/rumble power reduction, high nibble (bits 4..7) = trigger power reduction!
    if opts.trigger_power_cap > 0 {
        c[1] |= 0x40; // valid_flag1: MotorPowerReduction
        let existing_hap = c[36] & 0x0F;
        let existing_trig = (c[36] >> 4) & 0x0F;
        let capped_trig = existing_trig.max(opts.trigger_power_cap.min(7));
        c[36] = existing_hap | (capped_trig << 4);
    }

    // Optional Lightbar override (default is GameNative so Death Stranding 2 / TLOU2 control LEDs)
    let sets_rgb = (c[1] & 0x04) != 0;
    let has_nonzero_rgb = sets_rgb && (c[44] | c[45] | c[46]) != 0;
    let releases = (c[1] & 0x08) != 0;
    let lightbar_setup_en = (c[38] & 0x02) != 0;
    let light_on = lightbar_setup_en && c[41] == 0x01;
    let light_out = lightbar_setup_en && c[41] == 0x02;
    let sets_black = sets_rgb && !has_nonzero_rgb;

    match opts.lightbar_mode {
        LightbarMode::GameNative => {
            if has_nonzero_rgb {
                // Keep real game RGB untouched and strip co-set ResetLights / LightOut / LightOn
                // so libScePad setup flags never trigger BT fade-out or boot pulse over game color.
                c[1] &= !0x08;
                if lightbar_setup_en {
                    c[38] &= !0x02;
                    c[41] = 0;
                }
            } else if releases || light_out || (sets_black && !haptics_active) {
                // When a game releases LEDs, sends LightOut, or Steam/desktop zeroes RGB while no 4-ch
                // game audio stream is active, keep the controller visibly lit with `idle_lightbar_mode`!
                let (r, g, b) = opts.idle_lightbar_mode.resolve_rgb(battery_percent);
                c[1] |= 0x04;
                c[1] &= !0x08;
                if lightbar_setup_en {
                    c[38] &= !0x02;
                    c[41] = 0;
                }
                c[44] = r;
                c[45] = g;
                c[46] = b;
                if (c[1] & 0x10) != 0 && c[43] == 0 {
                    c[43] = 0x04;
                }
            } else if light_on {
                // Prevent LIGHT_ON (0x01) from re-engaging DualSense BT's firmware blue pulse animation.
                c[38] &= !0x02;
                c[41] = 0;
            }
        }
        LightbarMode::StaticRgb(r, g, b) => {
            c[1] |= 0x04;
            c[1] &= !0x08; // Clear ResetLights so override never gets wiped
            if lightbar_setup_en {
                c[38] &= !0x02;
                c[41] = 0;
            }
            c[44] = r;
            c[45] = g;
            c[46] = b;
        }
        LightbarMode::BatteryGradient => {
            let (r, g, b) = battery_gradient_rgb(battery_percent);
            c[1] |= 0x04;
            c[1] &= !0x08;
            if lightbar_setup_en {
                c[38] &= !0x02;
                c[41] = 0;
            }
            c[44] = r;
            c[45] = g;
            c[46] = b;
        }
    }

    // Optional Player LED brightness override when player LEDs are touched
    if (c[1] & 0x10) != 0 && opts.led_brightness <= 2 {
        c[38] |= 0x01; // AllowLightBrightnessChange
        c[42] = opts.led_brightness;
    }

    out
}

/// Converts a 78-byte Bluetooth Enhanced Input Report `0x31` into a 64-byte USB Input Report `0x01`.
/// Returns `None` if the packet is a Bluetooth microphone Opus frame (`(buf[1] >> 1) & 1 != 0`).
pub fn bt_input_0x31_to_usb_0x01(bt_report: &[u8]) -> Option<[u8; 64]> {
    if bt_report.len() < 65 || bt_report[0] != 0x31 {
        return None;
    }
    if ((bt_report[1] >> 1) & 1) != 0 {
        return None;
    }
    let mut usb = [0u8; 64];
    usb[0] = 0x01;
    usb[1..64].copy_from_slice(&bt_report[2..65]);
    Some(usb)
}

/// Strips the 4-byte BT CRC from a Bluetooth Feature Report and optionally synthesizes a
/// locally-administered MAC in Feature Report `0x09` so Windows / Steam / GameInput treat the
/// virtual USB DualSense as an independent wired pad without disconnecting the Bluetooth link!
pub fn bt_feature_to_usb_feature(report_id: u8, bt_feature: &[u8], synthetic_mac: bool) -> Vec<u8> {
    let expected_usb_len = match report_id {
        0x05 => 41,
        0x09 => 20,
        0x0B => 42,
        0x20 => 64,
        0x22 => 64,
        _ => bt_feature.len(),
    };
    let mut out = vec![0u8; expected_usb_len];
    let copy_len = bt_feature.len().min(expected_usb_len);
    out[..copy_len].copy_from_slice(&bt_feature[..copy_len]);
    if !out.is_empty() {
        out[0] = report_id;
    }
    // Zero trailing 4-byte BT 0xA3 CRC on standard feature reports so USB matches wired DualSense
    if matches!(report_id, 0x05 | 0x09 | 0x0B | 0x20 | 0x22)
        && bt_feature.len() >= expected_usb_len
        && out.len() >= 5
    {
        let crc_start = out.len() - 4;
        out[crc_start..].fill(0);
    }
    if report_id == 0x09 && synthetic_mac && out.len() >= 7 {
        // Flip LSB and set IEEE locally-administered bit (MSB byte 6 in LE MAC)
        out[1] ^= 0x01;
        out[6] |= 0x02;
    }
    out
}
