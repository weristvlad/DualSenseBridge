#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

//! DualSenseBridge — Native Windows DualSense Bluetooth -> Virtual Composite USB Driver-App.
//! Minimalistic settings, hardware test, and system tray utility for native `libScePad` games.

mod bridge;
mod config;
mod i18n;
mod opus_dyn;
mod pad_canvas_win32;
mod pad_vector_data;
mod ui_win32;
mod updater;
mod win_audio;
mod win_hid;
mod win_system;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use dualsense_core::crc::{verify_crc, SEED_BT_OUTPUT};
use dualsense_usbip::{
    bt_feature_to_usb_feature, bt_input_0x31_to_usb_0x01, BridgeAudioPipeline, BtProtocolState,
    UsbIpServer, VirtualDualSense, VirtualDualSenseHooks,
};

use crate::bridge::BridgeManager;
use crate::config::BridgeSettings;
use crate::win_system::{
    disable_power_throttling, install_windows_drivers, is_start_with_windows_enabled,
    SingleInstanceGuard, WindowsDependencyStatus,
};

#[cfg(target_os = "windows")]
fn attach_parent_console_if_cli() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console_if_cli() {}

fn print_help() {
    println!(
        "DualSenseBridge v{} — Windows Bluetooth DualSense -> Virtual USB Driver\n\
         \n\
         Usage:\n\
         \tDualSenseBridge.exe                 Launch Settings window & System Tray\n\
         \tDualSenseBridge.exe --minimized     Start minimized in the System Tray\n\
         \tDualSenseBridge.exe --install-deps  Auto-install missing usbip-win2 & HidHide drivers\n\
         \tDualSenseBridge.exe --configure-audio  Configure Quadraphonic 4-ch audio & 100% mixer\n\
         \tDualSenseBridge.exe --cli           Run headless in terminal with live telemetry\n\
         \tDualSenseBridge.exe --selftest      Verify USB/IP, DualSense protocol & dependencies\n\
         \tDualSenseBridge.exe --version       Print version\n\
         \tDualSenseBridge.exe --help          Show this help\n",
        updater::APP_VERSION
    );
}

fn run_selftest() -> Result<(), String> {
    println!("=== DualSenseBridge Windows Driver Self-Test ===");

    // 1. Settings JSON roundtrip
    let mut cfg = BridgeSettings::default();
    cfg.haptics_gain = 1.35;
    cfg.bt_buffer_length = 56;
    cfg.trigger_power_cap = 1;
    let parsed = BridgeSettings::from_json(&cfg.to_json());
    if parsed != cfg {
        return Err("Settings JSON roundtrip mismatch".into());
    }
    println!("[PASS] Settings JSON persistence roundtrip");

    // 2. Synthetic MAC (0x09) + BT 0x31 -> USB 0x01 + Embedded 0x36 CRC check
    let mut bt_f09 = vec![0u8; 20];
    bt_f09[0] = 0x09;
    bt_f09[1..7].copy_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0x10]);
    let usb_f09 = bt_feature_to_usb_feature(0x09, &bt_f09, true);
    if usb_f09.len() != 20 || usb_f09[1] != 0xAB || (usb_f09[6] & 0x02) == 0 {
        return Err("Synthetic MAC transform failed".into());
    }
    println!("[PASS] Synthetic USB MAC (prevents Windows/Steam BT disconnect)");

    let mut bt_in = vec![0u8; 78];
    bt_in[0] = 0x31;
    bt_in[1] = 0x01; // Normal BT state packet tag (low nibble = 0x01)
    bt_in[2] = 0x80; // LX center
    bt_in[3] = 0xD4; // LY = 0xD4 (verify stick south is NOT mistaken for BT mic!)
    bt_in[4] = 0x80; // RX center
    bt_in[5] = 0x80; // RY center
    let usb_in = bt_input_0x31_to_usb_0x01(&bt_in)
        .ok_or_else(|| "BT 0x31 -> USB 0x01 failed".to_string())?;
    if usb_in[0] != 0x01 || usb_in[1] != 0x80 || usb_in[2] != 0xD4 {
        return Err("BT 0x31 -> USB 0x01 mapping incorrect".into());
    }

    // 3. Death Stranding 2 USB 0x02 adaptive trigger + lightbar -> PS5-native embedded 0x36
    let mut proto = BtProtocolState::new();
    let mut ds2_out = [0u8; 48];
    ds2_out[0] = 0x02;
    ds2_out[1] = 0x8F; // rumble + right/left triggers + audio control
    ds2_out[2] = 0x04; // LED control
    ds2_out[11] = 0x02; // Right trigger Weapon resistance
    ds2_out[12] = 0x20;
    ds2_out[13] = 0x80;
    ds2_out[14] = 0xFF;
    ds2_out[45] = 0xFF; // BB amber R
    ds2_out[46] = 0xA0; // BB amber G
    ds2_out[47] = 0x00; // BB amber B

    let opts = BridgeSettings::default().to_audio_options();
    let pkt36 = proto.build_bt_0x36_embedded_usb_state(
        &ds2_out,
        &opts,
        90,
        false,
        &[12i8; 64],
        Some(&[0x55u8; 200]),
    );
    if pkt36[0] != 0x36 || !verify_crc(SEED_BT_OUTPUT, &pkt36) {
        return Err("Embedded 0x36 CRC verification failed".into());
    }
    println!("[PASS] USB 0x02 adaptive triggers/LEDs -> embedded BT 0x36 (valid CRC-32)");

    // 4. 4-ch 48 kHz Audio -> 3 kHz HD Haptics pipeline
    let pipe = BridgeAudioPipeline::new(60, None);
    let mut pcm4 = Vec::<u8>::with_capacity(48 * 4 * 2 * 12); // 12 ms of 4-ch 48 kHz s16le audio
    for f in 0..(48 * 12) {
        let s = ((f as f32 * 0.15).sin() * 20000.0) as i16;
        pcm4.extend_from_slice(&0i16.to_le_bytes()); // Spk L
        pcm4.extend_from_slice(&0i16.to_le_bytes()); // Spk R
        pcm4.extend_from_slice(&s.to_le_bytes());    // Haptic L
        pcm4.extend_from_slice(&(-s).to_le_bytes()); // Haptic R
    }
    pipe.push_usb_4ch_pcm(&pcm4, true);
    let (hap, active) = pipe.pop_haptic_frame_64(1.0);
    if !active || hap.iter().all(|&x| x == 0) {
        return Err("4-ch -> 3 kHz HD Haptics downsampler produced silence".into());
    }
    println!("[PASS] 4-ch 48 kHz UAC 1.0 -> 3 kHz HD Haptics downsampler active");

    // 5. Loopback USB/IP 1.1.1 server + Virtual Composite DualSense handshake
    let captured_out = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let cap_clone = Arc::clone(&captured_out);
    let hooks = VirtualDualSenseHooks {
        get_feature: Box::new(move |id| if id == 0x09 { Some(usb_f09.clone()) } else { None }),
        set_feature: Box::new(|_, _| {}),
        output_report: Box::new(move |r| {
            cap_clone.lock().unwrap().push(r.to_vec());
        }),
        audio_out_4ch: Box::new(|_| {}),
        mic_in_2ch: Box::new(|b| b.fill(0)),
        volume_changed: Box::new(|_, _| {}),
        interface_changed: Box::new(|_, _| {}),
    };
    let vds = Arc::new(VirtualDualSense::new("1-1", false, hooks));
    let mut server = UsbIpServer::start(0, Arc::clone(&vds), |_| {}, |_| {})
        .map_err(|e| format!("UsbIpServer bind failed: {e}"))?;
    let addr = server.local_addr();

    let mut sock = TcpStream::connect(addr).map_err(|e| format!("TCP connect failed: {e}"))?;
    sock.set_read_timeout(Some(Duration::from_secs(2))).ok();
    // OP_REQ_DEVLIST
    let mut req = [0u8; 8];
    req[0..2].copy_from_slice(&0x0111u16.to_be_bytes());
    req[2..4].copy_from_slice(&0x8005u16.to_be_bytes());
    sock.write_all(&req).map_err(|e| e.to_string())?;
    let mut rep = [0u8; 12];
    sock.read_exact(&mut rep).map_err(|e| e.to_string())?;
    let num_devs = u32::from_be_bytes([rep[8], rep[9], rep[10], rep[11]]);
    if num_devs != 1 {
        return Err(format!("Expected 1 exported USB/IP DualSense, got {num_devs}"));
    }
    drop(sock);
    server.stop();
    println!("[PASS] USB/IP 1.1.1 Composite DualSense server ({addr}) exported 1 device");

    // 6. Probe Windows dependencies
    let deps = WindowsDependencyStatus::probe();
    println!(
        "[INFO] Dependencies -> usbip-win2: {} | HidHide: {} | opus.dll: {}",
        deps.usbip_exe
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "missing".into()),
        deps.hidhide_cli
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "not installed".into()),
        deps.opus_path.as_deref().unwrap_or("missing")
    );
    println!("=== Self-Test PASSED ===");
    Ok(())
}

fn run_cli(mgr: Arc<BridgeManager>) {
    println!("DualSenseBridge running in CLI mode (Ctrl+C to quit)...");
    let mut last_log_seq = 0u64;
    loop {
        let snap = mgr.snapshot();
        let (logs, next_seq) = mgr.recent_logs_since(last_log_seq);
        last_log_seq = next_seq;
        for line in logs {
            println!("[log] {line}");
        }

        println!(
            "[status] BT={} ({}) | Bat={:?}% | VirtualUSB={} | 4chAudio={} | Haptics={} | Spk={} | Poll={:.0}Hz | TxAvg={:.1}ms Peak={:.1}ms | In={} Out={} Aud={}",
            if snap.bt_connected { "CONNECTED" } else { "waiting" },
            snap.bt_mac,
            snap.battery_percent.unwrap_or(0),
            if snap.virtual_usb_attached { "ATTACHED" } else { "idle" },
            snap.audio_streaming,
            snap.haptics_active,
            snap.speaker_active,
            snap.bt_health.input_hz,
            snap.bt_health.avg_write_ms,
            snap.bt_health.peak_write_ms,
            snap.input_reports,
            snap.output_reports,
            snap.bt_audio_packets
        );
        thread::sleep(Duration::from_secs(2));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let is_help = args.iter().any(|a| a == "--help" || a == "-h");
    let is_version = args.iter().any(|a| a == "--version" || a == "-V");
    let is_selftest = args.iter().any(|a| a == "--selftest");
    let is_install_deps = args.iter().any(|a| a == "--install-deps");
    let is_configure_audio = args.iter().any(|a| a == "--configure-audio");
    let configure_audio_out = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| w[1].clone());
    let is_cli = args.iter().any(|a| a == "--cli" || a == "--headless");
    let start_minimized = args.iter().any(|a| a == "--minimized");

    if is_help || is_version || is_selftest || is_install_deps || is_configure_audio || is_cli {
        attach_parent_console_if_cli();
    }

    if is_version {
        println!("DualSenseBridge v{}", updater::APP_VERSION);
        return;
    }

    if is_help {
        print_help();
        return;
    }

    if is_install_deps {
        let deps = WindowsDependencyStatus::probe();
        let need_usbip = deps.usbip_exe.is_none();
        let need_hidhide = deps.hidhide_cli.is_none();
        match install_windows_drivers(need_usbip, need_hidhide) {
            Ok(out) => {
                println!("{}", out.message);
                if out.reboot_recommended {
                    std::process::exit(3010);
                }
            }
            Err(e) => {
                eprintln!("[FAIL] {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if is_configure_audio {
        let code = if configure_audio_out.is_none() {
            match win_audio::configure_dualsense_audio_with_uac(0) {
                Ok(summary) => {
                    println!("{summary}");
                    0
                }
                Err(e) => {
                    eprintln!("[FAIL] {e}");
                    1
                }
            }
        } else {
            match win_audio::configure_dualsense_audio_all() {
                Ok(res) if !res.needs_elevation => {
                    println!("{}", res.summary);
                    if let Some(ref path) = configure_audio_out {
                        let _ = std::fs::write(path, &res.summary);
                    }
                    0
                }
                Ok(res) => {
                    eprintln!("{}", res.summary);
                    if let Some(ref path) = configure_audio_out {
                        let _ = std::fs::write(path, &res.summary);
                    }
                    1
                }
                Err(e) => {
                    eprintln!("[FAIL] {e}");
                    if let Some(ref path) = configure_audio_out {
                        let _ = std::fs::write(path, &e);
                    }
                    1
                }
            }
        };
        std::process::exit(code);
    }

    if is_selftest {
        if let Err(e) = run_selftest() {
            eprintln!("[FAIL] {e}");
            std::process::exit(1);
        }
        return;
    }

    let _single_instance = match SingleInstanceGuard::acquire() {
        Some(g) => g,
        None => {
            if is_cli {
                eprintln!("Another DualSenseBridge instance is already running.");
            } else {
                ui_win32::focus_existing_window();
            }
            return;
        }
    };

    let mut settings = BridgeSettings::load();
    disable_power_throttling();
    if cfg!(target_os = "windows") {
        settings.start_with_windows = is_start_with_windows_enabled();
    }

    let mgr = BridgeManager::new(settings);
    mgr.start();

    if is_cli {
        run_cli(Arc::clone(&mgr));
    } else {
        ui_win32::run_settings_gui(Arc::clone(&mgr), start_minimized);
    }

    mgr.stop();
}
