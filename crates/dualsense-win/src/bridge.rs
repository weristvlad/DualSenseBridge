//! Windows DualSense Bluetooth <-> Virtual Composite USB DualSense Bridge Engine.
//! Makes Bluetooth DualSense & DualSense Edge controllers appear to Windows & native `libScePad` games
//! as a wired composite USB DualSense (HID + 4-ch 48 kHz UAC 1.0 Audio/Haptics) with minimal latency,
//! 1-slot flag-merging trigger coalescing, and live Bluetooth adapter & link health diagnostics.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dualsense_core::reports::{
    parse_input_report, DualSenseInput, LedBrightness, OutputReportCommand, Transport,
};
use dualsense_core::triggers::TriggerEffect;
use dualsense_usbip::{
    battery_gradient_rgb, bt_feature_to_usb_feature, bt_input_0x31_to_usb_0x01,
    BridgeAudioPipeline, BtProtocolState, IdleLightbarMode, LightbarMode, UsbIpServer,
    VirtualDualSense, VirtualDualSenseHooks, DUALSENSE_EDGE_PID, PLAYSTATION_BLUE_RGB,
};

use crate::config::BridgeSettings;
use crate::opus_dyn::DynOpusLib;
use crate::win_hid::{
    bt_address_from_pairing_0x09, format_mac_from_pairing, probe_bluetooth_radio,
    BluetoothRadioProfile, PhysicalDualSense, WinHidDevice,
};
use crate::win_system::{
    hidhide_cloak_bt_device, hidhide_cloak_bt_elevated, hidhide_uncloak_bt_device,
    hidhide_uncloak_bt_elevated, install_windows_drivers, set_current_thread_priority_highest,
    usbip_attach, DriverInstallOutcome, HighResWaitTimer, RealtimeAudioGuard,
    WindowsDependencyStatus,
};

/// Adaptive trigger test presets for the Windows Hardware Test tab.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerPreset {
    Off,
    SoftResistance,
    HardWall,
    WeaponBreak,
    BowSnap,
    MachineGun,
    SlopeRamp,
    Galloping,
}

#[allow(dead_code)]
impl TriggerPreset {
    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::SoftResistance,
            2 => Self::HardWall,
            3 => Self::WeaponBreak,
            4 => Self::BowSnap,
            5 => Self::MachineGun,
            6 => Self::SlopeRamp,
            7 => Self::Galloping,
            _ => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off (Release)",
            Self::SoftResistance => "Soft Resistance",
            Self::HardWall => "Hard Wall",
            Self::WeaponBreak => "Weapon Break",
            Self::BowSnap => "Bow Tension Snap",
            Self::MachineGun => "Machine Gun Vib",
            Self::SlopeRamp => "Progressive Slope",
            Self::Galloping => "Galloping Pulse",
        }
    }

    pub fn to_effect(self) -> TriggerEffect {
        match self {
            Self::Off => TriggerEffect::Off,
            Self::SoftResistance => TriggerEffect::Feedback {
                position: 2,
                strength: 4,
            },
            Self::HardWall => TriggerEffect::Feedback {
                position: 3,
                strength: 8,
            },
            Self::WeaponBreak => TriggerEffect::Weapon {
                start: 2,
                end: 5,
                strength: 8,
            },
            Self::BowSnap => TriggerEffect::Bow {
                start: 1,
                end: 6,
                strength: 7,
                snap_force: 8,
            },
            Self::MachineGun => TriggerEffect::Vibration {
                position: 2,
                amplitude: 8,
                frequency: 28,
            },
            Self::SlopeRamp => TriggerEffect::SlopeFeedback {
                start_pos: 1,
                end_pos: 8,
                start_strength: 2,
                end_strength: 8,
            },
            Self::Galloping => TriggerEffect::Galloping {
                start: 1,
                end: 8,
                first_foot: 5,
                second_foot: 7,
                frequency: 12,
            },
        }
    }
}

/// Sound & haptics test modes for the Windows Hardware Test tab.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestSoundKind {
    SpeakerChime,
    HapticsSweep,
    FootstepRain,
    ClassicRumble,
}

/// Graded Bluetooth hardware + live link quality assessment.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtHealthGrade {
    Unknown,
    Optimal,
    Good,
    Moderate,
    Weak,
}

/// Specific primary diagnosis code for localized advice on the Main tab.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtIssueCode {
    None,
    NoAdapterFound,
    CounterfeitCsr,
    LegacyBt4,
    MissingEdr,
    CoConnectedAudio,
    HighWriteLatency,
    LowPollRate,
    Usb3DongleNoise,
    BudgetNanoDongle,
    OptimizedActive,
}

/// Unified snapshot of PC Bluetooth hardware + live link quality telemetry.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct BtHealthSnapshot {
    pub radio: BluetoothRadioProfile,
    pub grade: BtHealthGrade,
    pub issue: BtIssueCode,
    pub input_hz: f32,
    pub input_jitter_ms: f32,
    pub avg_write_ms: f32,
    pub peak_write_ms: f32,
    pub write_spikes_10s: u32,
    pub audio_stalls_30s: u32,
    pub audio_drops: u64,
    pub recommend_optimize: bool,
}

impl Default for BtHealthSnapshot {
    fn default() -> Self {
        Self {
            radio: BluetoothRadioProfile::default(),
            grade: BtHealthGrade::Unknown,
            issue: BtIssueCode::None,
            input_hz: 0.0,
            input_jitter_ms: 0.0,
            avg_write_ms: 0.0,
            peak_write_ms: 0.0,
            write_spikes_10s: 0,
            audio_stalls_30s: 0,
            audio_drops: 0,
            recommend_optimize: false,
        }
    }
}

/// Formats currently pressed buttons / dpad / analog triggers for the live readout bar.
#[allow(dead_code)]
pub fn format_pressed_buttons(inp: &DualSenseInput) -> String {
    let mut names: Vec<String> = Vec::new();
    match inp.dpad {
        0 => names.push("D-Up".into()),
        1 => names.push("D-UpRight".into()),
        2 => names.push("D-Right".into()),
        3 => names.push("D-DownRight".into()),
        4 => names.push("D-Down".into()),
        5 => names.push("D-DownLeft".into()),
        6 => names.push("D-Left".into()),
        7 => names.push("D-UpLeft".into()),
        _ => {}
    }
    const BIT_NAMES: [(u32, &str); 19] = [
        (0, "Square"),
        (1, "Cross"),
        (2, "Circle"),
        (3, "Triangle"),
        (4, "L1"),
        (5, "R1"),
        (6, "L2"),
        (7, "R2"),
        (8, "Create"),
        (9, "Options"),
        (10, "L3"),
        (11, "R3"),
        (12, "PS"),
        (13, "TouchClick"),
        (14, "MicMute"),
        (15, "FnL"),
        (16, "FnR"),
        (17, "PaddleL"),
        (18, "PaddleR"),
    ];
    for (bit, label) in BIT_NAMES {
        if (inp.buttons & (1u32 << bit)) != 0 {
            names.push(label.to_string());
        }
    }
    if inp.touch[0].active {
        names.push(format!("Touch1({},{})", inp.touch[0].x, inp.touch[0].y));
    }
    if inp.touch[1].active {
        names.push(format!("Touch2({},{})", inp.touch[1].x, inp.touch[1].y));
    }
    if names.is_empty() {
        "None".to_string()
    } else {
        names.join(", ")
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct BridgeSnapshot {
    pub bt_connected: bool,
    pub wired_usb_detected: bool,
    pub virtual_usb_attached: bool,
    pub audio_streaming: bool,
    pub haptics_active: bool,
    pub haptics_peak_pct: u8,
    pub speaker_active: bool,
    pub headphones_plugged: bool,
    pub hidhide_cloaked: bool,
    pub hidhide_error: Option<String>,
    pub last_game_r2_mode: u8,
    pub last_game_l2_mode: u8,
    pub last_game_trig_cap: u8,
    pub last_game_lightbar: Option<(u8, u8, u8)>,
    pub product_name: String,
    pub bt_mac: String,
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub input_reports: u64,
    pub output_reports: u64,
    pub bt_audio_packets: u64,
    pub max_write_ms: f64,
    pub weak_bt_mode: bool,
    pub last_status_message: String,
    pub deps: WindowsDependencyStatus,
    pub bt_health: BtHealthSnapshot,
}

impl Default for BridgeSnapshot {
    fn default() -> Self {
        Self {
            bt_connected: false,
            wired_usb_detected: false,
            virtual_usb_attached: false,
            audio_streaming: false,
            haptics_active: false,
            haptics_peak_pct: 0,
            speaker_active: false,
            headphones_plugged: false,
            hidhide_cloaked: false,
            hidhide_error: None,
            last_game_r2_mode: 0,
            last_game_l2_mode: 0,
            last_game_trig_cap: 0,
            last_game_lightbar: None,
            product_name: "Waiting for Bluetooth DualSense...".into(),
            bt_mac: "—".into(),
            battery_percent: None,
            charging: false,
            input_reports: 0,
            output_reports: 0,
            bt_audio_packets: 0,
            max_write_ms: 0.0,
            weak_bt_mode: false,
            last_status_message: "Idle — turn on your DualSense over Bluetooth".into(),
            deps: WindowsDependencyStatus::probe_with_opus(None),
            bt_health: BtHealthSnapshot::default(),
        }
    }
}

/// Rolling sliding-window Bluetooth link telemetry (resets cleanly on reconnect, decays peaks).
struct BtLinkTelemetry {
    connected_at: Option<Instant>,
    last_input_ts: Option<Instant>,
    input_window_start: Instant,
    input_window_count: u32,
    input_hz: f32,
    input_jitter_ms: f32,
    avg_write_ms: f32,
    recent_writes: VecDeque<(Instant, f32)>,
    spike_times: VecDeque<Instant>,
    stall_times: VecDeque<Instant>,
}

impl BtLinkTelemetry {
    fn new() -> Self {
        Self {
            connected_at: None,
            last_input_ts: None,
            input_window_start: Instant::now(),
            input_window_count: 0,
            input_hz: 0.0,
            input_jitter_ms: 0.0,
            avg_write_ms: 0.0,
            recent_writes: VecDeque::with_capacity(64),
            spike_times: VecDeque::with_capacity(32),
            stall_times: VecDeque::with_capacity(16),
        }
    }

    fn reset(&mut self, connected: bool) {
        let now = Instant::now();
        self.connected_at = if connected { Some(now) } else { None };
        self.last_input_ts = None;
        self.input_window_start = now;
        self.input_window_count = 0;
        self.input_hz = 0.0;
        self.input_jitter_ms = 0.0;
        self.avg_write_ms = 0.0;
        self.recent_writes.clear();
        self.spike_times.clear();
        self.stall_times.clear();
    }

    fn record_input(&mut self, now: Instant) {
        if let Some(prev) = self.last_input_ts {
            let dt_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
            if dt_ms < 200.0 {
                let jitter = (dt_ms - 4.0).abs();
                self.input_jitter_ms = if self.input_jitter_ms == 0.0 {
                    jitter
                } else {
                    self.input_jitter_ms * 0.94 + jitter * 0.06
                };
            }
        }
        self.last_input_ts = Some(now);
        self.input_window_count += 1;
        let elapsed = now.duration_since(self.input_window_start).as_secs_f32();
        if elapsed >= 1.5 {
            let hz = (self.input_window_count as f32) / elapsed;
            self.input_hz = if self.input_hz == 0.0 {
                hz
            } else {
                self.input_hz * 0.4 + hz * 0.6
            };
            self.input_window_start = now;
            self.input_window_count = 0;
        }
    }

    fn record_write(&mut self, write_ms: f32, failed: bool) {
        let now = Instant::now();
        let val = if failed { write_ms.max(45.0) } else { write_ms };
        self.avg_write_ms = if self.avg_write_ms == 0.0 {
            val
        } else {
            self.avg_write_ms * 0.88 + val * 0.12
        };
        self.recent_writes.push_back((now, val));
        while let Some(&(t, _)) = self.recent_writes.front() {
            if now.duration_since(t) > Duration::from_secs(5) {
                self.recent_writes.pop_front();
            } else {
                break;
            }
        }
        if failed || val >= 14.0 {
            self.spike_times.push_back(now);
        }
        while let Some(&t) = self.spike_times.front() {
            if now.duration_since(t) > Duration::from_secs(10) {
                self.spike_times.pop_front();
            } else {
                break;
            }
        }
    }

    fn record_audio_stall(&mut self) {
        let now = Instant::now();
        self.stall_times.push_back(now);
        while let Some(&t) = self.stall_times.front() {
            if now.duration_since(t) > Duration::from_secs(30) {
                self.stall_times.pop_front();
            } else {
                break;
            }
        }
    }

    fn evaluate(
        &mut self,
        radio: &BluetoothRadioProfile,
        bt_connected: bool,
        weak_bt_mode: bool,
        audio_drops: u64,
    ) -> BtHealthSnapshot {
        let now = Instant::now();
        while let Some(&(t, _)) = self.recent_writes.front() {
            if now.duration_since(t) > Duration::from_secs(5) {
                self.recent_writes.pop_front();
            } else {
                break;
            }
        }
        while let Some(&t) = self.spike_times.front() {
            if now.duration_since(t) > Duration::from_secs(10) {
                self.spike_times.pop_front();
            } else {
                break;
            }
        }
        while let Some(&t) = self.stall_times.front() {
            if now.duration_since(t) > Duration::from_secs(30) {
                self.stall_times.pop_front();
            } else {
                break;
            }
        }

        let peak_write_ms = self
            .recent_writes
            .iter()
            .map(|&(_, v)| v)
            .fold(0.0f32, f32::max);
        let spikes = self.spike_times.len() as u32;
        let stalls = self.stall_times.len() as u32;
        let warmed = bt_connected
            && self
                .connected_at
                .map(|t| t.elapsed() >= Duration::from_secs(4))
                .unwrap_or(false);

        let low_poll_severe = warmed && self.input_hz > 10.0 && self.input_hz < 175.0;
        let low_poll_warn = warmed && self.input_hz > 10.0 && self.input_hz < 220.0;
        let high_tx_severe =
            bt_connected && (self.avg_write_ms >= 9.0 || spikes >= 4 || stalls >= 3);
        let high_tx_warn = bt_connected
            && (self.avg_write_ms >= 4.5
                || peak_write_ms >= 14.0
                || spikes >= 1
                || self.input_jitter_ms >= 3.5);

        let (grade, issue) = if !radio.found && !bt_connected {
            (BtHealthGrade::Unknown, BtIssueCode::NoAdapterFound)
        } else if radio.is_fake_csr {
            (BtHealthGrade::Weak, BtIssueCode::CounterfeitCsr)
        } else if radio.missing_edr_5slot {
            (BtHealthGrade::Weak, BtIssueCode::MissingEdr)
        } else if matches!(radio.lmp_version, Some(v) if v <= 7) {
            (BtHealthGrade::Weak, BtIssueCode::LegacyBt4)
        } else if high_tx_severe {
            (BtHealthGrade::Weak, BtIssueCode::HighWriteLatency)
        } else if low_poll_severe {
            (BtHealthGrade::Weak, BtIssueCode::LowPollRate)
        } else if radio.co_connected_audio > 0 {
            (BtHealthGrade::Moderate, BtIssueCode::CoConnectedAudio)
        } else if radio.lmp_version == Some(8) {
            (BtHealthGrade::Moderate, BtIssueCode::LegacyBt4)
        } else if high_tx_warn {
            (BtHealthGrade::Moderate, BtIssueCode::HighWriteLatency)
        } else if low_poll_warn {
            (BtHealthGrade::Moderate, BtIssueCode::LowPollRate)
        } else if radio.is_budget_usb_dongle && radio.is_usb3_hub {
            (BtHealthGrade::Moderate, BtIssueCode::Usb3DongleNoise)
        } else if radio.is_budget_usb_dongle {
            (BtHealthGrade::Moderate, BtIssueCode::BudgetNanoDongle)
        } else if weak_bt_mode {
            (BtHealthGrade::Good, BtIssueCode::OptimizedActive)
        } else if radio.is_modern_spec() && (!warmed || self.avg_write_ms < 3.5) {
            (BtHealthGrade::Optimal, BtIssueCode::None)
        } else {
            (BtHealthGrade::Good, BtIssueCode::None)
        };

        let recommend_optimize =
            !weak_bt_mode && matches!(grade, BtHealthGrade::Weak | BtHealthGrade::Moderate);

        BtHealthSnapshot {
            radio: radio.clone(),
            grade,
            issue,
            input_hz: if bt_connected { self.input_hz } else { 0.0 },
            input_jitter_ms: if bt_connected { self.input_jitter_ms } else { 0.0 },
            avg_write_ms: if bt_connected { self.avg_write_ms } else { 0.0 },
            peak_write_ms: if bt_connected { peak_write_ms } else { 0.0 },
            write_spikes_10s: spikes,
            audio_stalls_30s: stalls,
            audio_drops,
            recommend_optimize,
        }
    }
}

/// 1-slot flag-merging state coalescer for `ds-win-bt-state` worker.
/// Replaces the old 16-deep FIFO so rapid 60-120 Hz trigger ramps & LED updates never queue up
/// behind stale packets (caps queue latency to <=1 packet while preserving every untouched flag!).
struct PendingStateTx {
    usb_0x02: Option<[u8; 64]>,
    usb_0x02_len: usize,
    usb_0x02_touches_triggers: bool,
    vol_sync: Option<(u8, bool)>,
    audio_ctrl: Option<bool>,
    speaker_init: bool,
    rearm_lightbar_unlock: bool,
    keepalive: bool,
    test_lightbar: Option<(u8, u8, u8, u8)>,
    set_features: VecDeque<(u8, Vec<u8>)>,
}

impl PendingStateTx {
    fn new() -> Self {
        Self {
            usb_0x02: None,
            usb_0x02_len: 0,
            usb_0x02_touches_triggers: false,
            vol_sync: None,
            audio_ctrl: None,
            speaker_init: false,
            rearm_lightbar_unlock: false,
            keepalive: false,
            test_lightbar: None,
            set_features: VecDeque::new(),
        }
    }

    fn clear(&mut self) {
        self.usb_0x02 = None;
        self.usb_0x02_len = 0;
        self.usb_0x02_touches_triggers = false;
        self.vol_sync = None;
        self.audio_ctrl = None;
        self.speaker_init = false;
        self.rearm_lightbar_unlock = false;
        self.keepalive = false;
        self.test_lightbar = None;
        self.set_features.clear();
    }

    /// Coalesces an incoming USB `0x02` report into the single pending slot without losing
    /// distinct feature flags (e.g. a subsequent LED-only packet preserves a pending trigger change!).
    fn push_usb_0x02(&mut self, incoming: &[u8]) {
        let len = incoming.len().min(64);
        if len < 3 {
            return;
        }
        let inc_trig = (incoming[1] & 0x0C) != 0;
        match &mut self.usb_0x02 {
            None => {
                let mut buf = [0u8; 64];
                buf[..len].copy_from_slice(&incoming[..len]);
                self.usb_0x02 = Some(buf);
                self.usb_0x02_len = len;
                self.usb_0x02_touches_triggers = inc_trig;
            }
            Some(dst) => {
                let f0 = incoming[1];
                let f1 = incoming[2];
                let f2 = if len > 39 { incoming[39] } else { 0 };
                dst[0] = 0x02;
                // Copy each flagged field slice ONLY if `incoming` spans those bytes, and only merge
                // the corresponding flag bits once the payload slice has been copied!
                let rumble_update =
                    ((f0 & 0x03) != 0 || (len > 39 && (f2 & 0x0C) != 0)) && len > 4;
                if rumble_update {
                    dst[1] = (dst[1] & !0x03) | (f0 & 0x03);
                    if len > 39 {
                        dst[39] = (dst[39] & !0x0C) | (f2 & 0x0C);
                    }
                    dst[3] = incoming[3];
                    dst[4] = incoming[4];
                }
                if (f0 & 0x10) != 0 && len > 5 {
                    dst[1] |= 0x10;
                    dst[5] = incoming[5];
                }
                if (f0 & 0x20) != 0 && len > 6 {
                    dst[1] |= 0x20;
                    dst[6] = incoming[6];
                }
                if (f0 & 0x40) != 0 && len > 7 {
                    dst[1] |= 0x40;
                    dst[7] = incoming[7];
                }
                if (f0 & 0x80) != 0 && len > 8 {
                    dst[1] |= 0x80;
                    dst[8] = incoming[8];
                }
                if (f1 & 0x01) != 0 && len > 9 {
                    dst[2] |= 0x01;
                    dst[9] = incoming[9];
                }
                if (f1 & 0x02) != 0 && len > 10 {
                    dst[2] |= 0x02;
                    dst[10] = incoming[10];
                }
                if (f0 & 0x04) != 0 && len >= 22 {
                    dst[1] |= 0x04;
                    dst[11..22].copy_from_slice(&incoming[11..22]);
                }
                if (f0 & 0x08) != 0 && len >= 33 {
                    dst[1] |= 0x08;
                    dst[22..33].copy_from_slice(&incoming[22..33]);
                }
                if len >= 37 && incoming[33..37].iter().any(|&b| b != 0) {
                    dst[33..37].copy_from_slice(&incoming[33..37]);
                }
                if (f1 & 0x40) != 0 && len > 37 {
                    dst[2] |= 0x40;
                    dst[37] = incoming[37];
                }
                if (f1 & 0x80) != 0 && len > 38 {
                    dst[2] |= 0x80;
                    dst[38] = incoming[38];
                }
                if (f1 & 0x20) != 0 && len > 40 {
                    dst[2] |= 0x20;
                    dst[40] = incoming[40];
                }
                if len > 39 && (f2 & 0x02) != 0 && len > 42 {
                    dst[39] |= 0x02;
                    dst[42] = incoming[42];
                }
                if len > 39 && (f2 & 0x01) != 0 && len > 43 {
                    dst[39] |= 0x01;
                    dst[43] = incoming[43];
                }
                if (f1 & 0x10) != 0 && len > 44 {
                    dst[2] |= 0x10;
                    dst[44] = incoming[44];
                }
                if (f1 & 0x04) != 0 && len >= 48 {
                    dst[2] |= 0x04;
                    dst[2] &= !0x08; // Fresh Lightbar RGB supersedes prior release_leds
                    dst[45..48].copy_from_slice(&incoming[45..48]);
                    // Clear stale LightOut/LightOn setup so it never poisons a fresh RGB update
                    dst[39] &= !0x02;
                    dst[42] = 0;
                } else {
                    if len > 42 && (f2 & 0x02) != 0 && incoming[42] == 0x02 {
                        // Pure LightOut without RGB supersedes an earlier queued RGB
                        dst[2] &= !0x04;
                    }
                    if (f1 & 0x08) != 0 {
                        dst[2] |= 0x08;
                        dst[2] &= !0x04;
                    }
                }
                // Preserve DualSense Edge tail bytes unless a full 64B Edge report explicitly clears them
                if len == 64 {
                    dst[48..64].copy_from_slice(&incoming[48..64]);
                } else if len > 48 && incoming[48..len].iter().any(|&b| b != 0) {
                    dst[48..len].copy_from_slice(&incoming[48..len]);
                }
                self.usb_0x02_len = self.usb_0x02_len.max(len);
                self.usb_0x02_touches_triggers |= inc_trig;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct GameAudioState {
    speaker_volume: Option<u8>,   // c[5] clamped 0..=0x64
    headphone_volume: Option<u8>, // c[4] clamped 0..=0x7F
    output_path: Option<u8>,      // (c[7] >> 4) & 0x03 (0=HP stereo, 1=HP mono, 2=HP+Spk, 3=Spk only)
    speaker_muted: bool,          // c[9] & 0x20
    headphone_muted: bool,        // c[9] & 0x40
    audio_off: bool,              // c[9] & 0x08
}

impl GameAudioState {
    fn apply_usb_0x02(&mut self, usb_0x02: &[u8]) -> bool {
        if usb_0x02.len() < 3 {
            return false;
        }
        let f0 = usb_0x02[1];
        let f1 = usb_0x02[2];
        let mut touched = false;
        if (f0 & 0x10) != 0 && usb_0x02.len() > 5 {
            self.headphone_volume = Some(usb_0x02[5].min(0x7F));
            touched = true;
        }
        if (f0 & 0x20) != 0 && usb_0x02.len() > 6 {
            self.speaker_volume = Some(usb_0x02[6].min(0x64));
            touched = true;
        }
        if (f0 & 0x80) != 0 && usb_0x02.len() > 8 {
            self.output_path = Some((usb_0x02[8] >> 4) & 0x03);
            touched = true;
        }
        if (f1 & 0x02) != 0 && usb_0x02.len() > 10 {
            let ps = usb_0x02[10];
            self.audio_off = (ps & 0x08) != 0;
            self.speaker_muted = (ps & 0x20) != 0;
            self.headphone_muted = (ps & 0x40) != 0;
            touched = true;
        }
        touched
    }

    #[inline]
    fn mutes_internal_speaker(&self) -> bool {
        self.audio_off
            || self.speaker_muted
            || self.speaker_volume == Some(0)
            || matches!(self.output_path, Some(0 | 1))
    }

    #[inline]
    fn mutes_headphones(&self) -> bool {
        self.audio_off
            || self.headphone_muted
            || self.headphone_volume == Some(0)
            || self.output_path == Some(3)
    }

    #[inline]
    fn effective_speaker_reg(&self, host_vol_0_100: u8) -> u8 {
        let hv = host_vol_0_100.min(100) as u16;
        if hv == 0 || self.mutes_internal_speaker() {
            return 0;
        }
        if let Some(gv) = self.speaker_volume {
            ((gv.min(0x64) as u16 * hv) / 100) as u8
        } else {
            (61 + ((hv * 39) / 100)) as u8
        }
    }

    #[inline]
    fn effective_headphone_reg(&self, host_vol_0_100: u8) -> u8 {
        let hv = host_vol_0_100.min(100) as u16;
        if hv == 0 || self.mutes_headphones() {
            return 0;
        }
        if let Some(gv) = self.headphone_volume {
            ((gv.min(0x7F) as u16 * hv) / 100) as u8
        } else {
            ((hv * 127) / 100) as u8
        }
    }
}

struct ActiveLink {
    dev: Arc<WinHidDevice>,
    bt_mac_u64: u64,
    last_activity: Instant,
    last_controls: Option<[u8; 10]>,
}

struct SharedState {
    settings: BridgeSettings,
    active: Option<ActiveLink>,
    feature_cache: HashMap<u8, Vec<u8>>,
    raw_f09: Option<Vec<u8>>,
    last_usb_output: Option<([u8; 64], usize, Instant)>,
    trigger_state_dirty: bool,
    bt_audio_tx_active: bool,
    game_audio: GameAudioState,
    sent_audio_vol_mute: Option<(u8, u8, bool, bool, bool, bool, bool)>,
    battery_percent: u8,
    last_battery_lightbar_tier: Option<u8>,
    charging: bool,
    headphones_plugged: bool,
    hidhide_cloaked: bool,
    hidhide_error: Option<String>,
    last_game_r2_mode: u8,
    last_game_l2_mode: u8,
    last_game_trig_cap: u8,
    last_game_lightbar: Option<(u8, u8, u8)>,
    game_lightbar_active: bool,
    connect_lightbar_rearm_at: Option<Instant>,
    wired_usb_detected: bool,
    virtual_attached: bool,
    product_name: String,
    bt_mac: String,
    bt_instance_id: String,
    last_status: String,
    log_ring: VecDeque<(u64, String)>,
    next_log_seq: u64,
    keepalive_ts: u32,
    last_keepalive: Instant,
    last_input: DualSenseInput,
    cached_deps: WindowsDependencyStatus,
    radio_profile: BluetoothRadioProfile,
    telemetry: BtLinkTelemetry,
}

pub struct BridgeManager {
    stop: Arc<AtomicBool>,
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    bt_connected_flag: Arc<AtomicBool>,
    bridge_enabled_flag: Arc<AtomicBool>,
    speaker_enabled_flag: Arc<AtomicBool>,
    bt_opus_allowed_flag: Arc<AtomicBool>,
    host_vol_pct: Arc<AtomicU8>,
    host_muted_flag: Arc<AtomicBool>,
    mute_silent_flag: Arc<AtomicBool>,
    audio_stream_live_flag: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedState>>,
    /// Unified Bluetooth TX serializer: holds `(BtProtocolState, last_write_end)`
    /// and the `dev.write_output` call so BT packets arrive on the wire strictly in `seq` order
    /// with global Weak-BT pacing!
    /// Lock ordering rule: ALWAYS `bt_tx` -> `shared` (never `shared` -> `bt_tx`).
    bt_tx: Mutex<(BtProtocolState, Instant)>,
    /// 1-slot flag-merging state coalescer + async control queue for `ds-win-bt-state`.
    out_tx_queue: Arc<(Mutex<PendingStateTx>, Condvar)>,
    audio_pipe: Arc<BridgeAudioPipeline>,
    opus_lib: Option<Arc<DynOpusLib>>,
    virtual_pad: Mutex<Option<VirtualPadHolder>>,
    input_reports: Arc<AtomicU64>,
    output_reports: Arc<AtomicU64>,
    bt_audio_packets: Arc<AtomicU64>,
    installing_drivers: AtomicBool,
    test_audio_busy: Arc<AtomicBool>,
    test_lightbar_idx: AtomicU8,
    watcher_join: Mutex<Option<thread::JoinHandle<()>>>,
    out_tx_join: Mutex<Option<thread::JoinHandle<()>>>,
}

struct VirtualPadHolder {
    vds: Arc<VirtualDualSense>,
    server: UsbIpServer,
    streamer_stop: Arc<AtomicBool>,
    streamer_join: Option<thread::JoinHandle<()>>,
    port: u16,
    edge: bool,
}

impl Drop for VirtualPadHolder {
    fn drop(&mut self) {
        self.streamer_stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.streamer_join.take() {
            let _ = j.join();
        }
        self.server.stop();
    }
}

impl BridgeManager {
    pub fn new(settings: BridgeSettings) -> Arc<Self> {
        let opus_lib = DynOpusLib::try_load().map(Arc::new);
        let opus_path = opus_lib.as_ref().map(|l| l.path().to_string());
        let opus_cb = opus_lib.as_ref().and_then(|lib| {
            let mut enc = lib.create_speaker_encoder()?;
            Some(Box::new(move |pcm_480: &[f32; 960]| enc.encode_480_stereo(pcm_480))
                as dualsense_usbip::OpusEncodeCallback)
        });

        let cached_deps = WindowsDependencyStatus::probe_with_opus(opus_path);
        let radio_profile = probe_bluetooth_radio(None, 0);

        let audio_pipe = Arc::new(BridgeAudioPipeline::new(
            settings.max_haptic_latency_ms,
            opus_cb,
        ));
        let bridge_en = settings.bridge_enabled;
        let spk_en = settings.speaker_enabled;
        let mute_sil = settings.mute_amp_when_silent;

        let shared = Arc::new(Mutex::new(SharedState {
            settings,
            active: None,
            feature_cache: HashMap::new(),
            raw_f09: None,
            last_usb_output: None,
            trigger_state_dirty: true,
            bt_audio_tx_active: false,
            game_audio: GameAudioState::default(),
            sent_audio_vol_mute: None,
            battery_percent: 80,
            last_battery_lightbar_tier: None,
            charging: false,
            headphones_plugged: false,
            hidhide_cloaked: false,
            hidhide_error: None,
            last_game_r2_mode: 0,
            last_game_l2_mode: 0,
            last_game_trig_cap: 0,
            last_game_lightbar: None,
            game_lightbar_active: false,
            connect_lightbar_rearm_at: None,
            wired_usb_detected: false,
            virtual_attached: false,
            product_name: "Waiting for Bluetooth DualSense...".into(),
            bt_mac: "—".into(),
            bt_instance_id: String::new(),
            last_status: "Ready — connect DualSense over Bluetooth".into(),
            log_ring: VecDeque::with_capacity(64),
            next_log_seq: 1,
            keepalive_ts: 1,
            last_keepalive: Instant::now(),
            last_input: DualSenseInput::default(),
            cached_deps,
            radio_profile,
            telemetry: BtLinkTelemetry::new(),
        }));

        Arc::new(Self {
            stop: Arc::new(AtomicBool::new(false)),
            stop_signal: Arc::new((Mutex::new(false), Condvar::new())),
            bt_connected_flag: Arc::new(AtomicBool::new(false)),
            bridge_enabled_flag: Arc::new(AtomicBool::new(bridge_en)),
            speaker_enabled_flag: Arc::new(AtomicBool::new(spk_en)),
            bt_opus_allowed_flag: Arc::new(AtomicBool::new(spk_en)),
            host_vol_pct: Arc::new(AtomicU8::new(100)),
            host_muted_flag: Arc::new(AtomicBool::new(false)),
            mute_silent_flag: Arc::new(AtomicBool::new(mute_sil)),
            audio_stream_live_flag: Arc::new(AtomicBool::new(false)),
            shared,
            bt_tx: Mutex::new((BtProtocolState::new(), Instant::now())),
            out_tx_queue: Arc::new((Mutex::new(PendingStateTx::new()), Condvar::new())),
            audio_pipe,
            opus_lib,
            virtual_pad: Mutex::new(None),
            input_reports: Arc::new(AtomicU64::new(0)),
            output_reports: Arc::new(AtomicU64::new(0)),
            bt_audio_packets: Arc::new(AtomicU64::new(0)),
            installing_drivers: AtomicBool::new(false),
            test_audio_busy: Arc::new(AtomicBool::new(false)),
            test_lightbar_idx: AtomicU8::new(0),
            watcher_join: Mutex::new(None),
            out_tx_join: Mutex::new(None),
        })
    }

    pub fn start(self: &Arc<Self>) {
        let mgr_out = Arc::clone(self);
        let out_handle = thread::Builder::new()
            .name("ds-win-bt-state".into())
            .spawn(move || mgr_out.bt_output_tx_loop())
            .ok();
        if let Ok(mut g) = self.out_tx_join.lock() {
            *g = out_handle;
        }

        let mgr = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("ds-win-watcher".into())
            .spawn(move || mgr.watcher_loop())
            .ok();
        if let Ok(mut g) = self.watcher_join.lock() {
            *g = handle;
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut stopped) = self.stop_signal.0.lock() {
            *stopped = true;
            self.stop_signal.1.notify_all();
        }
        self.audio_pipe.notify_all();
        self.out_tx_queue.1.notify_all();
        if let Ok(g) = self.shared.lock() {
            if let Some(ref link) = g.active {
                link.dev.cancel_pending_reads();
            }
        }
        let old_vp = self
            .virtual_pad
            .lock()
            .ok()
            .and_then(|mut vp| vp.take());
        self.audio_pipe.notify_all();
        drop(old_vp);
        if let Ok(mut j) = self.out_tx_join.lock() {
            if let Some(h) = j.take() {
                let _ = h.join();
            }
        }
        if let Ok(mut j) = self.watcher_join.lock() {
            if let Some(h) = j.take() {
                let _ = h.join();
            }
        }
    }

    /// Lock-free connection check safe for high-frequency UI canvas timers (zero loader lock!).
    #[allow(dead_code)]
    pub fn is_bt_connected(&self) -> bool {
        self.bt_connected_flag.load(Ordering::Relaxed)
    }

    pub fn settings(&self) -> BridgeSettings {
        self.shared
            .lock()
            .map(|g| g.settings.clone())
            .unwrap_or_default()
    }

    #[inline]
    fn compute_opus_allowed(
        speaker_enabled: bool,
        host_vol: u8,
        host_muted: bool,
        hp_plugged: bool,
        game_audio: GameAudioState,
    ) -> bool {
        if !speaker_enabled || host_muted || host_vol == 0 {
            return false;
        }
        if hp_plugged {
            !game_audio.mutes_headphones()
        } else {
            !game_audio.mutes_internal_speaker()
        }
    }

    #[inline]
    fn refresh_opus_allowed_from_state(&self, g: &SharedState) -> bool {
        let allowed = Self::compute_opus_allowed(
            g.settings.speaker_enabled,
            self.host_vol_pct.load(Ordering::Relaxed),
            self.host_muted_flag.load(Ordering::Relaxed),
            g.headphones_plugged,
            g.game_audio,
        );
        self.bt_opus_allowed_flag.store(allowed, Ordering::Relaxed);
        allowed
    }

    #[allow(dead_code)]
    pub fn update_settings(&self, new_settings: BridgeSettings) {
        self.audio_pipe
            .set_max_latency_ms(new_settings.max_haptic_latency_ms);
        self.bridge_enabled_flag
            .store(new_settings.bridge_enabled, Ordering::Relaxed);
        self.speaker_enabled_flag
            .store(new_settings.speaker_enabled, Ordering::Relaxed);
        self.mute_silent_flag
            .store(new_settings.mute_amp_when_silent, Ordering::Relaxed);
        if !new_settings.speaker_enabled {
            self.bt_opus_allowed_flag.store(false, Ordering::Relaxed);
            self.audio_pipe.clear_speaker();
        }

        let mut mic_changed_to = None;
        let mut mute_or_spk_changed = false;
        let mut lightbar_changed = false;
        let mut cancel_active = false;
        let mut clear_spk = false;

        if let Ok(mut g) = self.shared.lock() {
            if g.settings.mic_duplex_enabled != new_settings.mic_duplex_enabled {
                mic_changed_to = Some(new_settings.mic_duplex_enabled);
            }
            if g.settings.mute_amp_when_silent != new_settings.mute_amp_when_silent
                || g.settings.speaker_enabled != new_settings.speaker_enabled
            {
                mute_or_spk_changed = true;
            }
            if g.settings.lightbar_mode != new_settings.lightbar_mode
                || g.settings.idle_lightbar_mode != new_settings.idle_lightbar_mode
                || g.settings.led_brightness != new_settings.led_brightness
            {
                lightbar_changed = true;
                g.last_battery_lightbar_tier = None;
            }
            if g.settings.synthetic_mac != new_settings.synthetic_mac {
                if let Some(ref raw09) = g.raw_f09.clone() {
                    g.feature_cache.insert(
                        0x09,
                        bt_feature_to_usb_feature(0x09, raw09, new_settings.synthetic_mac),
                    );
                }
            }
            if g.settings.bridge_enabled && !new_settings.bridge_enabled && g.active.is_some() {
                cancel_active = true;
            }
            g.settings = new_settings.clone();
            g.sent_audio_vol_mute = None;
            g.last_usb_output = None;
            g.trigger_state_dirty = true;
            if !self.refresh_opus_allowed_from_state(&g) {
                clear_spk = true;
            }
        }
        if clear_spk {
            self.audio_pipe.clear_speaker();
        }

        if cancel_active {
            if let Ok(g) = self.shared.lock() {
                if let Some(ref link) = g.active {
                    link.dev.cancel_pending_reads();
                }
            }
        }

        let _ = new_settings.save();
        if let Some(mic_on) = mic_changed_to {
            self.queue_bt_audio_control(mic_on);
        }
        // Immediately re-sync speaker volume/unmute when toggling silent-amp mute OFF so speaker never stays muted!
        if mute_or_spk_changed {
            let vol_mute = self
                .virtual_pad
                .lock()
                .ok()
                .and_then(|vp| vp.as_ref().map(|h| h.vds.speaker_volume_and_mute()))
                .unwrap_or((100, false));
            self.queue_speaker_volume_sync(vol_mute.0, vol_mute.1);
        }
        if lightbar_changed {
            self.apply_current_lightbar_async();
        }
    }

    /// Applies the one-click Weak Bluetooth Optimization profile:
    /// - Disables BT Speaker Opus (-74% BT downlink airtime: 547B `0x39` -> 142B `0x32` while keeping 100% HD Haptics & Adaptive Triggers!)
    /// - Disables BT Mic Duplex & Keep-Alive (frees ACL slots)
    /// - Enables Double-Frame 47 Hz pacing (`double_frame_0x39 = true`) + larger controller jitter buffer (`bt_buffer_length = 64`)
    /// - Enables Weak BT throttling for non-trigger `0x31` polls & shorter idle warm tail (`weak_bt_mode = true`)
    #[allow(dead_code)]
    pub fn apply_weak_bt_optimization(&self) -> BridgeSettings {
        let mut s = self.settings();
        s.weak_bt_mode = true;
        s.mic_duplex_enabled = false;
        s.speaker_enabled = false;
        s.double_frame_0x39 = true;
        s.bt_buffer_length = 64;
        s.max_haptic_latency_ms = 85;
        s.keepalive_enabled = false;
        self.update_settings(s.clone());
        self.push_log(
            "Applied Weak Bluetooth optimization (Haptics-Priority 142B 47Hz, buf 64, -74% BT load)"
                .into(),
        );
        s
    }

    /// Restores the Ultra-Low Latency profile for healthy BT 5.0+ adapters.
    #[allow(dead_code)]
    pub fn apply_low_latency_preset(&self) -> BridgeSettings {
        let mut s = self.settings();
        s.weak_bt_mode = false;
        s.speaker_enabled = true;
        s.double_frame_0x39 = true;
        s.bt_buffer_length = 48;
        s.max_haptic_latency_ms = 60;
        s.mic_duplex_enabled = false;
        self.update_settings(s.clone());
        self.push_log("Applied Low-Latency Bluetooth profile (Speaker + HD Haptics, buf 48)".into());
        s
    }

    /// Re-probes the local PC Bluetooth radio & co-connected devices on demand.
    #[allow(dead_code)]
    pub fn recheck_bluetooth_adapter(&self) -> BtHealthSnapshot {
        let (inst_id, mac) = self
            .shared
            .lock()
            .ok()
            .map(|g| {
                let mac = g.active.as_ref().map(|a| a.bt_mac_u64).unwrap_or(0);
                let id = if g.bt_instance_id.is_empty() {
                    None
                } else {
                    Some(g.bt_instance_id.clone())
                };
                (id, mac)
            })
            .unwrap_or((None, 0));
        let prof = probe_bluetooth_radio(inst_id.as_deref(), mac);
        let drops = self.audio_pipe.drop_count();
        if let Ok(mut g) = self.shared.lock() {
            g.radio_profile = prof;
            let conn = g.active.is_some();
            let weak = g.settings.weak_bt_mode;
            let r = g.radio_profile.clone();
            return g.telemetry.evaluate(&r, conn, weak, drops);
        }
        BtHealthSnapshot::default()
    }

    /// Refreshes cached `usbip-win2` / `HidHide` installation status without reloading `opus.dll`.
    #[allow(dead_code)]
    pub fn refresh_dependencies(&self) {
        let opus_path = self.opus_lib.as_ref().map(|l| l.path().to_string());
        let deps = WindowsDependencyStatus::probe_with_opus(opus_path);
        if let Ok(mut g) = self.shared.lock() {
            g.cached_deps = deps;
        }
    }

    /// Runs elevated HidHideCLI via UAC `"runas"` to cloak the active raw Bluetooth DualSense.
    #[allow(dead_code)]
    pub fn cloak_bt_elevated(&self) -> Result<String, String> {
        let bt_id = self
            .shared
            .lock()
            .ok()
            .map(|g| g.bt_instance_id.clone())
            .unwrap_or_default();
        if bt_id.is_empty() {
            return Err("Connect a Bluetooth DualSense first.".into());
        }
        let res = hidhide_cloak_bt_elevated(&bt_id);
        match &res {
            Ok(msg) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = true;
                    g.hidhide_error = None;
                }
                self.push_log(msg.clone());
            }
            Err(e) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_error = Some(e.clone());
                }
                self.push_log(format!("HidHide: {e}"));
            }
        }
        res
    }

    /// Runs elevated HidHideCLI `--dev-unhide` via UAC `"runas"` as fallback.
    #[allow(dead_code)]
    pub fn uncloak_bt_elevated(&self) -> Result<String, String> {
        let bt_id = self
            .shared
            .lock()
            .ok()
            .map(|g| g.bt_instance_id.clone())
            .unwrap_or_default();
        if bt_id.is_empty() {
            return Err("No Bluetooth HID Instance ID cached.".into());
        }
        let res = crate::win_system::hidhide_uncloak_bt_elevated(&bt_id);
        match &res {
            Ok(msg) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = false;
                }
                self.push_log(msg.clone());
            }
            Err(e) => self.push_log(format!("HidHide: {e}")),
        }
        res
    }

    pub fn snapshot(&self) -> BridgeSnapshot {
        let audio_streaming = self
            .virtual_pad
            .lock()
            .ok()
            .and_then(|vp| vp.as_ref().map(|h| h.vds.is_audio_streaming()))
            .unwrap_or(false);
        let haptics_active = self.audio_pipe.is_haptics_active(Duration::from_millis(1200));
        let haptics_peak_pct = self.audio_pipe.haptics_peak_percent();
        let speaker_active = self.audio_pipe.is_speaker_active(Duration::from_millis(450));
        let audio_drops = self.audio_pipe.drop_count();

        let Ok(mut g) = self.shared.lock() else {
            return BridgeSnapshot::default();
        };
        let bt_connected = g.active.is_some();
        let radio = g.radio_profile.clone();
        let weak_mode = g.settings.weak_bt_mode;
        let bt_health = g.telemetry.evaluate(&radio, bt_connected, weak_mode, audio_drops);
        let peak_wr = bt_health.peak_write_ms as f64;

        BridgeSnapshot {
            bt_connected,
            wired_usb_detected: g.wired_usb_detected,
            virtual_usb_attached: g.virtual_attached,
            audio_streaming,
            haptics_active,
            haptics_peak_pct,
            speaker_active: speaker_active && self.bt_opus_allowed_flag.load(Ordering::Relaxed),
            headphones_plugged: g.headphones_plugged,
            hidhide_cloaked: g.hidhide_cloaked,
            hidhide_error: g.hidhide_error.clone(),
            last_game_r2_mode: g.last_game_r2_mode,
            last_game_l2_mode: g.last_game_l2_mode,
            last_game_trig_cap: g.last_game_trig_cap,
            last_game_lightbar: g.last_game_lightbar,
            product_name: g.product_name.clone(),
            bt_mac: g.bt_mac.clone(),
            battery_percent: if bt_connected {
                Some(g.battery_percent)
            } else {
                None
            },
            charging: g.charging,
            input_reports: self.input_reports.load(Ordering::Relaxed),
            output_reports: self.output_reports.load(Ordering::Relaxed),
            bt_audio_packets: self.bt_audio_packets.load(Ordering::Relaxed),
            max_write_ms: peak_wr,
            weak_bt_mode: weak_mode,
            last_status_message: g.last_status.clone(),
            deps: g.cached_deps.clone(),
            bt_health,
        }
    }

    /// Returns `(new_lines, latest_seq)` strictly after `after_seq` so CLI logging never stalls at 64 entries.
    pub fn recent_logs_since(&self, after_seq: u64) -> (Vec<String>, u64) {
        self.shared
            .lock()
            .map(|g| {
                let mut latest = after_seq;
                let mut out = Vec::new();
                for (seq, msg) in &g.log_ring {
                    if *seq > after_seq {
                        out.push(msg.clone());
                        latest = latest.max(*seq);
                    }
                }
                (out, latest)
            })
            .unwrap_or((Vec::new(), after_seq))
    }

    pub fn power_off_controller(&self) -> bool {
        let active_info = self.shared.lock().ok().and_then(|g| {
            g.active
                .as_ref()
                .map(|a| (Arc::clone(&a.dev), a.bt_mac_u64))
        });
        if let Some((dev, mac)) = active_info {
            let ok = dev.power_off_bt(mac);
            self.push_log(if ok {
                "Powered off Bluetooth DualSense (0x08 / BT disconnect)".into()
            } else {
                "Power-off command sent (controller may already be off)".into()
            });
            ok
        } else {
            false
        }
    }

    pub fn reattach_usbip(&self) -> Result<String, String> {
        let port = self
            .virtual_pad
            .lock()
            .ok()
            .and_then(|vp| vp.as_ref().map(|h| h.port))
            .unwrap_or_else(|| self.settings().usbip_port);
        let res = usbip_attach(port, "1-1");
        match &res {
            Ok(m) => self.push_log(format!("usbip-win2: {m}")),
            Err(e) => self.push_log(format!("usbip-win2 attach failed: {e}")),
        }
        res
    }

    #[allow(dead_code)]
    pub fn apply_hidhide_cloak(&self) -> Result<String, String> {
        let inst = self
            .shared
            .lock()
            .map(|g| g.bt_instance_id.clone())
            .unwrap_or_default();
        if inst.is_empty() {
            return Err("Connect a Bluetooth DualSense first so its HID Instance ID is known".into());
        }
        let res = hidhide_cloak_bt_device(&inst);
        match &res {
            Ok(m) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = true;
                    g.hidhide_error = None;
                }
                self.push_log(m.clone());
            }
            Err(e) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = false;
                    g.hidhide_error = Some(e.clone());
                }
            }
        }
        res
    }

    #[allow(dead_code)]
    pub fn uncloak_hidhide(&self) -> Result<String, String> {
        let inst = self
            .shared
            .lock()
            .map(|g| g.bt_instance_id.clone())
            .unwrap_or_default();
        if inst.is_empty() {
            return Err("No Bluetooth HID Instance ID cached".into());
        }
        let res = hidhide_uncloak_bt_device(&inst).or_else(|_| hidhide_uncloak_bt_elevated(&inst));
        match &res {
            Ok(m) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = false;
                    g.hidhide_error = None;
                }
                self.push_log(m.clone());
            }
            Err(e) => self.push_log(format!("HidHide: {e}")),
        }
        res
    }

    /// Auto-installs missing `usbip-win2` and/or `HidHide` drivers via elevated UAC installer.
    #[allow(dead_code)]
    pub fn install_missing_drivers(&self) -> Result<DriverInstallOutcome, String> {
        if self
            .installing_drivers
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Driver installer is already running.".into());
        }
        self.refresh_dependencies();
        let deps = self
            .shared
            .lock()
            .map(|g| g.cached_deps.clone())
            .unwrap_or_else(|_| WindowsDependencyStatus::probe_with_opus(None));
        let need_usbip = deps.usbip_exe.is_none();
        let need_hidhide = deps.hidhide_cli.is_none();
        if !need_usbip && !need_hidhide {
            self.installing_drivers.store(false, Ordering::SeqCst);
            let msg = "usbip-win2 and HidHide are already installed.".to_string();
            self.push_log(msg.clone());
            return Ok(DriverInstallOutcome {
                usbip_installed: true,
                hidhide_installed: true,
                reboot_recommended: false,
                message: msg,
            });
        }

        let mut list = Vec::new();
        if need_usbip {
            list.push("usbip-win2");
        }
        if need_hidhide {
            list.push("HidHide");
        }
        self.push_log(format!(
            "Installing {} (approve Windows UAC prompt)...",
            list.join(" + ")
        ));

        let res = install_windows_drivers(need_usbip, need_hidhide);
        self.installing_drivers.store(false, Ordering::SeqCst);
        self.refresh_dependencies();

        match &res {
            Ok(out) => {
                self.push_log(out.message.clone());
                if out.usbip_installed && self.settings().auto_attach_usbip {
                    let _ = self.reattach_usbip();
                }
            }
            Err(e) => self.push_log(format!("Driver install: {e}")),
        }
        res
    }

    #[allow(dead_code)]
    pub fn push_log(&self, msg: String) {
        if let Ok(mut g) = self.shared.lock() {
            let seq = g.next_log_seq;
            g.next_log_seq = g.next_log_seq.wrapping_add(1);
            g.last_status = msg.clone();
            g.log_ring.push_back((seq, msg));
            while g.log_ring.len() > 64 {
                g.log_ring.pop_front();
            }
        }
    }

    fn wait_stop_or(&self, dur: Duration) -> bool {
        let Ok(guard) = self.stop_signal.0.lock() else {
            return self.stop.load(Ordering::Relaxed);
        };
        if *guard || self.stop.load(Ordering::Relaxed) {
            return true;
        }
        let (guard, _) = self
            .stop_signal
            .1
            .wait_timeout(guard, dur)
            .unwrap_or_else(|e| e.into_inner());
        *guard || self.stop.load(Ordering::Relaxed)
    }

    fn watcher_loop(self: Arc<Self>) {
        set_current_thread_priority_highest();
        while !self.stop.load(Ordering::Relaxed) {
            if !self.bridge_enabled_flag.load(Ordering::Relaxed) {
                if self.wait_stop_or(Duration::from_millis(250)) {
                    break;
                }
                continue;
            }

            let devices = WinHidDevice::enumerate();
            let has_real_usb = devices.iter().any(|d| !d.is_bluetooth && !d.is_virtual_usbip);
            if let Ok(mut g) = self.shared.lock() {
                g.wired_usb_detected = has_real_usb;
            }

            let bt_candidate = devices.into_iter().find(|d| d.is_bluetooth);
            if let Some(bt_info) = bt_candidate {
                match WinHidDevice::open(bt_info.clone()) {
                    Ok(dev) => {
                        let dev = Arc::new(dev);
                        self.run_bluetooth_session(dev);
                    }
                    Err(e) => {
                        self.push_log(format!("Could not open BT DualSense: {e}"));
                        if self.wait_stop_or(Duration::from_millis(800)) {
                            break;
                        }
                    }
                }
            } else if self.wait_stop_or(Duration::from_millis(600)) {
                break;
            }
        }
    }

    fn ensure_virtual_pad(self: &Arc<Self>, edge: bool) -> Arc<VirtualDualSense> {
        let mut vp_guard = loop {
            let mut vp_guard = self.virtual_pad.lock().unwrap();
            match vp_guard.as_ref() {
                Some(existing) if existing.edge == edge => return Arc::clone(&existing.vds),
                Some(_) => {
                    // Drop old VirtualPadHolder OUTSIDE lock so joining ds-win-bt-audio can never deadlock!
                    let old_vp = vp_guard.take();
                    drop(vp_guard);
                    self.audio_pipe.notify_all();
                    drop(old_vp);
                }
                None => break vp_guard,
            }
        };

        let mgr_feat = Arc::clone(self);
        let mgr_set_feat = Arc::clone(self);
        let mgr_out = Arc::clone(self);
        let mgr_audio = Arc::clone(self);
        let mgr_mic = Arc::clone(self);
        let mgr_vol = Arc::clone(self);
        let mgr_itf = Arc::clone(self);

        let hooks = VirtualDualSenseHooks {
            get_feature: Box::new(move |id| mgr_feat.handle_usb_get_feature(id)),
            set_feature: Box::new(move |id, data| mgr_set_feat.handle_usb_set_feature(id, data)),
            output_report: Box::new(move |usb_0x02| mgr_out.handle_usb_output_report(usb_0x02)),
            audio_out_4ch: Box::new(move |pcm| {
                // Skip DSP/Opus work while BT is disconnected so audio_drops never inflate while idle
                if !mgr_audio.bt_connected_flag.load(Ordering::Relaxed) {
                    return;
                }
                // Fast lock-free-friendly ingestion on urb_loop; Opus encoding runs on streamer thread!
                let opus_en = mgr_audio.bt_opus_allowed_flag.load(Ordering::Relaxed);
                mgr_audio.audio_pipe.push_usb_4ch_pcm_fast(pcm, opus_en);
            }),
            mic_in_2ch: Box::new(move |out_buf| {
                mgr_mic.audio_pipe.read_usb_mic_2ch_pcm(out_buf);
            }),
            volume_changed: Box::new(move |vol, muted| {
                mgr_vol.host_vol_pct.store(vol, Ordering::Relaxed);
                mgr_vol.host_muted_flag.store(muted, Ordering::Relaxed);
                let allowed = mgr_vol
                    .shared
                    .lock()
                    .ok()
                    .map(|g| mgr_vol.refresh_opus_allowed_from_state(&g))
                    .unwrap_or(false);
                if !allowed {
                    mgr_vol.audio_pipe.clear_speaker();
                }
                mgr_vol.queue_speaker_volume_sync(vol, muted);
            }),
            interface_changed: Box::new(move |itf, alt| {
                if itf == 1 {
                    mgr_itf
                        .audio_stream_live_flag
                        .store(alt != 0, Ordering::Relaxed);
                    if alt == 0 {
                        mgr_itf.audio_pipe.clear();
                        let reset_idle = if let Ok(mut g) = mgr_itf.shared.lock() {
                            g.game_audio = GameAudioState::default();
                            g.sent_audio_vol_mute = None;
                            mgr_itf.refresh_opus_allowed_from_state(&g);
                            if g.last_game_lightbar == Some((0, 0, 0)) {
                                g.game_lightbar_active = false;
                                g.last_game_lightbar = None;
                                g.last_battery_lightbar_tier = None;
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if reset_idle {
                            mgr_itf.apply_current_lightbar_async();
                        }
                    } else {
                        let mgr_mix = Arc::clone(&mgr_itf);
                        let _ = thread::Builder::new()
                            .name("ds-win-mixer-fix".into())
                            .spawn(move || {
                                thread::sleep(Duration::from_millis(450));
                                let n = crate::win_audio::enforce_dualsense_sessions_100();
                                if n > 0 {
                                    mgr_mix.push_log(format!(
                                        "Volume Mixer: Raised {n} game session(s) on DualSense to 100%"
                                    ));
                                }
                            });
                    }
                    mgr_itf.push_log(if alt != 0 {
                        "Game opened 4-ch 48 kHz Audio/Haptics stream".into()
                    } else {
                        "4-ch Audio/Haptics stream closed".into()
                    });
                } else if itf == 2 {
                    let mic_duplex = mgr_itf.settings().mic_duplex_enabled;
                    if mic_duplex {
                        mgr_itf.queue_bt_audio_control(alt != 0);
                    }
                }
            }),
        };

        let vds = Arc::new(VirtualDualSense::new("1-1", edge, hooks));
        let port = self.settings().usbip_port;
        let mgr_log = Arc::clone(self);
        let mgr_att = Arc::clone(self);

        let server = match UsbIpServer::start(
            port,
            Arc::clone(&vds),
            move |msg| mgr_log.push_log(msg),
            move |attached| {
                if !attached {
                    mgr_att
                        .audio_stream_live_flag
                        .store(false, Ordering::Relaxed);
                    mgr_att.host_vol_pct.store(100, Ordering::Relaxed);
                    mgr_att.host_muted_flag.store(false, Ordering::Relaxed);
                }
                let need_idle_lb = if let Ok(mut g) = mgr_att.shared.lock() {
                    g.virtual_attached = attached;
                    if !attached {
                        g.game_audio = GameAudioState::default();
                        g.sent_audio_vol_mute = None;
                        mgr_att.refresh_opus_allowed_from_state(&g);
                        g.game_lightbar_active = false;
                        g.last_game_lightbar = None;
                        g.last_battery_lightbar_tier = None;
                        g.active.is_some()
                    } else {
                        false
                    }
                } else {
                    false
                };
                if need_idle_lb {
                    mgr_att.apply_current_lightbar_async();
                }
            },
        ) {
            Ok(s) => s,
            Err(e) => {
                self.push_log(format!("USB/IP port {port} bind failed: {e}"));
                UsbIpServer::start(0, Arc::clone(&vds), |_| {}, |_| {})
                    .expect("ephemeral loopback bind")
            }
        };

        let streamer_stop = Arc::new(AtomicBool::new(false));
        let st_stop = Arc::clone(&streamer_stop);
        let mgr_stream = Arc::clone(self);
        let vds_stream = Arc::clone(&vds);
        let streamer_join = thread::Builder::new()
            .name("ds-win-bt-audio".into())
            .spawn(move || mgr_stream.bt_audio_streamer_loop(vds_stream, st_stop))
            .ok();

        let auto_attach = self.settings().auto_attach_usbip;
        let actual_port = server.local_addr().port();

        *vp_guard = Some(VirtualPadHolder {
            vds: Arc::clone(&vds),
            server,
            streamer_stop,
            streamer_join,
            port: actual_port,
            edge,
        });
        drop(vp_guard);

        if auto_attach {
            let mgr_attach = Arc::clone(self);
            let _ = thread::Builder::new()
                .name("usbip-auto-attach".into())
                .spawn(move || {
                    thread::sleep(Duration::from_millis(450));
                    let _ = mgr_attach.reattach_usbip();
                });
        }

        vds
    }

    fn run_bluetooth_session(self: &Arc<Self>, dev: Arc<WinHidDevice>) {
        let info = dev.info().clone();
        // Reading Feature Report 0x05 switches BT DualSense into Enhanced 0x31 input mode!
        let f05 = dev.get_feature(0x05);
        let f09 = dev.get_feature(0x09);
        let f0b = dev.get_feature(0x0B);
        let f20 = dev.get_feature(0x20);
        let f22 = dev.get_feature(0x22);

        let bt_mac_u64 = f09.as_deref().map(bt_address_from_pairing_0x09).unwrap_or(0);
        let bt_mac_str = f09
            .as_deref()
            .map(format_mac_from_pairing)
            .unwrap_or_else(|| "—".into());

        // Probe the exact local Bluetooth radio serving this DualSense (+ co-connected BT audio check!)
        let radio_prof = probe_bluetooth_radio(Some(&info.instance_id), bt_mac_u64);

        let settings = self.settings();
        {
            if let Ok(mut g) = self.shared.lock() {
                // Always refresh feature_cache on every session so swapping controllers never serves stale IMU/MAC!
                g.feature_cache.clear();
                if let Some(ref b) = f05 {
                    g.feature_cache
                        .insert(0x05, bt_feature_to_usb_feature(0x05, b, false));
                }
                if let Some(ref b) = f09 {
                    g.raw_f09 = Some(b.clone());
                    g.feature_cache.insert(
                        0x09,
                        bt_feature_to_usb_feature(0x09, b, settings.synthetic_mac),
                    );
                }
                if let Some(ref b) = f0b {
                    g.feature_cache
                        .insert(0x0B, bt_feature_to_usb_feature(0x0B, b, false));
                }
                if let Some(ref b) = f20 {
                    g.feature_cache
                        .insert(0x20, bt_feature_to_usb_feature(0x20, b, false));
                }
                if let Some(ref b) = f22 {
                    g.feature_cache
                        .insert(0x22, bt_feature_to_usb_feature(0x22, b, false));
                }
                // Defer publishing `g.active` & `bt_connected_flag` until HidHide + BT init complete!
                g.active = None;
                g.product_name = info.product_name.clone();
                g.bt_mac = bt_mac_str.clone();
                g.bt_instance_id = info.instance_id.clone();
                g.last_usb_output = None;
                g.trigger_state_dirty = true;
                g.sent_audio_vol_mute = None;
                g.hidhide_cloaked = false;
                g.hidhide_error = None;
                g.last_game_r2_mode = 0;
                g.last_game_l2_mode = 0;
                g.last_game_trig_cap = 0;
                g.last_battery_lightbar_tier = None;
                g.connect_lightbar_rearm_at = None;
                g.radio_profile = radio_prof;
                g.telemetry.reset(true);
            }
        }

        // Optional HidHide auto-cloak of raw Bluetooth DualSense
        if settings.hidhide_cloak_bt && !info.instance_id.is_empty() {
            match hidhide_cloak_bt_device(&info.instance_id) {
                Ok(msg) => {
                    if let Ok(mut g) = self.shared.lock() {
                        g.hidhide_cloaked = true;
                        g.hidhide_error = None;
                    }
                    self.push_log(msg);
                }
                Err(err) => {
                    if let Ok(mut g) = self.shared.lock() {
                        g.hidhide_cloaked = false;
                        g.hidhide_error = Some(err.clone());
                    }
                    self.push_log(format!(
                        "HidHide not active ({err}) — click Cloak BT on Main tab to prevent dual-controller conflicts"
                    ));
                }
            }
        }

        if self.stop.load(Ordering::Relaxed) || !self.bridge_enabled_flag.load(Ordering::Relaxed) {
            self.cleanup_bt_session(None);
            return;
        }

        let vds = self.ensure_virtual_pad(info.pid == DUALSENSE_EDGE_PID);
        self.push_log(format!("Connected {} ({})", info.product_name, bt_mac_str));

        // Reset firmware motor power to 100%, unlock BT lightbar control (with settle delay),
        // then initialize audio/speaker, volume & active Lightbar BEFORE opening live BT traffic!
        let _ = self.send_bt_on_dev(&dev, settings.weak_bt_mode, None, |proto, out| {
            let p = proto.build_bt_init_motor_power_0x31();
            out[..p.len()].copy_from_slice(&p);
            p.len()
        });
        thread::sleep(Duration::from_millis(15));
        let _ = self.send_bt_on_dev(&dev, settings.weak_bt_mode, None, |proto, out| {
            let p = proto.build_bt_lightbar_unlock_0x31();
            out[..p.len()].copy_from_slice(&p);
            p.len()
        });
        thread::sleep(Duration::from_millis(40));
        self.send_bt_audio_control_on_dev(Some(&dev), settings.mic_duplex_enabled);
        if settings.speaker_enabled {
            thread::sleep(Duration::from_millis(15));
            self.send_bt_speaker_init_on_dev(Some(&dev));
        }
        thread::sleep(Duration::from_millis(15));
        let (vol, muted) = vds.speaker_volume_and_mute();
        self.sync_speaker_volume_to_bt_on_dev(Some(&dev), vol, muted);
        self.apply_lightbar_on_dev(&dev);

        if let Ok(mut g) = self.shared.lock() {
            g.active = Some(ActiveLink {
                dev: Arc::clone(&dev),
                bt_mac_u64,
                last_activity: Instant::now(),
                last_controls: None,
            });
            // Re-unlock & re-apply lightbar 450 ms after connect once firmware boot fade settles
            // (restores game color if active, or idle color/battery charge once 0x31 battery arrives)
            g.connect_lightbar_rearm_at = Some(Instant::now() + Duration::from_millis(450));
        }
        self.bt_connected_flag.store(true, Ordering::SeqCst);

        let mut mic_decoder = self.opus_lib.as_ref().and_then(|l| l.create_mic_decoder());

        // Flush any packets queued during HidHide / init so the 250 Hz read loop starts at 0 ms lag!
        dev.flush_input_queue();
        let mut raw_buf = [0u8; 128];
        let mut last_f05_kick = Instant::now() - Duration::from_secs(1);

        // Main ultra-low-latency BT Input -> Virtual USB 0x01 loop (ZERO blocking TX on this thread!)
        while !self.stop.load(Ordering::Relaxed) && self.bridge_enabled_flag.load(Ordering::Relaxed)
        {
            match dev.read_input_into(&mut raw_buf) {
                Ok(n) => {
                    let raw = &raw_buf[..n];
                    if raw.len() >= 65 && raw[0] == 0x31 {
                        // Demux BT Mic Opus frames (buf[1] bit 1 ONLY)
                        if ((raw[1] >> 1) & 1) != 0 {
                            if raw.len() > 7 {
                                if let Some(ref mut dec) = mic_decoder {
                                    let pcm = dec.decode_mono_480(&raw[3..raw.len() - 4]);
                                    if !pcm.is_empty() {
                                        self.audio_pipe.push_bt_mic_mono_pcm(&pcm);
                                    }
                                }
                            }
                            continue;
                        }

                        if let Some(usb_0x01) = bt_input_0x31_to_usb_0x01(raw) {
                            // Push to virtual USB FIRST for absolute minimum game input latency!
                            vds.push_input(usb_0x01);
                            self.input_reports.fetch_add(1, Ordering::Relaxed);
                            self.update_telemetry_and_idle(&usb_0x01, &vds);
                        }
                    } else if !raw.is_empty() && raw[0] == 0x01 {
                        // Still in simple BT 0x01 mode; capture Feature 0x05 calibration when retry succeeds!
                        if last_f05_kick.elapsed() >= Duration::from_millis(250) {
                            last_f05_kick = Instant::now();
                            if let Some(f05_retry) = dev.get_feature(0x05) {
                                let missing_extras = self
                                    .shared
                                    .lock()
                                    .ok()
                                    .map(|mut g| {
                                        g.feature_cache.insert(
                                            0x05,
                                            bt_feature_to_usb_feature(0x05, &f05_retry, false),
                                        );
                                        (
                                            !g.feature_cache.contains_key(&0x09),
                                            !g.feature_cache.contains_key(&0x0B),
                                            !g.feature_cache.contains_key(&0x20),
                                            !g.feature_cache.contains_key(&0x22),
                                            g.settings.synthetic_mac,
                                        )
                                    })
                                    .unwrap_or((false, false, false, false, false));
                                let (need09, need0b, need20, need22, syn_mac) = missing_extras;
                                let r09 = if need09 { dev.get_feature(0x09) } else { None };
                                let r0b = if need0b { dev.get_feature(0x0B) } else { None };
                                let r20 = if need20 { dev.get_feature(0x20) } else { None };
                                let r22 = if need22 { dev.get_feature(0x22) } else { None };
                                if let Ok(mut g) = self.shared.lock() {
                                    if let Some(ref b) = r09 {
                                        g.raw_f09 = Some(b.clone());
                                        g.feature_cache.insert(
                                            0x09,
                                            bt_feature_to_usb_feature(0x09, b, syn_mac),
                                        );
                                    }
                                    if let Some(ref b) = r0b {
                                        g.feature_cache.insert(
                                            0x0B,
                                            bt_feature_to_usb_feature(0x0B, b, false),
                                        );
                                    }
                                    if let Some(ref b) = r20 {
                                        g.feature_cache.insert(
                                            0x20,
                                            bt_feature_to_usb_feature(0x20, b, false),
                                        );
                                    }
                                    if let Some(ref b) = r22 {
                                        g.feature_cache.insert(
                                            0x22,
                                            bt_feature_to_usb_feature(0x22, b, false),
                                        );
                                    }
                                }
                                let (mic_duplex, spk_en) = self
                                    .shared
                                    .lock()
                                    .ok()
                                    .map(|g| {
                                        (g.settings.mic_duplex_enabled, g.settings.speaker_enabled)
                                    })
                                    .unwrap_or((false, true));
                                let (lock, cvar) = &*self.out_tx_queue;
                                if let Ok(mut q) = lock.lock() {
                                    q.rearm_lightbar_unlock = true;
                                    q.audio_ctrl = Some(mic_duplex);
                                    if spk_en {
                                        q.speaker_init = true;
                                    }
                                    cvar.notify_one();
                                }
                            }
                        }
                    }
                }
                Err(_) => break,
            }
        }

        self.cleanup_bt_session(Some(&vds));
    }

    fn cleanup_bt_session(&self, vds: Option<&VirtualDualSense>) {
        self.bt_connected_flag.store(false, Ordering::SeqCst);
        if let Some(v) = vds {
            v.push_input(VirtualDualSense::neutral_input());
        }
        self.audio_pipe.clear();
        if let Ok(mut q) = self.out_tx_queue.0.lock() {
            q.clear();
        }
        if let Ok(mut g) = self.shared.lock() {
            g.active = None;
            g.bt_audio_tx_active = false;
            g.headphones_plugged = false;
            self.refresh_opus_allowed_from_state(&g);
            g.hidhide_cloaked = false;
            g.last_input = DualSenseInput::default();
            // Keep `last_game_lightbar` / `game_lightbar_active` intact while the Virtual USB pad
            // remains attached so hot-switching USB cable <-> BT restores the game's LED immediately.
            g.connect_lightbar_rearm_at = None;
            g.last_battery_lightbar_tier = None;
            g.telemetry.reset(false);
            g.last_status = "Bluetooth disconnected (Virtual USB pad stays attached for game)".into();
        }
    }

    /// Pure non-blocking telemetry + idle tracking on the 250 Hz input thread.
    /// NEVER calls `send_bt` or `WriteFile` — queues any mute/keepalive sync onto `ds-win-bt-state`!
    fn update_telemetry_and_idle(&self, usb_0x01: &[u8; 64], vds: &VirtualDualSense) {
        let now = Instant::now();
        let parsed_input = parse_input_report(usb_0x01, Transport::Usb);
        let status0 = usb_0x01[53];
        let status1 = usb_0x01[54];
        let bat_lvl = status0 & 0x0F;
        let chg_state = status0 >> 4;
        let charging = chg_state == 1;
        let pct = if chg_state == 2 {
            100
        } else {
            (bat_lvl.saturating_mul(10).saturating_add(5)).min(100)
        };
        let hp = (status1 & 0x01) != 0;

        let mut should_power_off = false;
        let mut queue_keepalive = false;
        let mut check_silent_mute = false;
        let mut refresh_lightbar = false;
        let mut rearm_lightbar_unlock = false;
        let mut clear_spk = false;

        if let Ok(mut g) = self.shared.lock() {
            g.telemetry.record_input(now);

            if let Some(inp) = parsed_input {
                if inp.r2_force_status != g.last_input.r2_force_status
                    || inp.l2_force_status != g.last_input.l2_force_status
                    || inp.r2_active_effect != g.last_input.r2_active_effect
                    || inp.l2_active_effect != g.last_input.l2_active_effect
                    || (inp.r2 < 12) != (g.last_input.r2 < 12)
                    || (inp.l2 < 12) != (g.last_input.l2 < 12)
                {
                    g.trigger_state_dirty = true;
                }
                g.last_input = inp;
            }
            g.battery_percent = pct;
            g.charging = charging;
            let prev_hp = g.headphones_plugged;
            g.headphones_plugged = hp;
            if hp != prev_hp {
                if !self.refresh_opus_allowed_from_state(&g) {
                    clear_spk = true;
                }
                check_silent_mute = true;
            }
            let bat_tier = if pct < 25 {
                0u8
            } else if pct < 60 {
                1u8
            } else {
                2u8
            };
            if let Some(rearm) = g.connect_lightbar_rearm_at {
                if now >= rearm {
                    g.connect_lightbar_rearm_at = None;
                    rearm_lightbar_unlock = true;
                }
            }
            if g.settings.lightbar_mode == LightbarMode::GameNative
                && g.last_game_lightbar == Some((0, 0, 0))
                && !self.audio_stream_live_flag.load(Ordering::Relaxed)
            {
                g.last_game_lightbar = None;
                g.game_lightbar_active = false;
                refresh_lightbar = true;
            }
            let using_battery_led = g.settings.lightbar_mode == LightbarMode::BatteryGradient
                || (g.settings.lightbar_mode == LightbarMode::GameNative
                    && !g.game_lightbar_active
                    && g.settings.idle_lightbar_mode == IdleLightbarMode::BatteryCharge);
            if using_battery_led && g.last_battery_lightbar_tier != Some(bat_tier) {
                g.last_battery_lightbar_tier = Some(bat_tier);
                refresh_lightbar = true;
            }

            let idle_mins = g.settings.idle_power_off_minutes;
            let keepalive_en = g.settings.keepalive_enabled && !g.settings.weak_bt_mode;

            if let Some(ref mut link) = g.active {
                let mut cur_ctrls = [0u8; 10];
                cur_ctrls.copy_from_slice(&usb_0x01[1..11]);
                let moved = match link.last_controls {
                    None => true,
                    Some(prev) => {
                        let sticks_moved = (0..6).any(|i| cur_ctrls[i].abs_diff(prev[i]) > 14);
                        let btns_changed = cur_ctrls[7..10] != prev[7..10];
                        sticks_moved || btns_changed
                    }
                };
                if moved {
                    link.last_controls = Some(cur_ctrls);
                    link.last_activity = now;
                } else if idle_mins > 0
                    && now.duration_since(link.last_activity)
                        >= Duration::from_secs(idle_mins as u64 * 60)
                {
                    should_power_off = true;
                }
            }

            if keepalive_en
                && !g.bt_audio_tx_active
                && now.duration_since(g.last_keepalive) >= Duration::from_secs(8)
            {
                g.last_keepalive = now;
                queue_keepalive = true;
            }

            if g.settings.mute_amp_when_silent || !g.settings.speaker_enabled {
                // Only check silent-amp / disabled-speaker transition every ~250 ms (every 64 reports)
                let count = self.input_reports.load(Ordering::Relaxed);
                if (count & 63) == 0 {
                    check_silent_mute = true;
                }
            }
        }

        if clear_spk {
            self.audio_pipe.clear_speaker();
        }
        if rearm_lightbar_unlock {
            let (lock, cvar) = &*self.out_tx_queue;
            if let Ok(mut q) = lock.lock() {
                q.rearm_lightbar_unlock = true;
                cvar.notify_one();
            }
        } else if refresh_lightbar {
            self.apply_current_lightbar_async();
        }
        if check_silent_mute {
            let (vol, muted) = vds.speaker_volume_and_mute();
            self.queue_speaker_volume_sync(vol, muted);
        }
        if queue_keepalive {
            let (lock, cvar) = &*self.out_tx_queue;
            if let Ok(mut q) = lock.lock() {
                q.keepalive = true;
                cvar.notify_one();
            }
        }
        if should_power_off {
            self.push_log("Idle auto power-off timer reached".into());
            let _ = self.power_off_controller();
        }
    }

    fn handle_usb_get_feature(&self, report_id: u8) -> Option<Vec<u8>> {
        // Serve strictly from pre-populated feature cache so `urb_loop` NEVER stalls 20-100+ ms on BT control I/O!
        if let Ok(g) = self.shared.lock() {
            if let Some(cached) = g.feature_cache.get(&report_id) {
                return Some(cached.clone());
            }
        }
        None
    }

    /// Serializes BOTH `BtProtocolState` (`seq`, `pkt_counter`), high-res Weak-BT inter-write spacing,
    /// AND `dev.write_output` into a zero-alloc `[u8; 547]` stack buffer under ONE lock so every BT
    /// report arrives in strictly monotonic `seq` order without holding `bt_tx` across telemetry locks.
    fn send_bt_on_dev<F>(
        &self,
        dev: &WinHidDevice,
        weak_bt: bool,
        wait_timer: Option<&HighResWaitTimer>,
        build: F,
    ) -> Result<f64, String>
    where
        F: FnOnce(&mut BtProtocolState, &mut [u8; 547]) -> usize,
    {
        let mut guard = self
            .bt_tx
            .lock()
            .map_err(|_| "BT TX lock poisoned".to_string())?;
        if weak_bt {
            let min_gap = Duration::from_millis(4);
            if let Some(rem) = min_gap.checked_sub(guard.1.elapsed()) {
                let rem_us = rem.as_micros() as u64;
                if rem_us > 600 {
                    if let Some(wt) = wait_timer {
                        wt.sleep_us(rem_us - 350);
                    } else {
                        HighResWaitTimer::new().sleep_us(rem_us - 350);
                    }
                }
                while guard.1.elapsed() < min_gap {
                    std::hint::spin_loop();
                }
            }
        }
        let mut buf = [0u8; 547];
        let len = build(&mut guard.0, &mut buf).min(547);
        let t0 = Instant::now();
        let res = dev.write_output(&buf[..len]);
        guard.1 = Instant::now();
        drop(guard);
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if res.is_err() {
            if let Ok(mut g) = self.shared.lock() {
                g.telemetry.record_write(elapsed_ms as f32, true);
            }
        } else if let Ok(mut g) = self.shared.try_lock() {
            g.telemetry.record_write(elapsed_ms as f32, false);
        }
        res.map_err(|e| format!("HID write failed: {e}"))?;
        Ok(elapsed_ms)
    }

    fn send_bt_fixed<F>(&self, weak_bt: bool, build: F) -> Result<f64, String>
    where
        F: FnOnce(&mut BtProtocolState, &mut [u8; 547]) -> usize,
    {
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)))
            .ok_or_else(|| "Connect a Bluetooth DualSense first.".to_string())?;
        self.send_bt_on_dev(&dev, weak_bt, None, build)
    }

    fn handle_usb_set_feature(&self, report_id: u8, data: &[u8]) {
        // Forward DualSense Edge calibration/profile & test/unlock feature reports asynchronously off urb_loop
        if !matches!(report_id, 0x80 | 0x81) && !(0x60..=0x7B).contains(&report_id) {
            return;
        }
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            if q.set_features.len() < 8 {
                q.set_features.push_back((report_id, data.to_vec()));
                cvar.notify_one();
            }
        }
    }

    fn send_usb_set_feature_now(&self, report_id: u8, data: &[u8]) {
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)));
        if let Some(dev) = dev {
            // Pad to exact HID feature length (64B) BEFORE computing trailing 4-byte BT CRC (seed 0x53)!
            let feat_len = dev.info().feature_len.max(64);
            let mut pkt = vec![0u8; feat_len];
            if data.first().copied() == Some(report_id) {
                let n = data.len().min(feat_len);
                pkt[..n].copy_from_slice(&data[..n]);
            } else {
                pkt[0] = report_id;
                let n = data.len().min(feat_len - 1);
                pkt[1..1 + n].copy_from_slice(&data[..n]);
            }
            dualsense_core::crc::fill_crc(dualsense_core::crc::SEED_BT_FEATURE_SET, &mut pkt);
            let _ = dev.set_feature(&pkt);
        }
    }

    fn handle_usb_output_report(&self, usb_0x02: &[u8]) {
        self.output_reports.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let touches_triggers = usb_0x02.len() > 1 && (usb_0x02[1] & 0x0C) != 0;

        let mut clear_spk = false;
        let mut sync_vol_now = false;
        let mut should_queue_usb = false;

        {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            // Always cache game trigger/lightbar/audio state even while BT is disconnected so
            // hot-switching USB cable <-> BT without restarting a game restores state immediately!
            if usb_0x02.len() > 22 {
                if (usb_0x02[1] & 0x04) != 0 {
                    g.last_game_r2_mode = usb_0x02[11];
                }
                if (usb_0x02[1] & 0x08) != 0 {
                    g.last_game_l2_mode = usb_0x02[22];
                }
            }
            if usb_0x02.len() > 37 && (usb_0x02[2] & 0x40) != 0 {
                g.last_game_trig_cap = (usb_0x02[37] >> 4) & 0x0F;
            }
            let audio_live = self.audio_stream_live_flag.load(Ordering::Relaxed);
            let sets_rgb = usb_0x02.len() >= 48 && (usb_0x02[2] & 0x04) != 0;
            let rgb = if sets_rgb {
                (usb_0x02[45], usb_0x02[46], usb_0x02[47])
            } else {
                (0, 0, 0)
            };
            let has_nonzero_rgb = sets_rgb && (rgb.0 | rgb.1 | rgb.2) != 0;
            let releases = usb_0x02.len() > 2 && (usb_0x02[2] & 0x08) != 0;
            let light_out =
                usb_0x02.len() > 42 && (usb_0x02[39] & 0x02) != 0 && usb_0x02[42] == 0x02;
            if has_nonzero_rgb {
                g.last_game_lightbar = Some(rgb);
                g.game_lightbar_active = true;
            } else if sets_rgb {
                if audio_live {
                    g.last_game_lightbar = Some((0, 0, 0));
                    g.game_lightbar_active = true;
                } else {
                    g.last_game_lightbar = None;
                    g.game_lightbar_active = false;
                }
            } else if releases || light_out {
                g.last_game_lightbar = None;
                g.game_lightbar_active = false;
            }
            let prev_mutes_spk = g.game_audio.mutes_internal_speaker();
            let prev_mutes_hp = g.game_audio.mutes_headphones();
            let prev_opus_allowed = self.bt_opus_allowed_flag.load(Ordering::Relaxed);
            let audio_touched = g.game_audio.apply_usb_0x02(usb_0x02);
            if audio_touched {
                g.sent_audio_vol_mute = None;
                let new_opus_allowed = self.refresh_opus_allowed_from_state(&g);
                if !new_opus_allowed && (prev_opus_allowed || g.active.is_some()) {
                    clear_spk = true;
                }
                let new_mutes_spk = g.game_audio.mutes_internal_speaker();
                let new_mutes_hp = g.game_audio.mutes_headphones();
                if g.active.is_some()
                    && (new_mutes_spk != prev_mutes_spk
                        || new_mutes_hp != prev_mutes_hp
                        || new_opus_allowed != prev_opus_allowed)
                {
                    sync_vol_now = true;
                }
            }
            if g.active.is_some() {
                let mut skip_dup = false;
                if let Some((ref prev, prev_len, ts)) = g.last_usb_output {
                    let elapsed = now.duration_since(ts);
                    if &prev[..prev_len] == usb_0x02 {
                        if touches_triggers {
                            if !g.trigger_state_dirty && elapsed < Duration::from_millis(35) {
                                skip_dup = true;
                            }
                        } else if elapsed < Duration::from_millis(250) {
                            skip_dup = true;
                        }
                    }
                }
                if !skip_dup {
                    let copy_len = usb_0x02.len().min(64);
                    let mut arr = [0u8; 64];
                    arr[..copy_len].copy_from_slice(&usb_0x02[..copy_len]);
                    g.last_usb_output = Some((arr, copy_len, now));
                    if touches_triggers {
                        g.trigger_state_dirty = false;
                    }
                    should_queue_usb = true;
                }
            }
        }

        if clear_spk {
            self.audio_pipe.clear_speaker();
        }
        if sync_vol_now {
            self.queue_speaker_volume_sync(
                self.host_vol_pct.load(Ordering::Relaxed),
                self.host_muted_flag.load(Ordering::Relaxed),
            );
        }
        if should_queue_usb {
            // Always coalesce into PendingStateTx so Weak BT never drops a final rumble-OFF or LED color!
            let (lock, cvar) = &*self.out_tx_queue;
            if let Ok(mut q) = lock.lock() {
                q.push_usb_0x02(usb_0x02);
                cvar.notify_one();
            }
        }
    }

    fn queue_speaker_volume_sync(&self, vol: u8, muted: bool) {
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            q.vol_sync = Some((vol, muted));
            cvar.notify_one();
        }
    }

    fn queue_bt_audio_control(&self, mic_enabled: bool) {
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            q.audio_ctrl = Some(mic_enabled);
            cvar.notify_one();
        }
    }

    /// Dedicated `THREAD_PRIORITY_HIGHEST` worker draining the 1-slot flag-merging state coalescer
    /// & async feature/volume/keepalive commands without blocking `urb_loop` or the 250 Hz input thread.
    fn bt_output_tx_loop(self: Arc<Self>) {
        set_current_thread_priority_highest();
        let (lock, cvar) = &*self.out_tx_queue;
        let mut last_non_trig_tx = Instant::now() - Duration::from_secs(1);

        while !self.stop.load(Ordering::Relaxed) {
            let weak_bt = self
                .shared
                .lock()
                .map(|g| g.settings.weak_bt_mode)
                .unwrap_or(false);

            let (
                usb_item,
                set_feat_item,
                vol_item,
                ctrl_item,
                spk_init,
                do_rearm_lb,
                do_keepalive,
                test_lb,
            ) = {
                let Ok(mut q) = lock.lock() else {
                    break;
                };
                let mut wait_dur = Duration::from_millis(100);
                while !self.stop.load(Ordering::Relaxed) {
                    let has_immediate = !q.set_features.is_empty()
                        || q.vol_sync.is_some()
                        || q.audio_ctrl.is_some()
                        || q.speaker_init
                        || q.rearm_lightbar_unlock
                        || q.keepalive
                        || q.test_lightbar.is_some();
                    let usb_ready = match q.usb_0x02 {
                        Some(ref buf) => {
                            let touches_trig = q.usb_0x02_touches_triggers;
                            let touches_vol = q.usb_0x02_len > 2
                                && ((buf[1] & 0xB0) != 0 || (buf[2] & 0x82) != 0);
                            if !weak_bt || touches_trig || touches_vol {
                                true
                            } else {
                                let elapsed = last_non_trig_tx.elapsed();
                                if elapsed >= Duration::from_millis(45) {
                                    true
                                } else {
                                    wait_dur = Duration::from_millis(45) - elapsed;
                                    false
                                }
                            }
                        }
                        None => false,
                    };
                    if has_immediate || usb_ready {
                        break;
                    }
                    q = match cvar.wait_timeout(q, wait_dur) {
                        Ok((g, _)) => g,
                        Err(_) => return,
                    };
                    wait_dur = Duration::from_millis(100);
                }
                if self.stop.load(Ordering::Relaxed) {
                    break;
                }
                // Only drain usb_0x02 if ready (or flush immediately if non-throttled)
                let drain_usb = match q.usb_0x02 {
                    Some(ref buf) => {
                        let touches_trig = q.usb_0x02_touches_triggers;
                        let touches_vol = q.usb_0x02_len > 2
                            && ((buf[1] & 0xB0) != 0 || (buf[2] & 0x82) != 0);
                        !weak_bt
                            || touches_trig
                            || touches_vol
                            || last_non_trig_tx.elapsed() >= Duration::from_millis(45)
                    }
                    None => false,
                };
                let usb = if drain_usb {
                    let b = q.usb_0x02.take();
                    let l = q.usb_0x02_len;
                    let t = q.usb_0x02_touches_triggers;
                    q.usb_0x02_len = 0;
                    q.usb_0x02_touches_triggers = false;
                    b.map(|buf| (buf, l, t))
                } else {
                    None
                };
                let sf = q.set_features.pop_front();
                let vol = q.vol_sync.take();
                let ctrl = q.audio_ctrl.take();
                let si = q.speaker_init;
                q.speaker_init = false;
                let rearm_lb = q.rearm_lightbar_unlock;
                q.rearm_lightbar_unlock = false;
                let ka = q.keepalive;
                q.keepalive = false;
                let tlb = q.test_lightbar.take();
                (usb, sf, vol, ctrl, si, rearm_lb, ka, tlb)
            };

            if let Some((rep_id, data)) = set_feat_item {
                self.send_usb_set_feature_now(rep_id, &data);
            }
            if let Some(mic_on) = ctrl_item {
                self.send_bt_audio_control(mic_on);
            }
            if spk_init {
                self.send_bt_speaker_init();
            }
            if do_rearm_lb {
                let dev = self
                    .shared
                    .lock()
                    .ok()
                    .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)));
                if let Some(dev) = dev {
                    let _ = self.send_bt_on_dev(&dev, weak_bt, None, |proto, out| {
                        let p = proto.build_bt_lightbar_unlock_0x31();
                        out[..p.len()].copy_from_slice(&p);
                        p.len()
                    });
                    thread::sleep(Duration::from_millis(35));
                    self.apply_lightbar_on_dev(&dev);
                }
            }
            if let Some((r, g_c, b, bright)) = test_lb {
                let led_b = match bright {
                    1 => LedBrightness::Medium,
                    2 => LedBrightness::Low,
                    _ => LedBrightness::High,
                };
                let cmd = OutputReportCommand {
                    update_lightbar: true,
                    lightbar_r: r,
                    lightbar_g: g_c,
                    lightbar_b: b,
                    update_player_leds: true,
                    led_brightness: led_b,
                    ..Default::default()
                };
                let _ = self.send_bt_fixed(weak_bt, |proto, out| {
                    let p = cmd.encode_bt(proto.next_seq());
                    out[..p.len()].copy_from_slice(&p);
                    p.len()
                });
            }
            // Drain usb_0x02 FIRST so trigger/LED updates aren't delayed behind volume syncs!
            if let Some((usb_buf, len, touches_trig)) = usb_item {
                let (opts, bat, hp_plugged, mic_muted_hw, game_audio) = {
                    let Ok(g) = self.shared.lock() else {
                        continue;
                    };
                    if g.active.is_none() {
                        continue;
                    }
                    (
                        g.settings.to_audio_options(),
                        g.battery_percent,
                        g.headphones_plugged,
                        g.last_input.mic_muted_hw,
                        g.game_audio,
                    )
                };
                let (audio_streaming, host_vol, host_muted) = self
                    .virtual_pad
                    .lock()
                    .ok()
                    .and_then(|vp| {
                        vp.as_ref().map(|h| {
                            let (v, m) = h.vds.speaker_volume_and_mute();
                            (h.vds.is_audio_streaming(), v, m)
                        })
                    })
                    .unwrap_or((false, 100, false));
                let real_haptics_signal =
                    self.audio_pipe.is_haptics_active(Duration::from_millis(500));
                let haptics_active = audio_streaming || real_haptics_signal;
                let spk_active = self.audio_pipe.is_speaker_active(Duration::from_millis(450));
                let force_mute_speaker = !opts.speaker_enabled
                    || host_muted
                    || host_vol == 0
                    || game_audio.mutes_internal_speaker()
                    || (opts.mute_amp_when_silent && !spk_active);
                let mute_headphones = host_muted
                    || host_vol == 0
                    || game_audio.mutes_headphones()
                    || (!opts.speaker_enabled && !hp_plugged);
                let slice = &usb_buf[..len.min(64)];
                let res = self.send_bt_fixed(weak_bt, |proto, out| {
                    let p = proto.build_bt_0x31_from_usb_guarded(
                        slice,
                        &opts,
                        bat,
                        haptics_active,
                        real_haptics_signal,
                        force_mute_speaker,
                        hp_plugged,
                        mic_muted_hw,
                        mute_headphones,
                    );
                    out[..p.len()].copy_from_slice(&p);
                    p.len()
                });
                if !touches_trig {
                    last_non_trig_tx = Instant::now();
                }
                if res.is_err() {
                    if let Ok(mut g) = self.shared.lock() {
                        g.last_usb_output = None;
                        g.trigger_state_dirty = true;
                    }
                }
            }
            if let Some((vol, muted)) = vol_item {
                self.sync_speaker_volume_to_bt(vol, muted);
            }
            if do_keepalive {
                self.send_bt_keepalive();
            }
        }
    }

    fn send_bt_audio_control(&self, mic_enabled: bool) {
        self.send_bt_audio_control_on_dev(None, mic_enabled);
    }

    fn send_bt_audio_control_on_dev(&self, dev: Option<&WinHidDevice>, mic_enabled: bool) {
        let weak_bt = self
            .shared
            .lock()
            .map(|g| g.settings.weak_bt_mode)
            .unwrap_or(false);
        let build = |proto: &mut BtProtocolState, out: &mut [u8; 547]| {
            let p = proto.build_audio_control(mic_enabled);
            out[..p.len()].copy_from_slice(&p);
            p.len()
        };
        let _ = match dev {
            Some(d) => self.send_bt_on_dev(d, weak_bt, None, build),
            None => self.send_bt_fixed(weak_bt, build),
        };
    }

    fn send_bt_speaker_init(&self) {
        self.send_bt_speaker_init_on_dev(None);
    }

    fn send_bt_speaker_init_on_dev(&self, dev: Option<&WinHidDevice>) {
        let weak_bt = self
            .shared
            .lock()
            .map(|g| g.settings.weak_bt_mode)
            .unwrap_or(false);
        let build = |proto: &mut BtProtocolState, out: &mut [u8; 547]| {
            let p = proto.build_bt_speaker_init_0x31();
            out[..p.len()].copy_from_slice(&p);
            p.len()
        };
        let _ = match dev {
            Some(d) => self.send_bt_on_dev(d, weak_bt, None, build),
            None => self.send_bt_fixed(weak_bt, build),
        };
    }

    fn send_bt_keepalive(&self) {
        let (ts, weak_bt) = {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            g.keepalive_ts = g.keepalive_ts.wrapping_add(1).max(1);
            (g.keepalive_ts, g.settings.weak_bt_mode)
        };
        let _ = self.send_bt_fixed(weak_bt, |proto, out| {
            let seq = proto.next_seq();
            let p = OutputReportCommand {
                host_timestamp: ts,
                ..Default::default()
            }
            .encode_bt(seq);
            out[..p.len()].copy_from_slice(&p);
            p.len()
        });
    }

    fn sync_speaker_volume_to_bt(&self, vol: u8, host_muted: bool) {
        self.sync_speaker_volume_to_bt_on_dev(None, vol, host_muted);
    }

    fn sync_speaker_volume_to_bt_on_dev(
        &self,
        dev: Option<&WinHidDevice>,
        vol: u8,
        host_muted: bool,
    ) {
        if self.test_audio_busy.load(Ordering::Relaxed) {
            return;
        }
        let spk_active = self.audio_pipe.is_speaker_active(Duration::from_millis(450));
        let (eff_spk_reg, eff_hp_reg, mute_spk, mic_muted, mute_hp, audio_off, include_vol, weak_bt) = {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            if dev.is_none() && g.active.is_none() {
                return;
            }
            let hp = g.headphones_plugged;
            let eff_spk_reg = if g.settings.speaker_enabled {
                g.game_audio.effective_speaker_reg(vol)
            } else {
                0
            };
            let eff_hp_reg = if g.settings.speaker_enabled || hp {
                g.game_audio.effective_headphone_reg(vol)
            } else {
                0
            };
            let mute_spk = host_muted
                || vol == 0
                || !g.settings.speaker_enabled
                || g.game_audio.mutes_internal_speaker()
                || (g.settings.mute_amp_when_silent && !spk_active);
            let mute_hp = host_muted
                || vol == 0
                || g.game_audio.mutes_headphones()
                || (!g.settings.speaker_enabled && !hp);
            let audio_off = g.game_audio.audio_off;
            let mic_muted = g.last_input.mic_muted_hw;
            let key = (eff_spk_reg, eff_hp_reg, mute_spk, mic_muted, mute_hp, audio_off, hp);
            let prev = g.sent_audio_vol_mute;
            if prev == Some(key) {
                return;
            }
            let include_vol = match prev {
                None => true,
                Some((ps, ph, _, _, _, _, php)) => ps != eff_spk_reg || ph != eff_hp_reg || php != hp,
            };
            g.sent_audio_vol_mute = Some(key);
            (
                eff_spk_reg,
                eff_hp_reg,
                mute_spk,
                mic_muted,
                mute_hp,
                audio_off,
                include_vol,
                g.settings.weak_bt_mode,
            )
        };
        let build = |proto: &mut BtProtocolState, out: &mut [u8; 547]| {
            let p = proto.build_bt_volume_regs_0x31(
                eff_spk_reg,
                eff_hp_reg,
                mute_spk,
                mic_muted,
                mute_hp,
                audio_off,
                include_vol,
            );
            out[..p.len()].copy_from_slice(&p);
            p.len()
        };
        let res = match dev {
            Some(d) => self.send_bt_on_dev(d, weak_bt, None, build),
            None => self.send_bt_fixed(weak_bt, build),
        };
        if res.is_err() {
            if let Ok(mut g) = self.shared.lock() {
                g.sent_audio_vol_mute = None;
            }
        }
    }

    /// Real-time 21.333 ms (`0x39`) / 10.667 ms (`0x36`/`0x32`) Bluetooth Audio & HD Haptics streamer.
    /// Features Condvar instant-wake, phase-locked `next_due` clock, calibrated PLL,
    /// zero-alloc `[u8; 547]` BT TX, never splits `0x36`+`0x32`, and piggybacks `0x02` state in `0x36`.
    fn bt_audio_streamer_loop(
        self: Arc<Self>,
        vds: Arc<VirtualDualSense>,
        stop: Arc<AtomicBool>,
    ) {
        let _rt_guard = RealtimeAudioGuard::enter();
        let wait_timer = HighResWaitTimer::new();

        const UNIT_NS: i64 = 32_000_000 / 3; // 10.6667 ms
        let mut next_due: Option<Instant> = None;
        let mut drift_adj_ns: i64 = 0;
        let mut last_double_mode = true;
        let mut idle_ticks: u32 = 0;
        let mut streaming_active = false;
        let mut was_spk_busy = false;

        while !stop.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            let (active_dev, opts, weak_bt, hp_plugged, bat_pct, mic_muted_hw, game_audio) = {
                let Ok(g) = self.shared.lock() else {
                    break;
                };
                (
                    g.active.as_ref().map(|a| Arc::clone(&a.dev)),
                    g.settings.to_audio_options(),
                    g.settings.weak_bt_mode,
                    g.headphones_plugged,
                    g.battery_percent,
                    g.last_input.mic_muted_hw,
                    g.game_audio,
                )
            };

            let Some(dev) = active_dev else {
                if streaming_active {
                    streaming_active = false;
                    was_spk_busy = false;
                    if let Ok(mut g) = self.shared.lock() {
                        g.bt_audio_tx_active = false;
                    }
                }
                next_due = None;
                drift_adj_ns = 0;
                idle_ticks = 0;
                thread::sleep(Duration::from_millis(25));
                continue;
            };

            let test_busy = self.test_audio_busy.load(Ordering::Relaxed);
            let stream_live = vds.is_audio_streaming() || test_busy;
            let (host_vol, host_muted) = vds.speaker_volume_and_mute();
            let spk_allowed = test_busy
                || Self::compute_opus_allowed(
                    opts.speaker_enabled,
                    host_vol,
                    host_muted,
                    hp_plugged,
                    game_audio,
                );
            if !spk_allowed && (was_spk_busy || self.audio_pipe.opus_frames_ready() > 0) {
                self.audio_pipe.clear_speaker();
            }
            let mute_silent = opts.mute_amp_when_silent && !test_busy;

            // Low-CPU idle wait when not actively streaming or warming coils
            if !streaming_active && !opts.mic_duplex_enabled {
                if !stream_live {
                    self.audio_pipe.trim_haptics_to(0);
                    next_due = None;
                    drift_adj_ns = 0;
                    idle_ticks = 0;
                    was_spk_busy = false;
                    let _ = self
                        .audio_pipe
                        .wait_for_audio_activity(spk_allowed, Duration::from_millis(20));
                    continue;
                }
                if spk_allowed {
                    let _ = self.audio_pipe.drain_speaker_encoder(mute_silent);
                }
                let (_, opus_ready, _, spk_recent) = self.audio_pipe.speaker_snapshot();
                let hap_sig = self.audio_pipe.is_haptics_active(Duration::from_millis(250));
                if !hap_sig && !(spk_allowed && (opus_ready > 0 || spk_recent)) {
                    // Trim stale silent PCM to 0 and reset `primed` so new impacts start at minimal latency
                    self.audio_pipe.trim_haptics_to(0);
                    next_due = None;
                    drift_adj_ns = 0;
                    idle_ticks = 0;
                    was_spk_busy = false;
                    let _ = self
                        .audio_pipe
                        .wait_for_audio_activity(spk_allowed, Duration::from_millis(20));
                    continue;
                }
            }

            let double_mode = opts.double_frame_0x39;
            if double_mode != last_double_mode {
                next_due = None;
                drift_adj_ns = 0;
                last_double_mode = double_mode;
            }
            let base_units: u32 = if double_mode { 2 } else { 1 };
            let period = Duration::from_nanos((base_units as i64 * UNIT_NS) as u64);

            let mut due = next_due.unwrap_or_else(Instant::now);
            let now = Instant::now();
            if now > due + period + (period / 2) {
                if let Ok(mut g) = self.shared.try_lock() {
                    g.telemetry.record_audio_stall();
                }
                due = now;
                drift_adj_ns = 0;
            } else if due > now {
                // Encode queued speaker audio BEFORE sleeping out the tick window so urb_loop never stalls
                if spk_allowed {
                    let _ = self.audio_pipe.drain_speaker_encoder(mute_silent);
                }
                let wait_us = due.saturating_duration_since(Instant::now()).as_micros() as u64;
                if wait_us > 1_000 {
                    wait_timer.sleep_us(wait_us - 450);
                }
                while Instant::now() < due {
                    std::hint::spin_loop();
                }
            }

            let prime_target = if double_mode { 80 } else { 52 };
            if stream_live {
                let wait_samples = if self.audio_pipe.is_haptics_primed() {
                    if double_mode { 64 } else { 32 }
                } else {
                    prime_target
                };
                if self.audio_pipe.haptic_samples_3khz_ready() < wait_samples {
                    let _ = self
                        .audio_pipe
                        .wait_haptic_ready(wait_samples, Duration::from_millis(2));
                }
            }
            if spk_allowed {
                let _ = self.audio_pipe.drain_speaker_encoder(mute_silent);
            }

            let (mut opus_has, opus_ready, opus_primed, spk_active_recent) =
                self.audio_pipe.speaker_snapshot();
            opus_has &= spk_allowed;

            // Choose frame count BEFORE popping haptics so double_mode keeps a 1-frame Opus jitter
            // cushion instead of oscillating down to 0 frames and emitting 21.33 ms 0x32 audio holes.
            let desired_frames = if double_mode && !(opus_has && opus_primed && opus_ready == 1) {
                2
            } else {
                1
            };

            let mut hap_pop = self.audio_pipe.pop_haptic_frames_if_ready(
                desired_frames,
                prime_target,
                opts.haptics_gain,
                opts.footstep_boost,
                false,
            );
            // Only fall back to 1 frame if ring is ALREADY primed (true beat-phase boundary, never initial underfill!)
            if hap_pop.is_none() && desired_frames == 2 && self.audio_pipe.is_haptics_primed() {
                hap_pop = self.audio_pipe.pop_haptic_frames_if_ready(
                    1,
                    prime_target,
                    opts.haptics_gain,
                    opts.footstep_boost,
                    false,
                );
            }

            let (hap_a, hap_b, actual_frames, has_hap_sig) = match hap_pop {
                Some((buf, len, sig)) if len >= 128 => {
                    let mut a = [0i8; 64];
                    let mut b = [0i8; 64];
                    a.copy_from_slice(&buf[0..64]);
                    b.copy_from_slice(&buf[64..128]);
                    (a, b, 2usize, sig)
                }
                Some((buf, len, sig)) if len >= 64 => {
                    let mut a = [0i8; 64];
                    a.copy_from_slice(&buf[0..64]);
                    (a, [0i8; 64], 1usize, sig)
                }
                _ => {
                    if stream_live && self.audio_pipe.haptic_samples_3khz_ready() > 0 {
                        // Block on condvar until initial `prime_target` arrives instead of timer polling
                        let _ = self
                            .audio_pipe
                            .wait_haptic_ready(prime_target, Duration::from_millis(15));
                        next_due = None;
                        continue;
                    }
                    ([0i8; 64], [0i8; 64], desired_frames, false)
                }
            };

            // Calibrated USB-vs-BT clock PLL anchored at POST-POP cushion with deadband wider than 10 ms URB sawtooth
            let post_pop_target = prime_target.saturating_sub(if double_mode { 64 } else { 32 });
            if stream_live && streaming_active {
                let avail_3k = self.audio_pipe.haptic_samples_3khz_ready();
                if avail_3k == 0 {
                    drift_adj_ns = drift_adj_ns.max(0);
                } else if avail_3k > post_pop_target + 20 {
                    drift_adj_ns = (drift_adj_ns - 40_000).clamp(-200_000, 200_000);
                } else if avail_3k < post_pop_target.saturating_sub(12) {
                    drift_adj_ns = (drift_adj_ns + 40_000).clamp(-200_000, 200_000);
                } else {
                    drift_adj_ns = (drift_adj_ns * 3) / 4;
                }
            } else {
                drift_adj_ns = 0;
            }

            let spk_busy = spk_allowed && spk_active_recent;
            let opus_tail_active = opus_has && (opus_ready > 0 || spk_active_recent);
            let has_activity = has_hap_sig || spk_busy || opus_tail_active || opts.mic_duplex_enabled;

            if !has_activity {
                idle_ticks += 1;
                let idle_limit = if weak_bt {
                    if actual_frames >= 2 { 22 } else { 44 }
                } else if vds.is_audio_streaming() {
                    if actual_frames >= 2 { 95 } else { 190 }
                } else if actual_frames >= 2 {
                    20
                } else {
                    40
                };
                if idle_ticks > idle_limit {
                    if streaming_active {
                        streaming_active = false;
                        was_spk_busy = false;
                        self.audio_pipe.trim_haptics_to(0);
                        let zero_hap = [0i8; 64];
                        let eff = if double_mode {
                            opts.bt_buffer_length.max(48)
                        } else {
                            opts.bt_buffer_length
                        };
                        let _ = self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                            let p = proto.build_bt_0x32_haptics(
                                eff,
                                opts.mic_duplex_enabled,
                                &zero_hap,
                            );
                            out[..p.len()].copy_from_slice(&p);
                            p.len()
                        });
                        if let Ok(mut g) = self.shared.lock() {
                            g.bt_audio_tx_active = false;
                        }
                    }
                    next_due = None;
                    drift_adj_ns = 0;
                    continue;
                }
            } else {
                idle_ticks = 0;
            }

            if !streaming_active {
                streaming_active = true;
                if let Ok(mut g) = self.shared.lock() {
                    g.bt_audio_tx_active = true;
                }
            }
            // Queue volume/mute transition async so timed audio TX never stalls behind a separate 0x31 write
            if spk_busy != was_spk_busy {
                let (vol, muted) = vds.speaker_volume_and_mute();
                self.queue_speaker_volume_sync(vol, muted);
            }
            was_spk_busy = spk_busy;

            let emit_double = actual_frames >= 2;
            let opus_frames = if opus_has {
                self.audio_pipe
                    .take_opus_frames(if emit_double { 2 } else { 1 })
            } else {
                None
            };

            let units = if emit_double { 2i64 } else { 1i64 };
            let step_ns = units * (UNIT_NS + drift_adj_ns);
            next_due = Some(due + Duration::from_nanos(step_ns.max(2_000_000) as u64));

            // Derive buffer length from user's configured mode so 1-frame fallback never shrinks VCM cushion
            let eff_buf_len = if double_mode {
                opts.bt_buffer_length.max(48)
            } else {
                opts.bt_buffer_length
            };

            let mut piggy_usb_used = false;
            let real_hap_sig =
                has_hap_sig || self.audio_pipe.is_haptics_active(Duration::from_millis(500));
            let write_res = if emit_double {
                let mut hap_128 = [0i8; 128];
                hap_128[0..64].copy_from_slice(&hap_a);
                hap_128[64..128].copy_from_slice(&hap_b);

                match opus_frames {
                    Some((buf, 400)) => {
                        let opus_400: &[u8; 400] = (&buf[..400]).try_into().unwrap();
                        self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                            let p = proto.build_bt_0x39(
                                eff_buf_len,
                                hp_plugged,
                                opts.mic_duplex_enabled,
                                &hap_128,
                                opus_400,
                            );
                            out[..p.len()].copy_from_slice(&p);
                            p.len()
                        })
                    }
                    _ => self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                        let p = proto.build_bt_0x32_haptics(
                            eff_buf_len,
                            opts.mic_duplex_enabled,
                            &hap_128,
                        );
                        out[..p.len()].copy_from_slice(&p);
                        p.len()
                    }),
                }
            } else if let Some((buf, 200)) = opus_frames {
                let opus_200: &[u8; 200] = (&buf[..200]).try_into().unwrap();
                // Opportunistically piggyback pending 0x02 state inside 0x36 (no extra BT packet!)
                let piggy_usb = self.out_tx_queue.0.try_lock().ok().and_then(|mut q| {
                    let b = q.usb_0x02.take();
                    let l = q.usb_0x02_len;
                    if b.is_some() {
                        q.usb_0x02_len = 0;
                        q.usb_0x02_touches_triggers = false;
                    }
                    b.map(|arr| (arr, l))
                });
                if let Some((usb_buf, ulen)) = piggy_usb {
                    piggy_usb_used = true;
                    let (host_vol, host_muted) = vds.speaker_volume_and_mute();
                    let force_mute_speaker = !opts.speaker_enabled
                        || host_muted
                        || host_vol == 0
                        || game_audio.mutes_internal_speaker()
                        || (opts.mute_amp_when_silent && !spk_busy);
                    let mute_hp = host_muted
                        || host_vol == 0
                        || game_audio.mutes_headphones()
                        || (!opts.speaker_enabled && !hp_plugged);
                    self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                        let p = proto.build_bt_0x36_embedded_usb_state_full(
                            &usb_buf[..ulen.min(64)],
                            &opts,
                            bat_pct,
                            hp_plugged,
                            force_mute_speaker,
                            mic_muted_hw,
                            mute_hp,
                            eff_buf_len,
                            real_hap_sig,
                            &hap_a,
                            Some(opus_200),
                        );
                        out[..p.len()].copy_from_slice(&p);
                        p.len()
                    })
                } else {
                    self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                        let p = proto.build_bt_0x36(
                            eff_buf_len,
                            hp_plugged,
                            opts.mic_duplex_enabled,
                            &hap_a,
                            opus_200,
                        );
                        out[..p.len()].copy_from_slice(&p);
                        p.len()
                    })
                }
            } else {
                self.send_bt_on_dev(&dev, weak_bt, Some(&wait_timer), |proto, out| {
                    let p = proto.build_bt_0x32_haptics(
                        eff_buf_len,
                        opts.mic_duplex_enabled,
                        &hap_a,
                    );
                    out[..p.len()].copy_from_slice(&p);
                    p.len()
                })
            };

            if write_res.is_ok() {
                self.bt_audio_packets.fetch_add(1, Ordering::Relaxed);
            } else if piggy_usb_used {
                if let Ok(mut g) = self.shared.lock() {
                    g.last_usb_output = None;
                    g.trigger_state_dirty = true;
                }
            }
        }
    }

    /// Returns the most recently parsed live DualSense input snapshot (for the 2D Hardware Test tab).
    #[allow(dead_code)]
    pub fn live_input(&self) -> DualSenseInput {
        self.shared
            .lock()
            .map(|g| g.last_input)
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    fn send_test_usb_output(&self, usb_0x02: &[u8]) -> Result<(), String> {
        let (opts, bat, hp, mic_muted, weak_bt) = {
            let Ok(g) = self.shared.lock() else {
                return Err("Internal bridge lock error".into());
            };
            if g.active.is_none() {
                return Err("Connect a Bluetooth DualSense first.".into());
            }
            (
                g.settings.to_audio_options(),
                g.battery_percent,
                g.headphones_plugged,
                g.last_input.mic_muted_hw,
                g.settings.weak_bt_mode,
            )
        };
        self.send_bt_fixed(weak_bt, |proto, out| {
            let p = proto.build_bt_0x31_from_usb_guarded(
                usb_0x02,
                &opts,
                bat,
                false,
                false,
                !opts.speaker_enabled,
                hp,
                mic_muted,
                !opts.speaker_enabled && !hp,
            );
            out[..p.len()].copy_from_slice(&p);
            p.len()
        })
        .map(|_| ())
    }

    #[allow(dead_code)]
    pub fn test_apply_triggers(&self, l2: TriggerPreset, r2: TriggerPreset) -> Result<(), String> {
        if !self.is_bt_connected() {
            let msg = "Connect a Bluetooth DualSense first.";
            self.push_log(format!("Hardware Test: {msg}"));
            return Err(msg.into());
        }
        let cmd = OutputReportCommand {
            update_l2_trigger: true,
            l2_trigger: l2.to_effect(),
            update_r2_trigger: true,
            r2_trigger: r2.to_effect(),
            ..Default::default()
        };
        let usb = cmd.encode_usb();
        if let Ok(mut g) = self.shared.lock() {
            g.last_usb_output = None;
            g.trigger_state_dirty = true;
        }
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            q.push_usb_0x02(&usb[..48]);
            cvar.notify_one();
        }
        self.push_log(format!(
            "Hardware Test: Triggers applied (L2={}, R2={})",
            l2.label(),
            r2.label()
        ));
        Ok(())
    }

    #[inline]
    fn resolve_active_lightbar_rgb(
        mode: LightbarMode,
        idle_mode: IdleLightbarMode,
        bat: u8,
        game_active: bool,
        cached_game_rgb: Option<(u8, u8, u8)>,
    ) -> (u8, u8, u8) {
        match mode {
            LightbarMode::StaticRgb(r, g, b) => (r, g, b),
            LightbarMode::BatteryGradient => battery_gradient_rgb(bat),
            LightbarMode::GameNative => {
                if game_active {
                    cached_game_rgb
                        .filter(|&(r, g, b)| (r | g | b) != 0)
                        .unwrap_or_else(|| idle_mode.resolve_rgb(bat))
                } else {
                    idle_mode.resolve_rgb(bat)
                }
            }
        }
    }

    #[allow(dead_code)]
    fn apply_lightbar_on_dev(&self, dev: &WinHidDevice) {
        let (mode, idle_mode, bright, bat, game_active, cached_game_rgb, weak_bt) = {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            g.last_usb_output = None;
            (
                g.settings.lightbar_mode,
                g.settings.idle_lightbar_mode,
                g.settings.led_brightness,
                g.battery_percent,
                g.game_lightbar_active,
                g.last_game_lightbar,
                g.settings.weak_bt_mode,
            )
        };
        let (r, g, b) = Self::resolve_active_lightbar_rgb(
            mode,
            idle_mode,
            bat,
            game_active,
            cached_game_rgb,
        );
        let led_b = match bright {
            1 => LedBrightness::Medium,
            2 => LedBrightness::Low,
            _ => LedBrightness::High,
        };
        let cmd = OutputReportCommand {
            update_lightbar: true,
            lightbar_r: r,
            lightbar_g: g,
            lightbar_b: b,
            update_player_leds: true,
            led_brightness: led_b,
            ..Default::default()
        };
        let _ = self.send_bt_on_dev(dev, weak_bt, None, |proto, out| {
            let p = cmd.encode_bt(proto.next_seq());
            out[..p.len()].copy_from_slice(&p);
            p.len()
        });
    }

    #[allow(dead_code)]
    pub fn apply_current_lightbar(&self) {
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)));
        if let Some(dev) = dev {
            self.apply_lightbar_on_dev(&dev);
        }
    }

    #[allow(dead_code)]
    fn apply_current_lightbar_async(&self) {
        // Queue only needs non-blocking UI update when lightbar/brightness/idle state changes
        let Some((r, g, b, led_b)) = (|| {
            let mut g = self.shared.lock().ok()?;
            if g.active.is_none() {
                return None;
            }
            g.last_usb_output = None;
            let rgb = Self::resolve_active_lightbar_rgb(
                g.settings.lightbar_mode,
                g.settings.idle_lightbar_mode,
                g.battery_percent,
                g.game_lightbar_active,
                g.last_game_lightbar,
            );
            let lb = match g.settings.led_brightness {
                1 => LedBrightness::Medium,
                2 => LedBrightness::Low,
                _ => LedBrightness::High,
            };
            Some((rgb.0, rgb.1, rgb.2, lb))
        })() else {
            return;
        };
        let cmd = OutputReportCommand {
            update_lightbar: true,
            lightbar_r: r,
            lightbar_g: g,
            lightbar_b: b,
            update_player_leds: true,
            led_brightness: led_b,
            ..Default::default()
        };
        let usb = cmd.encode_usb();
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            q.push_usb_0x02(&usb[..48]);
            cvar.notify_one();
        }
    }

    #[allow(dead_code)]
    pub fn test_cycle_lightbar(&self) -> Result<(u8, u8, u8), String> {
        if !self.is_bt_connected() {
            let msg = "Connect a Bluetooth DualSense first.";
            self.push_log(format!("Hardware Test: {msg}"));
            return Err(msg.into());
        }
        const COLORS: [(u8, u8, u8, &str); 5] = [
            (
                PLAYSTATION_BLUE_RGB.0,
                PLAYSTATION_BLUE_RGB.1,
                PLAYSTATION_BLUE_RGB.2,
                "PlayStation Blue",
            ),
            (255, 160, 0, "BB Amber"),
            (255, 25, 35, "Crimson"),
            (20, 230, 110, "Chiral Emerald"),
            (220, 230, 255, "Clean White"),
        ];
        let idx = (self.test_lightbar_idx.fetch_add(1, Ordering::Relaxed) as usize) % COLORS.len();
        let (r, g, b, label) = COLORS[idx];
        let bright = self
            .shared
            .lock()
            .ok()
            .map(|mut st| {
                st.last_usb_output = None;
                st.settings.led_brightness
            })
            .unwrap_or(0);
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            q.test_lightbar = Some((r, g, b, bright));
            cvar.notify_one();
        }
        self.push_log(format!(
            "Hardware Test: Lightbar -> {label} (#{r:02X}{g:02X}{b:02X})"
        ));
        Ok((r, g, b))
    }

    #[allow(dead_code)]
    pub fn configure_dualsense_audio(&self, hwnd_raw: usize) -> Result<String, String> {
        let res = crate::win_audio::configure_dualsense_audio_with_uac(hwnd_raw);
        match &res {
            Ok(msg) => self.push_log(format!("4-ch Audio Setup: {msg}")),
            Err(e) => self.push_log(format!("4-ch Audio Setup: {e}")),
        }
        res
    }

    #[allow(dead_code)]
    pub fn test_play_sound(self: &Arc<Self>, kind: TestSoundKind) -> Result<(), String> {
        if !self.is_bt_connected() {
            let msg = "Connect a Bluetooth DualSense first.";
            self.push_log(format!("Hardware Test: {msg}"));
            return Err(msg.into());
        }

        if kind == TestSoundKind::ClassicRumble {
            let mgr = Arc::clone(self);
            thread::Builder::new()
                .name("ds-test-rumble".into())
                .spawn(move || {
                    let on = OutputReportCommand {
                        update_rumble: true,
                        use_rumble_v2: true,
                        motor_left: 190,
                        motor_right: 150,
                        ..Default::default()
                    };
                    let _ = mgr.send_test_usb_output(&on.encode_usb());
                    thread::sleep(Duration::from_millis(360));
                    let off = OutputReportCommand {
                        update_rumble: true,
                        use_rumble_v2: true,
                        motor_left: 0,
                        motor_right: 0,
                        ..Default::default()
                    };
                    let _ = mgr.send_test_usb_output(&off.encode_usb());
                })
                .ok();
            self.push_log("Hardware Test: Classic Rumble pulse (360 ms)".into());
            return Ok(());
        }

        if self
            .test_audio_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(());
        }

        let has_opus = self.audio_pipe.has_opus_encoder();
        match kind {
            TestSoundKind::SpeakerChime if !has_opus => {
                self.push_log(
                    "Hardware Test: Playing chime haptics (opus.dll missing for BT speaker sound)"
                        .into(),
                );
            }
            TestSoundKind::SpeakerChime => {
                self.push_log("Hardware Test: Playing stereo BT Speaker / 3.5mm chime + click".into());
            }
            TestSoundKind::HapticsSweep => {
                self.push_log("Hardware Test: Playing HD Haptics L -> R -> Stereo sweep".into());
            }
            TestSoundKind::FootstepRain => {
                self.push_log("Hardware Test: Playing tactile footsteps & texture pulse".into());
            }
            TestSoundKind::ClassicRumble => unreachable!(),
        }

        let mgr = Arc::clone(self);
        let busy = Arc::clone(&self.test_audio_busy);
        if let Err(e) = thread::Builder::new()
            .name("ds-test-audio".into())
            .spawn(move || {
                let want_spk = kind != TestSoundKind::HapticsSweep;
                let (mic_muted, hp, weak_bt) = mgr
                    .shared
                    .lock()
                    .ok()
                    .map(|g| {
                        (
                            g.last_input.mic_muted_hw,
                            g.headphones_plugged,
                            g.settings.weak_bt_mode,
                        )
                    })
                    .unwrap_or((false, false, false));
                if want_spk {
                    mgr.send_bt_speaker_init();
                    let _ = mgr.send_bt_fixed(weak_bt, |proto, out| {
                        let p = proto.build_bt_volume_0x31_full(78, false, mic_muted, false, true);
                        out[..p.len()].copy_from_slice(&p);
                        p.len()
                    });
                    if let Ok(mut g) = mgr.shared.lock() {
                        let test_spk_reg = (61 + ((78u16 * 39) / 100)) as u8;
                        let test_hp_reg = ((78u16 * 127) / 100) as u8;
                        g.sent_audio_vol_mute =
                            Some((test_spk_reg, test_hp_reg, false, mic_muted, false, false, hp));
                    }
                }

                const SR: f32 = 48_000.0;
                const CHUNK_FRAMES: usize = 512;
                let total_chunks: usize = match kind {
                    TestSoundKind::SpeakerChime => 70,
                    TestSoundKind::HapticsSweep => 86,
                    TestSoundKind::FootstepRain => 94,
                    TestSoundKind::ClassicRumble => 0,
                };

                let mut phase_spk = 0.0f32;
                let mut phase_hap_l = 0.0f32;
                let mut phase_hap_r = 0.0f32;
                let mut lcg: u32 = 0x1234_5678;
                let wait_timer = HighResWaitTimer::new();
                let start = Instant::now();

                // 25 silent tail chunks (~266 ms) flush all speaker/haptic buffers cleanly before mute
                for chunk_idx in 0..(total_chunks + 25) {
                    if mgr.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut bytes = Vec::with_capacity(CHUNK_FRAMES * 8);
                    let is_tail = chunk_idx >= total_chunks;
                    for i in 0..CHUNK_FRAMES {
                        let sample_idx = chunk_idx * CHUNK_FRAMES + i;
                        let t = sample_idx as f32 / SR;

                        let (spk_l, spk_r, hap_l, hap_r) = if is_tail {
                            (0.0, 0.0, 0.0, 0.0)
                        } else {
                            match kind {
                                TestSoundKind::SpeakerChime => {
                                    let (freq, note_t, pan_l, pan_r) = if t < 0.22 {
                                        (440.0, t, 1.0, 0.30)
                                    } else if t < 0.44 {
                                        (659.25, t - 0.22, 0.30, 1.0)
                                    } else {
                                        (880.0, t - 0.44, 0.85, 0.85)
                                    };
                                    let env = (note_t * 80.0).min(1.0) * (-note_t * 9.0).exp();
                                    phase_spk += 2.0 * std::f32::consts::PI * freq / SR;
                                    let tone =
                                        (phase_spk.sin() + 0.18 * (phase_spk * 2.0).sin()) * env * 0.45;
                                    let tap_env = (-note_t * 42.0).exp();
                                    phase_hap_l += 2.0 * std::f32::consts::PI * 145.0 / SR;
                                    let tap = phase_hap_l.sin() * tap_env * 0.50;
                                    (tone * pan_l, tone * pan_r, tap * pan_l, tap * pan_r)
                                }
                                TestSoundKind::HapticsSweep => {
                                    if t < 0.35 {
                                        let p = t / 0.35;
                                        let f = 60.0 + p * 150.0;
                                        let env = (p * 12.0).min(1.0) * ((1.0 - p) * 12.0).min(1.0);
                                        phase_hap_l += 2.0 * std::f32::consts::PI * f / SR;
                                        let v = phase_hap_l.sin() * env * 0.88;
                                        (0.0, 0.0, v, 0.0)
                                    } else if t < 0.70 {
                                        let p = (t - 0.35) / 0.35;
                                        let f = 60.0 + p * 150.0;
                                        let env = (p * 12.0).min(1.0) * ((1.0 - p) * 12.0).min(1.0);
                                        phase_hap_r += 2.0 * std::f32::consts::PI * f / SR;
                                        let v = phase_hap_r.sin() * env * 0.88;
                                        (0.0, 0.0, 0.0, v)
                                    } else {
                                        let p = (t - 0.70) / 0.22;
                                        let env = (-p * 6.5).exp();
                                        phase_hap_l += 2.0 * std::f32::consts::PI * 95.0 / SR;
                                        let v = phase_hap_l.sin() * env * 0.92;
                                        (0.0, 0.0, v, v)
                                    }
                                }
                                TestSoundKind::FootstepRain => {
                                    lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
                                    let noise = ((lcg >> 16) as f32 / 32768.0) - 1.0;
                                    let step_idx = (t / 0.24) as usize;
                                    let step_t = t - (step_idx as f32 * 0.24);
                                    let left_side = step_idx % 2 == 0;
                                    let thud_env = (step_t * 200.0).min(1.0) * (-step_t * 20.0).exp();
                                    let grit_env = (-step_t * 14.0).exp();
                                    phase_hap_l += 2.0 * std::f32::consts::PI * 88.0 / SR;
                                    phase_spk += 2.0 * std::f32::consts::PI * 320.0 / SR;
                                    let step_h =
                                        (phase_hap_l.sin() * 0.78 * thud_env + noise * 0.28 * grit_env)
                                            * 0.92;
                                    let step_s =
                                        phase_spk.sin() * 0.20 * thud_env + noise * 0.14 * grit_env;
                                    let (hl, hr) = if left_side {
                                        (step_h, step_h * 0.20)
                                    } else {
                                        (step_h * 0.20, step_h)
                                    };
                                    (step_s, step_s, hl, hr)
                                }
                                TestSoundKind::ClassicRumble => (0.0, 0.0, 0.0, 0.0),
                            }
                        };

                        let to_i16 = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0) as i16;
                        bytes.extend_from_slice(&to_i16(spk_l).to_le_bytes());
                        bytes.extend_from_slice(&to_i16(spk_r).to_le_bytes());
                        bytes.extend_from_slice(&to_i16(hap_l).to_le_bytes());
                        bytes.extend_from_slice(&to_i16(hap_r).to_le_bytes());
                    }

                    mgr.audio_pipe
                        .push_usb_4ch_pcm_ex(&bytes, want_spk, false);
                    let target = Duration::from_micros(((chunk_idx + 1) as u64 * 32_000) / 3);
                    if let Some(rem) = target.checked_sub(start.elapsed()) {
                        let rem_us = rem.as_micros() as u64;
                        if rem_us > 1_000 {
                            wait_timer.sleep_us(rem_us - 400);
                        }
                        while start.elapsed() < target {
                            std::hint::spin_loop();
                        }
                    }
                }
                if let Ok(mut g) = mgr.shared.lock() {
                    g.sent_audio_vol_mute = None;
                }
                busy.store(false, Ordering::SeqCst);
                let vol_mute = mgr
                    .virtual_pad
                    .lock()
                    .ok()
                    .and_then(|vp| vp.as_ref().map(|h| h.vds.speaker_volume_and_mute()));
                if let Some((vol, muted)) = vol_mute {
                    mgr.queue_speaker_volume_sync(vol, muted);
                }
            })
        {
            self.test_audio_busy.store(false, Ordering::SeqCst);
            return Err(format!("Failed to start test audio thread: {e}"));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_trigger_presets_and_button_formatter() {
        for idx in 0..=7 {
            let preset = TriggerPreset::from_index(idx);
            let encoded = preset.to_effect().encode();
            assert_ne!(encoded[0], 0);
            assert!(!preset.label().is_empty());
        }

        let mut inp = DualSenseInput::default();
        assert_eq!(format_pressed_buttons(&inp), "None");
        inp.dpad = 0; // Up
        inp.buttons = (1 << 1) | (1 << 5) | (1 << 12); // Cross + R1 + PS
        inp.touch[0].active = true;
        inp.touch[0].x = 960;
        inp.touch[0].y = 540;
        let text = format_pressed_buttons(&inp);
        assert!(text.contains("D-Up"));
        assert!(text.contains("Cross"));
        assert!(text.contains("R1"));
        assert!(text.contains("PS"));
        assert!(text.contains("Touch1(960,540)"));
    }

    #[test]
    fn test_state_coalescer_preserves_distinct_flags() {
        let mut q = PendingStateTx::new();
        let mut trig_pkt = [0u8; 48];
        trig_pkt[0] = 0x02;
        trig_pkt[1] = 0x04; // R2 trigger
        trig_pkt[11] = 0x25; // Weapon opcode
        trig_pkt[12] = 0x90;
        q.push_usb_0x02(&trig_pkt);

        let mut led_pkt = [0u8; 48];
        led_pkt[0] = 0x02;
        led_pkt[2] = 0x04; // Lightbar RGB only
        led_pkt[45] = 0x10;
        led_pkt[46] = 0x80;
        led_pkt[47] = 0xFF;
        q.push_usb_0x02(&led_pkt);

        let merged = q.usb_0x02.unwrap();
        assert_eq!(merged[1] & 0x04, 0x04); // R2 trigger preserved!
        assert_eq!(merged[11], 0x25);
        assert_eq!(merged[2] & 0x04, 0x04); // Lightbar merged!
        assert_eq!(merged[47], 0xFF);
        assert!(q.usb_0x02_touches_triggers);

        // Edge bytes 48..64 and LPF byte 40 + Lightbar superseding release_leds
        let mut rel_pkt = [0u8; 64];
        rel_pkt[0] = 0x02;
        rel_pkt[2] = 0x08 | 0x20; // release_leds + AllowHapticLowPassFilter
        rel_pkt[40] = 0x01;
        rel_pkt[63] = 0xA5;
        q.push_usb_0x02(&rel_pkt);
        let merged2 = q.usb_0x02.unwrap();
        assert_eq!(merged2[2] & 0x08, 0x08);
        assert_eq!(merged2[2] & 0x20, 0x20);
        assert_eq!(merged2[40], 0x01);
        assert_eq!(merged2[63], 0xA5);

        let mut new_rgb = [0u8; 48];
        new_rgb[0] = 0x02;
        new_rgb[2] = 0x04;
        new_rgb[45] = 0x22;
        q.push_usb_0x02(&new_rgb);
        let merged3 = q.usb_0x02.unwrap();
        assert_eq!(merged3[2] & 0x08, 0); // release_leds cleared!
        assert_eq!(merged3[45], 0x22);
        assert_eq!(merged3[63], 0xA5); // zero tail in short/empty packet did not clobber Edge byte 63

        // Stale LightOut/LightOn must be cleared when fresh RGB arrives, and pure LightOut clears stale RGB
        let mut q2 = PendingStateTx::new();
        let mut lo_pkt = [0u8; 48];
        lo_pkt[0] = 0x02;
        lo_pkt[39] = 0x02; // AllowLightbarSetup
        lo_pkt[42] = 0x02; // LightOut
        q2.push_usb_0x02(&lo_pkt);
        q2.push_usb_0x02(&new_rgb);
        let m_after_rgb = q2.usb_0x02.unwrap();
        assert_eq!(m_after_rgb[2] & 0x04, 0x04);
        assert_eq!(m_after_rgb[39] & 0x02, 0);
        assert_eq!(m_after_rgb[42], 0);
        assert_eq!(m_after_rgb[45], 0x22);

        q2.push_usb_0x02(&lo_pkt);
        let m_after_lo = q2.usb_0x02.unwrap();
        assert_eq!(m_after_lo[2] & 0x04, 0);
        assert_eq!(m_after_lo[39] & 0x02, 0x02);
        assert_eq!(m_after_lo[42], 0x02);
    }

    #[test]
    fn test_lightbar_cached_while_disconnected_and_kept_across_bt_cleanup() {
        let mgr = BridgeManager::new(BridgeSettings::default());
        let mut game_pkt = [0u8; 48];
        game_pkt[0] = 0x02;
        game_pkt[2] = 0x04;
        game_pkt[39] = 0x02; // co-set LightOut must not prevent caching non-zero RGB
        game_pkt[42] = 0x02;
        game_pkt[45] = 10;
        game_pkt[46] = 200;
        game_pkt[47] = 90;

        // Even while BT is disconnected (active.is_none()), game RGB is cached for reconnect.
        mgr.handle_usb_output_report(&game_pkt);
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.last_game_lightbar, Some((10, 200, 90)));
            assert!(g.game_lightbar_active);
        }

        // Cleanup on BT disconnect keeps game lightbar intact while Virtual USB pad stays attached.
        mgr.cleanup_bt_session(None);
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.last_game_lightbar, Some((10, 200, 90)));
            assert!(g.game_lightbar_active);
        }
    }

    #[test]
    fn test_game_audio_state_tracks_volume_mute_and_output_path() {
        let mgr = BridgeManager::new(BridgeSettings::default());
        assert!(mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));

        // 1. AllowSpeakerVolume with c[5] = 0 mutes internal speaker and disables BT Opus
        let mut vol_zero = [0u8; 48];
        vol_zero[0] = 0x02;
        vol_zero[1] = 0x20; // AllowSpeakerVolume
        vol_zero[6] = 0x00; // c[5] = 0
        mgr.handle_usb_output_report(&vol_zero);
        assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.game_audio.speaker_volume, Some(0));
            assert!(g.game_audio.mutes_internal_speaker());
            assert_eq!(g.game_audio.effective_speaker_reg(100), 0);
        }

        // 2. AllowSpeakerVolume with low volume (0x42) preserves exact 0x42 at host_vol=100
        //    and scales proportionally at host_vol < 100
        let mut vol_low = [0u8; 48];
        vol_low[0] = 0x02;
        vol_low[1] = 0x20;
        vol_low[6] = 0x42;
        mgr.handle_usb_output_report(&vol_low);
        assert!(mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.game_audio.effective_speaker_reg(100), 0x42);
            assert_eq!(g.game_audio.effective_speaker_reg(50), 0x21);
            assert_eq!(g.game_audio.effective_speaker_reg(0), 0);
        }

        // 3. AllowAudioMute with SpeakerMute (0x20) mutes internal speaker and disables BT Opus
        let mut spk_mute = [0u8; 48];
        spk_mute[0] = 0x02;
        spk_mute[2] = 0x02; // AllowAudioMute
        spk_mute[10] = 0x20; // SpeakerMute
        mgr.handle_usb_output_report(&spk_mute);
        assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        {
            let g = mgr.shared.lock().unwrap();
            assert!(g.game_audio.speaker_muted);
            assert!(g.game_audio.mutes_internal_speaker());
            assert_eq!(g.game_audio.effective_speaker_reg(100), 0);
        }

        // Clear SpeakerMute, then test AudioOff (0x08)
        let mut audio_off = [0u8; 48];
        audio_off[0] = 0x02;
        audio_off[2] = 0x02;
        audio_off[10] = 0x08; // AudioOff
        mgr.handle_usb_output_report(&audio_off);
        assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        {
            let g = mgr.shared.lock().unwrap();
            assert!(g.game_audio.audio_off);
            assert!(g.game_audio.mutes_internal_speaker());
            assert!(g.game_audio.mutes_headphones());
        }

        // Clear PowerSaveControl mutes
        let mut unmute = [0u8; 48];
        unmute[0] = 0x02;
        unmute[2] = 0x02;
        unmute[10] = 0x00;
        mgr.handle_usb_output_report(&unmute);
        assert!(mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));

        // 4. AllowAudioControl with output_path = 0 or 1 mutes internal speaker when !hp_plugged;
        //    output_path = 3 (SpeakerOnly) re-enables internal speaker cleanly
        for hp_path in [0u8, 1u8] {
            let mut ac = [0u8; 48];
            ac[0] = 0x02;
            ac[1] = 0x80; // AllowAudioControl
            ac[8] = hp_path << 4;
            mgr.handle_usb_output_report(&ac);
            assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.game_audio.output_path, Some(hp_path));
            assert!(g.game_audio.mutes_internal_speaker());
        }
        let mut ac_spk = [0u8; 48];
        ac_spk[0] = 0x02;
        ac_spk[1] = 0x80;
        ac_spk[8] = 3u8 << 4; // SpeakerOnly
        mgr.handle_usb_output_report(&ac_spk);
        assert!(mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.game_audio.output_path, Some(3));
            assert!(!g.game_audio.mutes_internal_speaker());
            assert!(g.game_audio.mutes_headphones());
        }

        // 5. Turning volume to 0 and back up to 0x55 cleanly mutes & unmutes BT Opus
        mgr.handle_usb_output_report(&vol_zero);
        assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        let mut vol_up = [0u8; 48];
        vol_up[0] = 0x02;
        vol_up[1] = 0x20;
        vol_up[6] = 0x55;
        mgr.handle_usb_output_report(&vol_up);
        assert!(mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
        assert_eq!(
            mgr.shared.lock().unwrap().game_audio.effective_speaker_reg(100),
            0x55
        );

        // 6. cleanup_bt_session preserves game_audio across BT reconnect while USB stays attached
        mgr.handle_usb_output_report(&vol_zero);
        mgr.cleanup_bt_session(None);
        {
            let g = mgr.shared.lock().unwrap();
            assert_eq!(g.game_audio.speaker_volume, Some(0));
            assert!(g.game_audio.mutes_internal_speaker());
        }
        assert!(!mgr.bt_opus_allowed_flag.load(Ordering::Relaxed));
    }
}
