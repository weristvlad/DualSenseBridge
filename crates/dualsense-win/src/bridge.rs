//! Windows DualSense Bluetooth <-> Virtual Composite USB DualSense Bridge Engine.
//! Makes Bluetooth DualSense & DualSense Edge controllers appear to Windows & `libScePad` games
//! (Death Stranding 2, Spider-Man 2, Returnal, Ghost of Tsushima, etc.) as a native wired USB DualSense
//! with 100% Adaptive Triggers, 4-channel HD Haptics, Controller Speaker / 3.5mm Audio, Gyro, Touchpad & LEDs.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dualsense_core::reports::{
    parse_input_report, DualSenseInput, OutputReportCommand, Transport,
};
use dualsense_core::triggers::TriggerEffect;
use dualsense_usbip::{
    bt_feature_to_usb_feature, bt_input_0x31_to_usb_0x01, BridgeAudioPipeline, BtProtocolState,
    UsbIpServer, VirtualDualSense, VirtualDualSenseHooks, DUALSENSE_EDGE_PID,
};

use crate::config::BridgeSettings;
use crate::opus_dyn::DynOpusLib;
use crate::win_hid::{
    bt_address_from_pairing_0x09, format_mac_from_pairing, PhysicalDualSense, WinHidDevice,
};
use crate::win_system::{
    hidhide_cloak_bt_device, hidhide_cloak_bt_elevated, hidhide_uncloak_bt_device,
    install_windows_drivers, usbip_attach, DriverInstallOutcome, HighResWaitTimer,
    RealtimeAudioGuard, WindowsDependencyStatus,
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
    pub product_name: String,
    pub bt_mac: String,
    pub battery_percent: Option<u8>,
    pub charging: bool,
    pub input_reports: u64,
    pub output_reports: u64,
    pub bt_audio_packets: u64,
    pub max_write_ms: f64,
    pub last_status_message: String,
    pub deps: WindowsDependencyStatus,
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
            product_name: "Waiting for Bluetooth DualSense...".into(),
            bt_mac: "—".into(),
            battery_percent: None,
            charging: false,
            input_reports: 0,
            output_reports: 0,
            bt_audio_packets: 0,
            max_write_ms: 0.0,
            last_status_message: "Idle — turn on your DualSense over Bluetooth".into(),
            deps: WindowsDependencyStatus::probe(),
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
    last_usb_output: Option<(Vec<u8>, Instant)>,
    trigger_state_dirty: bool,
    bt_audio_tx_active: bool,
    sent_audio_vol_mute: Option<(u8, bool, bool)>,
    battery_percent: u8,
    charging: bool,
    headphones_plugged: bool,
    hidhide_cloaked: bool,
    hidhide_error: Option<String>,
    last_game_r2_mode: u8,
    last_game_l2_mode: u8,
    last_game_trig_cap: u8,
    wired_usb_detected: bool,
    virtual_attached: bool,
    product_name: String,
    bt_mac: String,
    bt_instance_id: String,
    last_status: String,
    log_ring: VecDeque<String>,
    max_write_ms: f64,
    keepalive_ts: u32,
    last_keepalive: Instant,
    last_input: DualSenseInput,
}

pub struct BridgeManager {
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedState>>,
    /// Unified Bluetooth TX serializer: holds BOTH `BtProtocolState` (`seq`, `pkt_counter`)
    /// and the `dev.write_output` call so BT packets arrive on the wire strictly in `seq` order!
    /// Lock ordering rule: ALWAYS `bt_tx` -> `shared` (never `shared` -> `bt_tx`).
    bt_tx: Mutex<BtProtocolState>,
    /// Dedicated non-blocking FIFO queue for USB `0x02` -> BT `0x31` output reports so
    /// single-threaded USB/IP `urb_loop` NEVER stalls waiting on Bluetooth `WriteFile`!
    out_tx_queue: Arc<(Mutex<VecDeque<Vec<u8>>>, Condvar)>,
    audio_pipe: Arc<BridgeAudioPipeline>,
    opus_lib: Option<Arc<DynOpusLib>>,
    virtual_pad: Mutex<Option<VirtualPadHolder>>,
    input_reports: Arc<AtomicU64>,
    output_reports: Arc<AtomicU64>,
    bt_audio_packets: Arc<AtomicU64>,
    installing_drivers: AtomicBool,
    test_audio_busy: Arc<AtomicBool>,
    watcher_join: Mutex<Option<thread::JoinHandle<()>>>,
    out_tx_join: Mutex<Option<thread::JoinHandle<()>>>,
}

struct VirtualPadHolder {
    vds: Arc<VirtualDualSense>,
    server: UsbIpServer,
    streamer_stop: Arc<AtomicBool>,
    streamer_join: Option<thread::JoinHandle<()>>,
    port: u16,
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
        let opus_cb = opus_lib.as_ref().and_then(|lib| {
            let mut enc = lib.create_speaker_encoder()?;
            Some(Box::new(move |pcm_480: &[f32; 960]| enc.encode_480_stereo(pcm_480))
                as dualsense_usbip::OpusEncodeCallback)
        });

        let audio_pipe = Arc::new(BridgeAudioPipeline::new(
            settings.max_haptic_latency_ms,
            opus_cb,
        ));

        let shared = Arc::new(Mutex::new(SharedState {
            settings,
            active: None,
            feature_cache: HashMap::new(),
            last_usb_output: None,
            trigger_state_dirty: true,
            bt_audio_tx_active: false,
            sent_audio_vol_mute: None,
            battery_percent: 80,
            charging: false,
            headphones_plugged: false,
            hidhide_cloaked: false,
            hidhide_error: None,
            last_game_r2_mode: 0,
            last_game_l2_mode: 0,
            last_game_trig_cap: 0,
            wired_usb_detected: false,
            virtual_attached: false,
            product_name: "Waiting for Bluetooth DualSense...".into(),
            bt_mac: "—".into(),
            bt_instance_id: String::new(),
            last_status: "Ready — connect DualSense over Bluetooth".into(),
            log_ring: VecDeque::with_capacity(64),
            max_write_ms: 0.0,
            keepalive_ts: 1,
            last_keepalive: Instant::now(),
            last_input: DualSenseInput::default(),
        }));

        Arc::new(Self {
            stop: Arc::new(AtomicBool::new(false)),
            shared,
            bt_tx: Mutex::new(BtProtocolState::new()),
            out_tx_queue: Arc::new((Mutex::new(VecDeque::with_capacity(16)), Condvar::new())),
            audio_pipe,
            opus_lib,
            virtual_pad: Mutex::new(None),
            input_reports: Arc::new(AtomicU64::new(0)),
            output_reports: Arc::new(AtomicU64::new(0)),
            bt_audio_packets: Arc::new(AtomicU64::new(0)),
            installing_drivers: AtomicBool::new(false),
            test_audio_busy: Arc::new(AtomicBool::new(false)),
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
        self.out_tx_queue.1.notify_all();
        if let Ok(g) = self.shared.lock() {
            if let Some(ref link) = g.active {
                link.dev.cancel_pending_reads();
            }
        }
        if let Ok(mut vp) = self.virtual_pad.lock() {
            *vp = None;
        }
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

    pub fn settings(&self) -> BridgeSettings {
        self.shared
            .lock()
            .map(|g| g.settings.clone())
            .unwrap_or_default()
    }

    #[allow(dead_code)]
    pub fn update_settings(&self, new_settings: BridgeSettings) {
        self.audio_pipe
            .set_max_latency_ms(new_settings.max_haptic_latency_ms);
        let mut mic_changed_to = None;
        if let Ok(mut g) = self.shared.lock() {
            if g.settings.mic_duplex_enabled != new_settings.mic_duplex_enabled {
                mic_changed_to = Some(new_settings.mic_duplex_enabled);
            }
            g.settings = new_settings.clone();
            g.sent_audio_vol_mute = None; // Re-evaluate volume/mute on next cycle
            g.last_usb_output = None;     // Immediately apply updated cap/LED settings on next 0x02
            g.trigger_state_dirty = true;
        }
        let _ = new_settings.save();
        if let Some(mic_on) = mic_changed_to {
            self.send_bt_audio_control(mic_on);
        }
    }

    /// Runs elevated HidHideCLI via UAC `"runas"` to cloak the active raw Bluetooth DualSense
    /// when non-admin cloaking lacked permission (prevents Death Stranding 2 / Steam double-access).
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

    pub fn snapshot(&self) -> BridgeSnapshot {
        let deps = WindowsDependencyStatus::probe();
        let audio_streaming = self
            .virtual_pad
            .lock()
            .ok()
            .and_then(|vp| vp.as_ref().map(|h| h.vds.is_audio_streaming()))
            .unwrap_or(false);
        let haptics_active = self.audio_pipe.is_haptics_active(Duration::from_millis(1200));
        let haptics_peak_pct = self.audio_pipe.haptics_peak_percent();
        let speaker_active = self.audio_pipe.is_speaker_active(Duration::from_millis(1200));

        let Ok(g) = self.shared.lock() else {
            return BridgeSnapshot::default();
        };
        BridgeSnapshot {
            bt_connected: g.active.is_some(),
            wired_usb_detected: g.wired_usb_detected,
            virtual_usb_attached: g.virtual_attached,
            audio_streaming,
            haptics_active,
            haptics_peak_pct,
            speaker_active: speaker_active && g.settings.speaker_enabled,
            headphones_plugged: g.headphones_plugged,
            hidhide_cloaked: g.hidhide_cloaked,
            hidhide_error: g.hidhide_error.clone(),
            last_game_r2_mode: g.last_game_r2_mode,
            last_game_l2_mode: g.last_game_l2_mode,
            last_game_trig_cap: g.last_game_trig_cap,
            product_name: g.product_name.clone(),
            bt_mac: g.bt_mac.clone(),
            battery_percent: if g.active.is_some() {
                Some(g.battery_percent)
            } else {
                None
            },
            charging: g.charging,
            input_reports: self.input_reports.load(Ordering::Relaxed),
            output_reports: self.output_reports.load(Ordering::Relaxed),
            bt_audio_packets: self.bt_audio_packets.load(Ordering::Relaxed),
            max_write_ms: g.max_write_ms,
            last_status_message: g.last_status.clone(),
            deps,
        }
    }

    pub fn recent_logs(&self) -> Vec<String> {
        self.shared
            .lock()
            .map(|g| g.log_ring.iter().cloned().collect())
            .unwrap_or_default()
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
                self.push_log(format!("HidHide: {e}"));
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
        let res = hidhide_uncloak_bt_device(&inst);
        match &res {
            Ok(m) => {
                if let Ok(mut g) = self.shared.lock() {
                    g.hidhide_cloaked = false;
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
        let deps = WindowsDependencyStatus::probe();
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
            g.last_status = msg.clone();
            g.log_ring.push_back(msg);
            while g.log_ring.len() > 64 {
                g.log_ring.pop_front();
            }
        }
    }

    fn watcher_loop(self: Arc<Self>) {
        while !self.stop.load(Ordering::Relaxed) {
            let enabled = self.settings().bridge_enabled;
            if !enabled {
                thread::sleep(Duration::from_millis(500));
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
                        thread::sleep(Duration::from_millis(1200));
                    }
                }
            } else {
                thread::sleep(Duration::from_millis(1000));
            }
        }
    }

    fn ensure_virtual_pad(self: &Arc<Self>, edge: bool) -> Arc<VirtualDualSense> {
        let mut vp_guard = self.virtual_pad.lock().unwrap();
        if let Some(ref existing) = *vp_guard {
            return Arc::clone(&existing.vds);
        }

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
                let spk_en = mgr_audio
                    .shared
                    .lock()
                    .map(|g| g.settings.speaker_enabled)
                    .unwrap_or(true);
                mgr_audio.audio_pipe.push_usb_4ch_pcm(pcm, spk_en);
            }),
            mic_in_2ch: Box::new(move |out_buf| {
                mgr_mic.audio_pipe.read_usb_mic_2ch_pcm(out_buf);
            }),
            volume_changed: Box::new(move |vol, muted| {
                mgr_vol.sync_speaker_volume_to_bt(vol, muted);
            }),
            interface_changed: Box::new(move |itf, alt| {
                if itf == 1 {
                    mgr_itf.push_log(if alt != 0 {
                        "Game opened 4-ch 48 kHz Audio/Haptics stream!".into()
                    } else {
                        "4-ch Audio/Haptics stream closed".into()
                    });
                } else if itf == 2 {
                    let mic_duplex = mgr_itf.settings().mic_duplex_enabled;
                    if mic_duplex {
                        mgr_itf.send_bt_audio_control(alt != 0);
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
                if let Ok(mut g) = mgr_att.shared.lock() {
                    g.virtual_attached = attached;
                }
            },
        ) {
            Ok(s) => s,
            Err(e) => {
                self.push_log(format!("USB/IP port {port} bind failed: {e}"));
                // Fallback ephemeral port so virtual device object still stays alive safely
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
        let f20 = dev.get_feature(0x20);
        let f22 = dev.get_feature(0x22);

        let bt_mac_u64 = f09.as_deref().map(bt_address_from_pairing_0x09).unwrap_or(0);
        let bt_mac_str = f09
            .as_deref()
            .map(format_mac_from_pairing)
            .unwrap_or_else(|| "—".into());

        let settings = self.settings();
        {
            if let Ok(mut g) = self.shared.lock() {
                if g.feature_cache.is_empty() {
                    if let Some(ref b) = f05 {
                        g.feature_cache
                            .insert(0x05, bt_feature_to_usb_feature(0x05, b, false));
                    }
                    if let Some(ref b) = f09 {
                        g.feature_cache.insert(
                            0x09,
                            bt_feature_to_usb_feature(0x09, b, settings.synthetic_mac),
                        );
                    }
                    if let Some(ref b) = f20 {
                        g.feature_cache
                            .insert(0x20, bt_feature_to_usb_feature(0x20, b, false));
                    }
                    if let Some(ref b) = f22 {
                        g.feature_cache
                            .insert(0x22, bt_feature_to_usb_feature(0x22, b, false));
                    }
                }
                g.active = Some(ActiveLink {
                    dev: Arc::clone(&dev),
                    bt_mac_u64,
                    last_activity: Instant::now(),
                    last_controls: None,
                });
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
            }
        }

        // Optional HidHide auto-cloak of raw Bluetooth DualSense so Death Stranding 2 sees ONLY the virtual USB pad!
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
                    self.push_log(format!("HidHide not active ({err}) — click Cloak BT in Settings to prevent dual-controller trigger conflicts!"));
                }
            }
        }

        let vds = self.ensure_virtual_pad(info.pid == DUALSENSE_EDGE_PID);
        self.push_log(format!("Connected {} ({})", info.product_name, bt_mac_str));

        // Reset firmware motor power to 100% (0 reduction) & disable HapticLowPassFilter on every BT connect!
        let _ = self.send_bt(|proto| proto.build_bt_init_motor_power_0x31().to_vec());
        // Send BT 0x32 audio control + speaker init + initial volume
        self.send_bt_audio_control(settings.mic_duplex_enabled);
        if settings.speaker_enabled {
            self.send_bt_speaker_init();
        }
        let (vol, muted) = vds.speaker_volume_and_mute();
        self.sync_speaker_volume_to_bt(vol, muted);

        let mut mic_decoder = self.opus_lib.as_ref().and_then(|l| l.create_mic_decoder());

        // Main blocking BT Input -> Virtual USB 0x01 loop
        while !self.stop.load(Ordering::Relaxed) {
            match dev.read_input() {
                Ok(raw) => {
                    if raw.len() >= 65 && raw[0] == 0x31 {
                        // Demux BT Mic Opus frames (buf[1] bit 1 ONLY, matching DS5Dongle / ds5-bt-haptics)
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

                        if let Some(usb_0x01) = bt_input_0x31_to_usb_0x01(&raw) {
                            vds.push_input(usb_0x01);
                            self.input_reports.fetch_add(1, Ordering::Relaxed);
                            self.update_telemetry_and_idle(&usb_0x01, &vds);
                        }
                    } else if !raw.is_empty() && raw[0] == 0x01 {
                        // Still in simple BT 0x01 mode; re-trigger Enhanced 0x31 mode
                        let _ = dev.get_feature(0x05);
                    }
                }
                Err(_) => break,
            }
        }

        // Bluetooth link dropped: release all buttons neutrally while keeping virtual USB pad plugged in!
        vds.push_input(VirtualDualSense::neutral_input());
        self.audio_pipe.clear();
        if let Ok(mut q) = self.out_tx_queue.0.lock() {
            q.clear();
        }
        if let Ok(mut g) = self.shared.lock() {
            g.active = None;
            g.bt_audio_tx_active = false;
            g.headphones_plugged = false;
            g.hidhide_cloaked = false;
            g.last_input = DualSenseInput::default();
            g.last_status = "Bluetooth disconnected (Virtual USB pad stays attached for game)".into();
        }
    }

    fn update_telemetry_and_idle(&self, usb_0x01: &[u8; 64], vds: &VirtualDualSense) {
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
        let mut should_keepalive = false;
        let mut should_sync_mute = false;

        if let Ok(mut g) = self.shared.lock() {
            if let Some(inp) = parsed_input {
                // Whenever hardware trigger state transitions (e.g. weaponReady -> weaponFiring -> weaponFired
                // or trigger released/engaged), immediately allow identical re-arm 0x02 packets through!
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
            g.headphones_plugged = hp;

            let now = Instant::now();
            let idle_mins = g.settings.idle_power_off_minutes;
            let keepalive_en = g.settings.keepalive_enabled;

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
                should_keepalive = true;
            }

            if g.settings.mute_amp_when_silent {
                should_sync_mute = true;
            }
        }

        if should_sync_mute {
            let (vol, muted) = vds.speaker_volume_and_mute();
            self.sync_speaker_volume_to_bt(vol, muted);
        }
        if should_keepalive {
            self.send_bt_keepalive();
        }
        if should_power_off {
            self.push_log("Idle auto power-off timer reached".into());
            let _ = self.power_off_controller();
        }
    }

    fn handle_usb_get_feature(&self, report_id: u8) -> Option<Vec<u8>> {
        if let Ok(g) = self.shared.lock() {
            if let Some(cached) = g.feature_cache.get(&report_id) {
                return Some(cached.clone());
            }
        }
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)))?;
        let raw = dev.get_feature(report_id)?;
        let synth = self.settings().synthetic_mac;
        Some(bt_feature_to_usb_feature(report_id, &raw, synth))
    }

    /// Serializes BOTH `BtProtocolState` (`seq`, `pkt_counter`) AND `dev.write_output` under ONE lock
    /// so every BT report (`0x31`, `0x32`, `0x36`, `0x39`) arrives on the wire in strictly monotonic `seq` order!
    fn send_bt<F>(&self, build: F) -> Result<f64, String>
    where
        F: FnOnce(&mut BtProtocolState) -> Vec<u8>,
    {
        let mut proto = self
            .bt_tx
            .lock()
            .map_err(|_| "BT TX lock poisoned".to_string())?;
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)))
            .ok_or_else(|| "Connect a Bluetooth DualSense first.".to_string())?;
        let pkt = build(&mut proto);
        let t0 = Instant::now();
        dev.write_output(&pkt)
            .map_err(|e| format!("HID write failed: {e}"))?;
        Ok(t0.elapsed().as_secs_f64() * 1000.0)
    }

    fn handle_usb_set_feature(&self, report_id: u8, data: &[u8]) {
        // Forward only 0x80 (test/Edge unlock) & 0x60..=0x62 (Edge profiles), matching DS5Dongle / ds5-bt-haptics
        if report_id != 0x80 && !(0x60..=0x62).contains(&report_id) {
            return;
        }
        let dev = self
            .shared
            .lock()
            .ok()
            .and_then(|g| g.active.as_ref().map(|a| Arc::clone(&a.dev)));
        if let Some(dev) = dev {
            let mut pkt = Vec::with_capacity(data.len() + 1);
            if data.first().copied() != Some(report_id) {
                pkt.push(report_id);
            }
            pkt.extend_from_slice(data);
            if pkt.len() < 5 {
                return;
            }
            // Compute BT Feature SET CRC (seed 0x53) IN-PLACE over the trailing 4 bytes (keeps 64B cap!)
            dualsense_core::crc::fill_crc(dualsense_core::crc::SEED_BT_FEATURE_SET, &mut pkt);
            let _ = dev.set_feature(&pkt);
        }
    }

    fn handle_usb_output_report(&self, usb_0x02: &[u8]) {
        self.output_reports.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let touches_triggers = usb_0x02.len() > 1 && (usb_0x02[1] & 0x0C) != 0;
        let touches_audio_vol = usb_0x02.len() > 2
            && ((usb_0x02[1] & 0x30) != 0 || (usb_0x02[2] & 0x02) != 0);

        {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            if g.active.is_none() {
                return;
            }
            // Track live game adaptive-trigger diagnostics (R2 mode @ usb[11], L2 mode @ usb[22], cap @ usb[37]>>4)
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
            if touches_audio_vol {
                g.sent_audio_vol_mute = None;
            }

            // Trigger-aware deduplication:
            // - Any changed report is ALWAYS enqueued immediately (0 ms!).
            // - Identical reports with trigger flags (`usb[1] & 0x0C`) are forwarded immediately
            //   whenever hardware trigger state changed (`trigger_state_dirty`, e.g. weaponFired -> re-arm!)
            //   and only rate-capped to 35 ms if a wrapper spams identical bytes while static.
            // - Identical non-trigger idle polls (Steam 100 Hz) are deduplicated for 250 ms.
            if let Some((ref prev, ts)) = g.last_usb_output {
                if prev.as_slice() == usb_0x02 {
                    let elapsed = now.duration_since(ts);
                    if touches_triggers {
                        if !g.trigger_state_dirty && elapsed < Duration::from_millis(35) {
                            return;
                        }
                    } else if elapsed < Duration::from_millis(250) {
                        return;
                    }
                }
            }
            g.last_usb_output = Some((usb_0x02.to_vec(), now));
            if touches_triggers {
                g.trigger_state_dirty = false;
            }
        }

        // Enqueue onto the non-blocking BT `0x31` TX worker so single-threaded USB/IP `urb_loop`
        // NEVER stalls behind Bluetooth HID `WriteFile` during gunshot bursts!
        let (lock, cvar) = &*self.out_tx_queue;
        if let Ok(mut q) = lock.lock() {
            if q.len() >= 16 {
                // If ever backed up, drop oldest non-trigger report first so triggers are never lost
                if let Some(pos) = q
                    .iter()
                    .position(|pkt| pkt.len() <= 1 || (pkt[1] & 0x0C) == 0)
                {
                    q.remove(pos);
                } else {
                    q.pop_front();
                }
            }
            q.push_back(usb_0x02.to_vec());
            cvar.notify_one();
        }
    }

    /// Dedicated ordered worker draining USB `0x02` -> BT `0x31` packets without blocking USB/IP `urb_loop`.
    fn bt_output_tx_loop(self: Arc<Self>) {
        let (lock, cvar) = &*self.out_tx_queue;
        while !self.stop.load(Ordering::Relaxed) {
            let usb_0x02 = {
                let Ok(mut q) = lock.lock() else {
                    break;
                };
                while q.is_empty() && !self.stop.load(Ordering::Relaxed) {
                    q = match cvar.wait_timeout(q, Duration::from_millis(100)) {
                        Ok((g, _)) => g,
                        Err(_) => return,
                    };
                }
                if self.stop.load(Ordering::Relaxed) {
                    break;
                }
                q.pop_front()
            };

            let Some(usb_0x02) = usb_0x02 else {
                continue;
            };
            let (opts, bat) = {
                let Ok(g) = self.shared.lock() else {
                    continue;
                };
                if g.active.is_none() {
                    continue;
                }
                (g.settings.to_audio_options(), g.battery_percent)
            };
            let haptics_active = self.audio_pipe.is_haptics_active(Duration::from_secs(2));
            let res = self.send_bt(|proto| {
                proto
                    .build_bt_0x31_from_usb_guarded(&usb_0x02, &opts, bat, haptics_active)
                    .to_vec()
            });
            // If BT HID WriteFile ever fails transiently, clear dedup cache so game retries immediately!
            if res.is_err() {
                if let Ok(mut g) = self.shared.lock() {
                    g.last_usb_output = None;
                    g.trigger_state_dirty = true;
                }
            }
        }
    }

    fn send_bt_audio_control(&self, mic_enabled: bool) {
        let _ = self.send_bt(|proto| proto.build_audio_control(mic_enabled).to_vec());
    }

    fn send_bt_speaker_init(&self) {
        let _ = self.send_bt(|proto| proto.build_bt_speaker_init_0x31().to_vec());
    }

    fn send_bt_keepalive(&self) {
        let ts = {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            g.keepalive_ts = g.keepalive_ts.wrapping_add(1).max(1);
            g.keepalive_ts
        };
        let _ = self.send_bt(|proto| {
            let seq = proto.next_seq();
            OutputReportCommand {
                host_timestamp: ts,
                ..Default::default()
            }
            .encode_bt(seq)
            .to_vec()
        });
    }

    fn sync_speaker_volume_to_bt(&self, vol: u8, host_muted: bool) {
        if self.test_audio_busy.load(Ordering::Relaxed) {
            return;
        }
        // Use a 2.5 s quiet tail so aimed shots / footsteps never spam mute/unmute 0x31 mid-combat!
        let spk_active = self.audio_pipe.is_speaker_active(Duration::from_millis(2500));
        let target = {
            let Ok(mut g) = self.shared.lock() else {
                return;
            };
            let mute = host_muted
                || !g.settings.speaker_enabled
                || (g.settings.mute_amp_when_silent && !spk_active);
            let mic_muted = g.last_input.mic_muted_hw;
            let prev = g.sent_audio_vol_mute;
            if prev == Some((vol, mute, mic_muted)) {
                return;
            }
            if g.active.is_none() {
                return;
            }
            // Only overwrite speaker/HP volume bytes when UAC volume actually changed or on first init;
            // when only silent-amp mute toggles, leave game-controlled speaker volume untouched!
            let include_vol = match prev {
                None => true,
                Some((prev_vol, _, _)) => prev_vol != vol,
            };
            g.sent_audio_vol_mute = Some((vol, mute, mic_muted));
            (vol, mute, mic_muted, include_vol)
        };
        let _ = self.send_bt(|proto| {
            proto
                .build_bt_volume_0x31_ex(target.0, target.1, target.2, target.3)
                .to_vec()
        });
    }

    /// Real-time 21.333333 ms (`0x39`) / 10.666667 ms (`0x36`/`0x32`) Bluetooth Audio & HD Haptics streamer.
    /// Uses Windows 11 ProcessPowerThrottling opt-out, MMCSS `"Pro Audio"`, high-res waitable timer,
    /// exact rational nanosecond cadence, and unified `bt_tx` sequence serialization!
    fn bt_audio_streamer_loop(
        self: Arc<Self>,
        vds: Arc<VirtualDualSense>,
        stop: Arc<AtomicBool>,
    ) {
        let _rt_guard = RealtimeAudioGuard::enter();
        let wait_timer = HighResWaitTimer::new();

        // Exact rational periods: 10.666667 ms = 32_000_000 / 3 ns; 21.333333 ms = 64_000_000 / 3 ns
        let mut origin = Instant::now();
        let mut slot_index: u64 = 0;
        let mut last_double_mode = true;
        let mut idle_ticks: u32 = 0;
        let mut streaming_active = false;

        while !stop.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed) {
            let (connected, opts, hp_plugged) = {
                let Ok(g) = self.shared.lock() else {
                    break;
                };
                (
                    g.active.is_some(),
                    g.settings.to_audio_options(),
                    g.headphones_plugged,
                )
            };

            if !connected {
                if streaming_active {
                    streaming_active = false;
                    if let Ok(mut g) = self.shared.lock() {
                        g.bt_audio_tx_active = false;
                    }
                }
                slot_index = 0;
                idle_ticks = 0;
                thread::sleep(Duration::from_millis(25));
                continue;
            }

            let double_mode = opts.double_frame_0x39;
            if double_mode != last_double_mode || slot_index == 0 {
                origin = Instant::now();
                slot_index = 1;
                last_double_mode = double_mode;
            }

            let period_num_ns: u64 = if double_mode { 64_000_000 } else { 32_000_000 };
            let period_ns: u64 = period_num_ns / 3;
            let due_ns: u64 = (slot_index * period_num_ns) / 3;
            let now_ns = origin.elapsed().as_nanos() as u64;
            // Only resync if we fell behind by > 4 full periods (~85 ms), matching ds5-bt-haptics Streaming.cs
            if now_ns > due_ns + period_ns * 4 {
                origin = Instant::now();
                slot_index = 1;
            } else if due_ns > now_ns {
                let wait_us = (due_ns - now_ns) / 1000;
                if wait_us > 1_200 {
                    wait_timer.sleep_us(wait_us - 600);
                }
                while (origin.elapsed().as_nanos() as u64) < due_ns {
                    std::hint::spin_loop();
                }
            }
            slot_index += 1;

            let test_busy = self.test_audio_busy.load(Ordering::Relaxed);
            let stream_live = vds.is_audio_streaming() || test_busy;
            // Pull 1 or 2 COMPLETE HD haptic frames (64B each @ 3 kHz) without punching zero-padded holes
            // into footsteps! Wait briefly if a USB ISO frame is still arriving mid-packet.
            let frames_needed = if double_mode { 2 } else { 1 };
            let mut hap_pop = self.audio_pipe.pop_haptic_frames_if_ready(
                frames_needed,
                opts.haptics_gain,
                opts.footstep_boost,
                true,
            );
            if hap_pop.is_none() && stream_live {
                // Give incoming 1-ms USB ISO packets up to 1.5 ms to finish filling the current frame
                wait_timer.sleep_us(1_500);
                hap_pop = self.audio_pipe.pop_haptic_frames_if_ready(
                    frames_needed,
                    opts.haptics_gain,
                    opts.footstep_boost,
                    true,
                );
            }

            let (hap_a, hap_b, has_hap_sig) = match hap_pop {
                Some((buf, sig)) if buf.len() >= 128 => {
                    let mut a = [0i8; 64];
                    let mut b = [0i8; 64];
                    a.copy_from_slice(&buf[0..64]);
                    b.copy_from_slice(&buf[64..128]);
                    (a, b, sig)
                }
                Some((buf, sig)) if buf.len() >= 64 => {
                    let mut a = [0i8; 64];
                    a.copy_from_slice(&buf[0..64]);
                    (a, [0i8; 64], sig)
                }
                _ => {
                    // USB ISO packet still filling (partial buffer): skip this slot cleanly rather than zero-padding!
                    if stream_live && self.audio_pipe.haptic_samples_3khz_ready() > 0 {
                        continue;
                    }
                    ([0i8; 64], [0i8; 64], false)
                }
            };

            let spk_allowed = opts.speaker_enabled || test_busy;
            let spk_busy =
                spk_allowed && self.audio_pipe.is_speaker_active(Duration::from_millis(2500));
            let has_activity = has_hap_sig || spk_busy || opts.mic_duplex_enabled;

            if !has_activity {
                idle_ticks += 1;
                // Keep DualSense's internal VCM jitter buffer warm for 3.0 s while game audio stream is open
                // so isolated footsteps (~0.5-1.0 s apart) NEVER hit a cold-start buffer refill lag!
                let idle_limit = if vds.is_audio_streaming() {
                    if double_mode { 140 } else { 280 }
                } else if double_mode {
                    25
                } else {
                    50
                };
                if idle_ticks > idle_limit {
                    if streaming_active {
                        streaming_active = false;
                        // Send one clean zero haptics frame so voice coils settle silently before pausing TX
                        let zero_hap = [0i8; 64];
                        let _ = self.send_bt(|proto| {
                            proto
                                .build_bt_0x32_haptics(
                                    opts.bt_buffer_length,
                                    opts.mic_duplex_enabled,
                                    &zero_hap,
                                )
                                .to_vec()
                        });
                        if let Ok(mut g) = self.shared.lock() {
                            g.bt_audio_tx_active = false;
                        }
                    }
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
                // Only sync speaker volume/unmute if speaker audio actually needs the amp (never stall pure footsteps!)
                if spk_busy {
                    let (vol, muted) = vds.speaker_volume_and_mute();
                    self.sync_speaker_volume_to_bt(vol, muted);
                }
            }

            // Take Opus speaker frames (up to 2 for double_mode, 1 for single_mode)
            let opus_frames = if spk_allowed && self.audio_pipe.has_opus_encoder() {
                self.audio_pipe
                    .take_opus_frames(if double_mode { 2 } else { 1 })
            } else {
                None
            };

            let write_res = if double_mode {
                let mut hap_128 = [0i8; 128];
                hap_128[0..64].copy_from_slice(&hap_a);
                hap_128[64..128].copy_from_slice(&hap_b);

                match opus_frames.as_deref() {
                    Some(buf) if buf.len() == 400 => {
                        let opus_400: [u8; 400] = buf.try_into().unwrap();
                        self.send_bt(|proto| {
                            proto
                                .build_bt_0x39(
                                    opts.bt_buffer_length,
                                    hp_plugged,
                                    opts.mic_duplex_enabled,
                                    &hap_128,
                                    &opus_400,
                                )
                                .to_vec()
                        })
                    }
                    Some(buf) if buf.len() == 200 => {
                        // Graceful 1-frame fallback: send 0x36 with Frame A + 0x32 with Frame B (no audio dropout!)
                        let opus_200: [u8; 200] = buf.try_into().unwrap();
                        let r1 = self.send_bt(|proto| {
                            proto
                                .build_bt_0x36(
                                    opts.bt_buffer_length,
                                    hp_plugged,
                                    opts.mic_duplex_enabled,
                                    &hap_a,
                                    &opus_200,
                                )
                                .to_vec()
                        });
                        let _ = self.send_bt(|proto| {
                            proto
                                .build_bt_0x32_haptics(
                                    opts.bt_buffer_length,
                                    opts.mic_duplex_enabled,
                                    &hap_b,
                                )
                                .to_vec()
                        });
                        r1
                    }
                    _ => self.send_bt(|proto| {
                        proto
                            .build_bt_0x32_haptics(
                                opts.bt_buffer_length,
                                opts.mic_duplex_enabled,
                                &hap_128,
                            )
                            .to_vec()
                    }),
                }
            } else if let Some(opus_200) =
                opus_frames.and_then(|v| <[u8; 200]>::try_from(v).ok())
            {
                self.send_bt(|proto| {
                    proto
                        .build_bt_0x36(
                            opts.bt_buffer_length,
                            hp_plugged,
                            opts.mic_duplex_enabled,
                            &hap_a,
                            &opus_200,
                        )
                        .to_vec()
                })
            } else {
                self.send_bt(|proto| {
                    proto
                        .build_bt_0x32_haptics(
                            opts.bt_buffer_length,
                            opts.mic_duplex_enabled,
                            &hap_a,
                        )
                        .to_vec()
                })
            };

            if let Ok(write_ms) = write_res {
                self.bt_audio_packets.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut g) = self.shared.lock() {
                    if write_ms > g.max_write_ms {
                        g.max_write_ms = write_ms;
                    }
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

    /// Sends a raw 63-byte USB `0x02` command directly via BT `0x31` under `bt_tx`,
    /// bypassing output deduplication so Hardware Test button clicks always apply immediately.
    #[allow(dead_code)]
    fn send_test_usb_output(&self, usb_0x02: &[u8]) -> Result<(), String> {
        let (opts, bat) = {
            let Ok(g) = self.shared.lock() else {
                return Err("Internal bridge lock error".into());
            };
            if g.active.is_none() {
                return Err("Connect a Bluetooth DualSense first.".into());
            }
            (g.settings.to_audio_options(), g.battery_percent)
        };
        self.send_bt(|proto| proto.build_bt_0x31_from_usb(usb_0x02, &opts, bat).to_vec())
            .map(|_| ())
    }

    /// Applies selected adaptive trigger presets directly to L2 & R2 for immediate hardware testing.
    #[allow(dead_code)]
    pub fn test_apply_triggers(&self, l2: TriggerPreset, r2: TriggerPreset) -> Result<(), String> {
        let cmd = OutputReportCommand {
            update_l2_trigger: true,
            l2_trigger: l2.to_effect(),
            update_r2_trigger: true,
            r2_trigger: r2.to_effect(),
            ..Default::default()
        };
        let usb = cmd.encode_usb();
        if let Err(e) = self.send_test_usb_output(&usb) {
            self.push_log(format!("Hardware Test: {e}"));
            return Err(e);
        }
        self.push_log(format!(
            "Hardware Test: Triggers applied (L2={}, R2={})",
            l2.label(),
            r2.label()
        ));
        Ok(())
    }

    /// Streams a real-time 4-channel 48 kHz test sound / HD haptics clip through the exact same
    /// BT `0x39`/`0x36`/`0x32` pipeline used by Death Stranding 2 (or classic rumble motor pulse).
    #[allow(dead_code)]
    pub fn test_play_sound(self: &Arc<Self>, kind: TestSoundKind) -> Result<(), String> {
        let connected = self
            .shared
            .lock()
            .map(|g| g.active.is_some())
            .unwrap_or(false);
        if !connected {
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
                    "Hardware Test: Playing chime haptics (place opus.dll next to DualSenseBridge.exe for BT speaker sound)"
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
                self.push_log("Hardware Test: Playing tactile footstep & rain pulse".into());
            }
            TestSoundKind::ClassicRumble => unreachable!(),
        }

        let mgr = Arc::clone(self);
        let busy = Arc::clone(&self.test_audio_busy);
        thread::Builder::new()
            .name("ds-test-audio".into())
            .spawn(move || {
                // Ensure BT speaker DAC is initialized & set to clean 78% test volume (never clips the 1W speaker!)
                mgr.send_bt_speaker_init();
                let mic_muted = mgr
                    .shared
                    .lock()
                    .ok()
                    .map(|g| g.last_input.mic_muted_hw)
                    .unwrap_or(false);
                let _ = mgr.send_bt(|proto| {
                    proto
                        .build_bt_volume_0x31_ex(78, false, mic_muted, true)
                        .to_vec()
                });
                if let Ok(mut g) = mgr.shared.lock() {
                    g.sent_audio_vol_mute = Some((78, false, mic_muted));
                }

                // Stream 10.667 ms slices (512 frames @ 48 kHz = exact 1 Opus/haptic block!) so ring buffer never stalls
                const SR: f32 = 48_000.0;
                const CHUNK_FRAMES: usize = 512;
                let total_chunks: usize = match kind {
                    TestSoundKind::SpeakerChime => 70,  // ~746 ms
                    TestSoundKind::HapticsSweep => 86,  // ~917 ms
                    TestSoundKind::FootstepRain => 94,  // ~1000 ms (4 crisp L/R/L/R footsteps)
                    TestSoundKind::ClassicRumble => 0,
                };

                let mut phase_spk = 0.0f32;
                let mut phase_hap_l = 0.0f32;
                let mut phase_hap_r = 0.0f32;
                let mut lcg: u32 = 0x1234_5678;
                let start = Instant::now();

                for chunk_idx in 0..(total_chunks + 2) {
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
                                    // 3-note PlayStation-like rising chime: A4 (440) Left, E5 (659) Right, A5 (880) Both
                                    let (freq, note_t, pan_l, pan_r) = if t < 0.22 {
                                        (440.0, t, 1.0, 0.30)
                                    } else if t < 0.44 {
                                        (659.25, t - 0.22, 0.30, 1.0)
                                    } else {
                                        (880.0, t - 0.44, 0.85, 0.85)
                                    };
                                    let env = (note_t * 80.0).min(1.0) * (-note_t * 9.0).exp();
                                    phase_spk += 2.0 * std::f32::consts::PI * freq / SR;
                                    let tone = (phase_spk.sin() + 0.18 * (phase_spk * 2.0).sin()) * env * 0.45;
                                    let tap_env = (-note_t * 42.0).exp();
                                    phase_hap_l += 2.0 * std::f32::consts::PI * 145.0 / SR;
                                    let tap = phase_hap_l.sin() * tap_env * 0.50;
                                    (tone * pan_l, tone * pan_r, tap * pan_l, tap * pan_r)
                                }
                                TestSoundKind::HapticsSweep => {
                                    // 0..0.35s Left voice-coil sweep, 0.35..0.70s Right sweep, 0.70..0.92s Stereo thump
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
                                    // 4 unmistakable alternating L/R/L/R Death Stranding gravel footsteps
                                    lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
                                    let noise = ((lcg >> 16) as f32 / 32768.0) - 1.0;
                                    let step_idx = (t / 0.24) as usize;
                                    let step_t = t - (step_idx as f32 * 0.24);
                                    let left_side = step_idx % 2 == 0;
                                    let thud_env = (step_t * 200.0).min(1.0) * (-step_t * 20.0).exp();
                                    let grit_env = (-step_t * 14.0).exp();
                                    phase_hap_l += 2.0 * std::f32::consts::PI * 88.0 / SR;
                                    phase_spk += 2.0 * std::f32::consts::PI * 320.0 / SR;
                                    let step_h = (phase_hap_l.sin() * 0.78 * thud_env + noise * 0.28 * grit_env) * 0.92;
                                    let step_s = phase_spk.sin() * 0.20 * thud_env + noise * 0.14 * grit_env;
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

                    mgr.audio_pipe.push_usb_4ch_pcm(&bytes, true);
                    let target = Duration::from_micros(((chunk_idx + 1) as u64 * 32_000) / 3);
                    if let Some(rem) = target.checked_sub(start.elapsed()) {
                        thread::sleep(rem);
                    }
                }
                busy.store(false, Ordering::SeqCst);
                // Restore Windows UAC speaker volume & mute state cleanly after test ends
                if let Ok(mut g) = mgr.shared.lock() {
                    g.sent_audio_vol_mute = None;
                }
                let vol_mute = mgr
                    .virtual_pad
                    .lock()
                    .ok()
                    .and_then(|vp| vp.as_ref().map(|h| h.vds.speaker_volume_and_mute()));
                if let Some((vol, muted)) = vol_mute {
                    mgr.sync_speaker_volume_to_bt(vol, muted);
                }
            })
            .ok();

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
}
