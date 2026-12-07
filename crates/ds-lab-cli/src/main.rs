use std::collections::VecDeque;
use std::env;
use std::io::{self, Write};
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use dualsense_core::crc::{verify_crc, SEED_BT_FEATURE_GET};
use dualsense_core::reports::{
    classify_input_packet, parse_input_report, ChargingState, DualSenseInput, FirmwareInfo,
    HardwareInfo, ImuCalibration, IncomingPacketKind, LedBrightness, MultiPairingInfo,
    OutputReportCommand, PairingInfo, Transport, DUALSENSE_EDGE_PID, DUALSENSE_PID,
    FEATURE_BT_CONTROL, FEATURE_BT_CONTROL_SIZE, FEATURE_CALIBRATION, FEATURE_CALIBRATION_SIZE,
    FEATURE_FIRMWARE_INFO, FEATURE_FIRMWARE_INFO_SIZE, FEATURE_HARDWARE_INFO,
    FEATURE_HARDWARE_INFO_SIZE, FEATURE_MULTI_PAIRING, FEATURE_MULTI_PAIRING_SIZE,
    FEATURE_PAIRING_INFO, FEATURE_PAIRING_INFO_SIZE, REPORT_INPUT_BT, REPORT_INPUT_USB,
    REPORT_OUTPUT_BT, REPORT_OUTPUT_USB, SONY_VID,
};
use dualsense_core::triggers::TriggerEffect;

#[cfg(target_os = "macos")]
mod ffi {
    use core::ffi::c_void;

    extern "C" {
        pub fn ds_hid_open_first(
            out_pid: *mut u16,
            out_transport: *mut u8,
            out_name: *mut u8,
            name_cap: usize,
        ) -> *mut c_void;
        pub fn ds_hid_close(handle: *mut c_void);
        pub fn ds_hid_get_feature(
            handle: *mut c_void,
            report_id: u8,
            buf: *mut u8,
            len: usize,
        ) -> i32;
        pub fn ds_hid_set_output(
            handle: *mut c_void,
            report_id: u8,
            buf: *const u8,
            len: usize,
        ) -> i32;
        pub fn ds_hid_set_feature(
            handle: *mut c_void,
            report_id: u8,
            buf: *const u8,
            len: usize,
        ) -> i32;
        pub fn ds_hid_read_input(
            handle: *mut c_void,
            buf: *mut u8,
            cap: usize,
            timeout_ms: i32,
        ) -> i32;
    }
}

struct HidDevice {
    #[cfg(target_os = "macos")]
    handle: *mut core::ffi::c_void,
    pid: u16,
    transport: Transport,
    name: String,
    bt_seq: u8,
}

impl HidDevice {
    #[cfg(target_os = "macos")]
    fn open() -> Result<Self, String> {
        let mut pid: u16 = 0;
        let mut transport_raw: u8 = 0;
        let mut name_buf = [0u8; 128];

        let handle = unsafe {
            ffi::ds_hid_open_first(
                &mut pid,
                &mut transport_raw,
                name_buf.as_mut_ptr(),
                name_buf.len(),
            )
        };
        if handle.is_null() {
            return Err(
                "No Sony DualSense (054C:0CE6) or DualSense Edge (054C:0DF2) found via IOKit HID."
                    .to_string(),
            );
        }

        let name_len = name_buf
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_buf.len());
        let name = String::from_utf8_lossy(&name_buf[..name_len]).into_owned();

        let transport = match transport_raw {
            1 => Transport::Usb,
            2 => Transport::Bluetooth,
            _ => Transport::Unknown,
        };

        Ok(Self {
            handle,
            pid,
            transport,
            name,
            bt_seq: 0,
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn open() -> Result<Self, String> {
        Err("ds-lab-cli HID backend currently supports macOS (IOKit) only.".to_string())
    }

    fn is_bt(&self) -> bool {
        self.transport == Transport::Bluetooth
    }

    fn model_label(&self) -> &'static str {
        match self.pid {
            DUALSENSE_PID => "DualSense",
            DUALSENSE_EDGE_PID => "DualSense Edge",
            _ => "Unknown Sony Controller",
        }
    }

    fn transport_label(&self) -> &'static str {
        match self.transport {
            Transport::Usb => "USB",
            Transport::Bluetooth => "Bluetooth",
            Transport::Unknown => "Unknown",
        }
    }

    #[cfg(target_os = "macos")]
    fn get_feature(&self, report_id: u8, buf: &mut [u8]) -> Result<usize, String> {
        let rc = unsafe { ffi::ds_hid_get_feature(self.handle, report_id, buf.as_mut_ptr(), buf.len()) };
        if rc < 0 {
            Err(format!("GetFeature(0x{report_id:02X}) failed (IOReturn 0x{rc:08X})"))
        } else {
            Ok(rc as usize)
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn get_feature(&self, _report_id: u8, _buf: &mut [u8]) -> Result<usize, String> {
        Err("Unsupported OS".to_string())
    }

    #[cfg(target_os = "macos")]
    fn set_output(&self, report_id: u8, buf: &[u8]) -> Result<(), String> {
        let rc = unsafe { ffi::ds_hid_set_output(self.handle, report_id, buf.as_ptr(), buf.len()) };
        if rc < 0 {
            Err(format!("SetOutput(0x{report_id:02X}) failed (IOReturn 0x{rc:08X})"))
        } else {
            Ok(())
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn set_output(&self, _report_id: u8, _buf: &[u8]) -> Result<(), String> {
        Err("Unsupported OS".to_string())
    }

    #[cfg(target_os = "macos")]
    fn set_feature(&self, report_id: u8, buf: &[u8]) -> Result<(), String> {
        let rc = unsafe { ffi::ds_hid_set_feature(self.handle, report_id, buf.as_ptr(), buf.len()) };
        if rc < 0 {
            Err(format!("SetFeature(0x{report_id:02X}) failed (IOReturn 0x{rc:08X})"))
        } else {
            Ok(())
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn set_feature(&self, _report_id: u8, _buf: &[u8]) -> Result<(), String> {
        Err("Unsupported OS".to_string())
    }

    #[cfg(target_os = "macos")]
    fn read_input(&self, buf: &mut [u8], timeout_ms: i32) -> Result<usize, String> {
        let rc = unsafe { ffi::ds_hid_read_input(self.handle, buf.as_mut_ptr(), buf.len(), timeout_ms) };
        if rc == -2 {
            Err("Controller disconnected".to_string())
        } else if rc < 0 {
            Err(format!("ReadInput failed ({rc})"))
        } else {
            Ok(rc as usize)
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn read_input(&self, _buf: &mut [u8], _timeout_ms: i32) -> Result<usize, String> {
        Err("Unsupported OS".to_string())
    }

    fn send_command(&mut self, cmd: &OutputReportCommand) -> Result<(), String> {
        if self.is_bt() {
            let pkt = cmd.encode_bt(self.bt_seq);
            self.bt_seq = (self.bt_seq + 1) & 0x0F;
            self.set_output(REPORT_OUTPUT_BT, &pkt)
        } else {
            let pkt = cmd.encode_usb();
            self.set_output(REPORT_OUTPUT_USB, &pkt)
        }
    }

    /// Reading Feature Report 0x05 over Bluetooth switches the controller from
    /// 10-byte Simple `0x01` mode into 78-byte Enhanced `0x31` mode.
    fn unlock_bt_enhanced(&self) -> Option<ImuCalibration> {
        if !self.is_bt() {
            return None;
        }
        let mut buf = [0u8; FEATURE_CALIBRATION_SIZE];
        match self.get_feature(FEATURE_CALIBRATION, &mut buf) {
            Ok(n) => ImuCalibration::parse(&buf[..n], true),
            Err(e) => {
                eprintln!("warn: failed reading Feature 0x05 to unlock BT enhanced mode: {e}");
                None
            }
        }
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if !self.handle.is_null() {
            unsafe { ffi::ds_hid_close(self.handle) };
            self.handle = core::ptr::null_mut();
        }
    }
}

fn fmt_mac(mac: &[u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

fn crc_badge(is_bt: bool, crc_valid: bool) -> &'static str {
    if !is_bt {
        "USB (no CRC)"
    } else if crc_valid {
        "BT CRC OK"
    } else {
        "BT CRC FAIL"
    }
}

fn dump_hex_ascii(data: &[u8]) {
    for (row_idx, chunk) in data.chunks(16).enumerate() {
        let offset = row_idx * 16;
        print!("  {offset:04X}: ");
        for i in 0..16 {
            if i < chunk.len() {
                print!("{:02X} ", chunk[i]);
            } else {
                print!("   ");
            }
            if i == 7 {
                print!(" ");
            }
        }
        print!(" |");
        for &b in chunk {
            let ch = if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '.'
            };
            print!("{ch}");
        }
        println!("|");
    }
}

fn print_device_banner(dev: &HidDevice) {
    println!(
        "Connected: {} ({}) | VID:PID {:04X}:{:04X} | Transport: {}",
        dev.name,
        dev.model_label(),
        SONY_VID,
        dev.pid,
        dev.transport_label()
    );
}

fn cmd_info(dev: &HidDevice) -> Result<(), String> {
    print_device_banner(dev);
    let is_bt = dev.is_bt();
    println!("{}", "=".repeat(72));

    // 0x20 Firmware Info
    let mut fw_buf = [0u8; FEATURE_FIRMWARE_INFO_SIZE];
    match dev.get_feature(FEATURE_FIRMWARE_INFO, &mut fw_buf) {
        Ok(n) => {
            if let Some(fw) = FirmwareInfo::parse(&fw_buf[..n], is_bt) {
                println!(
                    "[Feature 0x20] Firmware Info [{}]",
                    crc_badge(is_bt, fw.crc_valid)
                );
                println!(
                    "  Build Date / Time : {} {}",
                    fw.build_date_str(),
                    fw.build_time_str()
                );
                println!(
                    "  FW Type / Series  : 0x{:04X} / 0x{:04X}",
                    fw.fw_type, fw.sw_series
                );
                println!("  Hardware Info     : 0x{:08X}", fw.hardware_info);
                println!(
                    "  Main FW Version   : 0x{:08X} (update 0x{:04X})",
                    fw.main_fw_version, fw.update_version
                );
                println!(
                    "  SBL / Venom / DSP : 0x{:08X} / 0x{:08X} / 0x{:08X}",
                    fw.sbl_fw_version, fw.venom_fw_version, fw.dsp_fw_version
                );
            } else {
                println!("[Feature 0x20] Firmware Info: parse failed ({n} bytes)");
            }
        }
        Err(e) => println!("[Feature 0x20] Firmware Info: {e}"),
    }

    // 0x22 Hardware Info
    let mut hw_buf = [0u8; FEATURE_HARDWARE_INFO_SIZE];
    match dev.get_feature(FEATURE_HARDWARE_INFO, &mut hw_buf) {
        Ok(n) => {
            if let Some(hw) = HardwareInfo::parse(&hw_buf[..n], is_bt) {
                println!(
                    "[Feature 0x22] Hardware Info [{}]",
                    crc_badge(is_bt, hw.crc_valid)
                );
                let board = hw.board_id_str();
                println!(
                    "  PCB / Board ID    : {}",
                    if board.is_empty() { "<none>" } else { board }
                );
                println!("  Controller MAC    : {}", fmt_mac(&hw.controller_mac));
                println!(
                    "  FW Type / HW Info : 0x{:04X} / 0x{:08X}",
                    hw.fw_type, hw.hardware_info
                );
                println!("  Main FW Version   : 0x{:08X}", hw.main_fw_version);
            } else {
                println!("[Feature 0x22] Hardware Info: parse failed ({n} bytes)");
            }
        }
        Err(e) => println!("[Feature 0x22] Hardware Info: {e}"),
    }

    // 0x09 Active Pairing Info
    let mut pair_buf = [0u8; FEATURE_PAIRING_INFO_SIZE];
    match dev.get_feature(FEATURE_PAIRING_INFO, &mut pair_buf) {
        Ok(n) => {
            if let Some(p) = PairingInfo::parse(&pair_buf[..n], is_bt) {
                println!(
                    "[Feature 0x09] Active Pairing Info [{}]",
                    crc_badge(is_bt, p.crc_valid)
                );
                println!("  Controller MAC    : {}", fmt_mac(&p.controller_mac));
                println!("  Paired Host MAC   : {}", fmt_mac(&p.host_mac));
                println!(
                    "  Device Class      : {:02X}:{:02X}:{:02X}",
                    p.device_class[0], p.device_class[1], p.device_class[2]
                );
            } else {
                println!("[Feature 0x09] Active Pairing Info: parse failed ({n} bytes)");
            }
        }
        Err(e) => println!("[Feature 0x09] Active Pairing Info: {e}"),
    }

    // 0x0B 4-Device Multi-Pairing Slots
    let mut mp_buf = [0u8; FEATURE_MULTI_PAIRING_SIZE];
    match dev.get_feature(FEATURE_MULTI_PAIRING, &mut mp_buf) {
        Ok(n) => {
            if let Some(mp) = MultiPairingInfo::parse(&mp_buf[..n], is_bt) {
                println!(
                    "[Feature 0x0B] 4-Device Multi-Pairing Slots [{}]",
                    crc_badge(is_bt, mp.crc_valid)
                );
                println!("  Controller MAC    : {}", fmt_mac(&mp.controller_mac));
                let labels = ["△ (Triangle)", "○ (Circle)  ", "✕ (Cross)   ", "□ (Square)  "];
                for slot in &mp.slots {
                    let label = labels.get(slot.slot_index as usize).copied().unwrap_or("Slot");
                    let mac_str = if slot.is_paired {
                        fmt_mac(&slot.host_mac)
                    } else {
                        "<empty>          ".to_string()
                    };
                    println!(
                        "  Slot {} [{}] : {} (flags=0x{:02X})",
                        slot.slot_index, label, mac_str, slot.flags
                    );
                }
            } else {
                println!("[Feature 0x0B] Multi-Pairing: parse failed ({n} bytes)");
            }
        }
        Err(e) => println!("[Feature 0x0B] Multi-Pairing (FW 0641+): unavailable ({e})"),
    }

    // 0x05 IMU Calibration
    let mut cal_buf = [0u8; FEATURE_CALIBRATION_SIZE];
    match dev.get_feature(FEATURE_CALIBRATION, &mut cal_buf) {
        Ok(n) => {
            if let Some(cal) = ImuCalibration::parse(&cal_buf[..n], is_bt) {
                println!(
                    "[Feature 0x05] Factory IMU Calibration [{}]",
                    crc_badge(is_bt, cal.crc_valid)
                );
                println!("  Gyro Bias  [P,Y,R]: {:?}", cal.gyro_bias);
                println!("  Gyro +     [P,Y,R]: {:?}", cal.gyro_plus);
                println!("  Gyro -     [P,Y,R]: {:?}", cal.gyro_minus);
                println!(
                    "  Gyro Speed +/-    : {} / {}",
                    cal.gyro_speed_plus, cal.gyro_speed_minus
                );
                println!(
                    "  Gyro Scale (dps)  : [{:.6}, {:.6}, {:.6}]",
                    cal.gyro_scale[0], cal.gyro_scale[1], cal.gyro_scale[2]
                );
                println!("  Accel +    [X,Y,Z]: {:?}", cal.accel_plus);
                println!("  Accel -    [X,Y,Z]: {:?}", cal.accel_minus);
                println!(
                    "  Accel Bias        : [{:.2}, {:.2}, {:.2}]",
                    cal.accel_bias[0], cal.accel_bias[1], cal.accel_bias[2]
                );
                println!(
                    "  Accel Scale (g)   : [{:.7}, {:.7}, {:.7}]",
                    cal.accel_scale[0], cal.accel_scale[1], cal.accel_scale[2]
                );
            } else {
                println!("[Feature 0x05] IMU Calibration: parse failed ({n} bytes)");
            }
        }
        Err(e) => println!("[Feature 0x05] IMU Calibration: {e}"),
    }

    Ok(())
}

fn cmd_features(dev: &HidDevice) -> Result<(), String> {
    print_device_banner(dev);
    let is_bt = dev.is_bt();

    let reports: &[(u8, usize, &str)] = &[
        (FEATURE_CALIBRATION, FEATURE_CALIBRATION_SIZE, "IMU Calibration"),
        (FEATURE_BT_CONTROL, FEATURE_BT_CONTROL_SIZE, "BT Control / Status"),
        (FEATURE_PAIRING_INFO, FEATURE_PAIRING_INFO_SIZE, "Active Pairing Info"),
        (FEATURE_MULTI_PAIRING, FEATURE_MULTI_PAIRING_SIZE, "Multi-Pairing Slots"),
        (FEATURE_FIRMWARE_INFO, FEATURE_FIRMWARE_INFO_SIZE, "Firmware Metadata"),
        (FEATURE_HARDWARE_INFO, FEATURE_HARDWARE_INFO_SIZE, "Hardware PCB Info"),
    ];

    let mut buf = [0u8; 128];
    for &(id, expected_len, label) in reports {
        let cap = expected_len.min(buf.len());
        buf[..cap].fill(0);
        println!("\n--- Feature Report 0x{id:02X}: {label} (expected {expected_len}B) ---");
        match dev.get_feature(id, &mut buf[..cap]) {
            Ok(n) => {
                let crc_note = if is_bt && n >= 5 {
                    if verify_crc(SEED_BT_FEATURE_GET, &buf[..n]) {
                        "BT CRC OK"
                    } else {
                        "BT CRC FAIL"
                    }
                } else if is_bt {
                    "too short for CRC"
                } else {
                    "USB (no CRC)"
                };
                println!("  Read {n} bytes [{crc_note}]:");
                dump_hex_ascii(&buf[..n]);
            }
            Err(e) => println!("  Error: {e}"),
        }
    }
    Ok(())
}

fn dpad_name(dpad: u8) -> &'static str {
    match dpad {
        0 => "N",
        1 => "NE",
        2 => "E",
        3 => "SE",
        4 => "S",
        5 => "SW",
        6 => "W",
        7 => "NW",
        _ => "-",
    }
}

fn format_buttons(mask: u32) -> String {
    const NAMES: &[(u32, &str)] = &[
        (1 << 0, "Sq"),
        (1 << 1, "Cr"),
        (1 << 2, "Ci"),
        (1 << 3, "Tr"),
        (1 << 4, "L1"),
        (1 << 5, "R1"),
        (1 << 6, "L2d"),
        (1 << 7, "R2d"),
        (1 << 8, "Create"),
        (1 << 9, "Opt"),
        (1 << 10, "L3"),
        (1 << 11, "R3"),
        (1 << 12, "PS"),
        (1 << 13, "TP"),
        (1 << 14, "Mute"),
        (1 << 15, "Fn1"),
        (1 << 16, "Fn2"),
        (1 << 17, "LPad"),
        (1 << 18, "RPad"),
    ];
    let mut out = String::new();
    for &(bit, label) in NAMES {
        if (mask & bit) != 0 {
            if !out.is_empty() {
                out.push('+');
            }
            out.push_str(label);
        }
    }
    if out.is_empty() {
        out.push('-');
    }
    out
}

fn charging_label(state: u8) -> &'static str {
    match ChargingState::from_nibble(state) {
        ChargingState::Discharging => "Dischg",
        ChargingState::Charging => "Chg",
        ChargingState::Full => "Full",
        ChargingState::AbnormalVoltageOrTemp => "AbnV/T",
        ChargingState::TemperatureError => "TempErr",
        ChargingState::ChargingError => "ChgErr",
        ChargingState::Unknown => "Unk",
    }
}

fn significant_ui_change(a: &DualSenseInput, b: &DualSenseInput) -> bool {
    a.buttons != b.buttons
        || a.dpad != b.dpad
        || a.l2_force_status != b.l2_force_status
        || a.r2_force_status != b.r2_force_status
        || a.l2_stop_location != b.l2_stop_location
        || a.r2_stop_location != b.r2_stop_location
        || a.l2_active_effect != b.l2_active_effect
        || a.r2_active_effect != b.r2_active_effect
        || a.touch[0].active != b.touch[0].active
        || a.touch[1].active != b.touch[1].active
        || a.headphone_plugged != b.headphone_plugged
        || a.mic_plugged != b.mic_plugged
        || a.mic_muted_hw != b.mic_muted_hw
        || a.battery_percent != b.battery_percent
        || a.charging_state != b.charging_state
}

fn print_monitor_line(in_rep: &DualSenseInput, is_bt: bool) {
    let t0 = if in_rep.touch[0].active {
        format!("#{}({},{})", in_rep.touch[0].tracking_id, in_rep.touch[0].x, in_rep.touch[0].y)
    } else {
        "-".to_string()
    };
    let t1 = if in_rep.touch[1].active {
        format!("#{}({},{})", in_rep.touch[1].tracking_id, in_rep.touch[1].x, in_rep.touch[1].y)
    } else {
        "-".to_string()
    };

    let crc_tag = if is_bt && in_rep.is_enhanced {
        if in_rep.crc_valid { "OK" } else { "FAIL" }
    } else {
        "N/A"
    };

    println!(
        "id=0x{:02X} seq={:3} crc={} | L({:3},{:3}) R({:3},{:3}) L2={:3} R2={:3} | D={:<2} B=[{}] | T0={} T1={} | G=[{:6},{:6},{:6}] A=[{:6},{:6},{:6}] {}C | TrigF[L:e{}/s{}/p{} R:e{}/s{}/p{}] | Bat={}%({} r{}) Jack[HP:{} MIC:{} MUTE:{} USBD:{} USBP:{}]",
        in_rep.report_id,
        in_rep.seq_number,
        crc_tag,
        in_rep.lx,
        in_rep.ly,
        in_rep.rx,
        in_rep.ry,
        in_rep.l2,
        in_rep.r2,
        dpad_name(in_rep.dpad),
        format_buttons(in_rep.buttons),
        t0,
        t1,
        in_rep.gyro_raw[0],
        in_rep.gyro_raw[1],
        in_rep.gyro_raw[2],
        in_rep.accel_raw[0],
        in_rep.accel_raw[1],
        in_rep.accel_raw[2],
        in_rep.sensor_temp,
        in_rep.l2_active_effect,
        in_rep.l2_force_status,
        in_rep.l2_stop_location,
        in_rep.r2_active_effect,
        in_rep.r2_force_status,
        in_rep.r2_stop_location,
        in_rep.battery_percent,
        charging_label(in_rep.charging_state),
        in_rep.battery_raw_level,
        u8::from(in_rep.headphone_plugged),
        u8::from(in_rep.mic_plugged),
        u8::from(in_rep.mic_muted_hw),
        u8::from(in_rep.usb_data_connected),
        u8::from(in_rep.usb_power_connected),
    );
}

fn cmd_monitor(dev: &HidDevice, duration_sec: Option<f64>) -> Result<(), String> {
    print_device_banner(dev);
    let _cal = dev.unlock_bt_enhanced();
    println!(
        "Monitoring input stream{} (Ctrl-C to stop)...",
        duration_sec
            .map(|s| format!(" for {s:.1}s"))
            .unwrap_or_default()
    );

    let start = Instant::now();
    let deadline = duration_sec.map(|s| start + Duration::from_secs_f64(s.max(0.0)));
    let mut buf = [0u8; 256];
    let mut last_printed = Instant::now() - Duration::from_secs(1);
    let mut prev_state: Option<DualSenseInput> = None;

    loop {
        if let Some(dl) = deadline {
            if Instant::now() >= dl {
                break;
            }
        }
        let n = dev.read_input(&mut buf, 100)?;
        if n == 0 {
            continue;
        }
        let pkt = &buf[..n];
        if classify_input_packet(pkt, dev.transport) != IncomingPacketKind::State {
            continue;
        }
        let Some(parsed) = parse_input_report(pkt, dev.transport) else {
            continue;
        };

        let force_print = prev_state
            .as_ref()
            .map(|p| significant_ui_change(p, &parsed))
            .unwrap_or(true);

        if force_print || last_printed.elapsed() >= Duration::from_millis(50) {
            print_monitor_line(&parsed, dev.is_bt());
            last_printed = Instant::now();
            prev_state = Some(parsed);
        }
    }
    Ok(())
}

fn is_motion_or_counter_offset(report_id: u8, len: usize, off: usize) -> bool {
    if report_id == REPORT_INPUT_USB && len >= 64 {
        // USB 0x01: byte 0 is report_id, payload p = raw[1..64]
        // p[6] = raw[7] seq_number, p[11..31] = raw[12..32] counter+gyro+accel+sensor_ts,
        // p[48..52] = raw[49..53] device_timestamp
        off == 7 || (12..32).contains(&off) || (49..53).contains(&off)
    } else if report_id == REPORT_INPUT_BT && len >= 78 {
        // BT 0x31: byte 0 is report_id, byte 1 is bt_seq/tag, payload p = raw[2..65]
        // raw[8] seq_number, raw[13..33] counter+gyro+accel+sensor_ts,
        // raw[50..54] device_timestamp, raw[74..78] CRC-32
        off == 8 || (13..33).contains(&off) || (50..54).contains(&off) || (74..78).contains(&off)
    } else {
        false
    }
}

fn cmd_hex_diff(
    dev: &HidDevice,
    duration_sec: Option<f64>,
    mask_motion: bool,
) -> Result<(), String> {
    print_device_banner(dev);
    let _ = dev.unlock_bt_enhanced();
    println!(
        "Capturing baseline Input Report{} (mask_motion={})...",
        duration_sec
            .map(|s| format!(" for {s:.1}s"))
            .unwrap_or_default(),
        mask_motion
    );

    let mut buf = [0u8; 256];
    let baseline: Vec<u8> = loop {
        let n = dev.read_input(&mut buf, 2000)?;
        if n == 0 {
            return Err("Timed out waiting for baseline input report".to_string());
        }
        let pkt = &buf[..n];
        if classify_input_packet(pkt, dev.transport) == IncomingPacketKind::State {
            break pkt.to_vec();
        }
    };

    println!("Baseline captured ({} bytes, report 0x{:02X}):", baseline.len(), baseline[0]);
    dump_hex_ascii(&baseline);
    println!("Watching for changed offsets relative to baseline (Ctrl-C to stop)...");

    let start = Instant::now();
    let deadline = duration_sec.map(|s| start + Duration::from_secs_f64(s.max(0.0)));
    let mut last_snapshot = baseline.clone();
    let mut last_print = Instant::now() - Duration::from_secs(1);

    loop {
        if let Some(dl) = deadline {
            if Instant::now() >= dl {
                break;
            }
        }
        let n = dev.read_input(&mut buf, 100)?;
        if n == 0 {
            continue;
        }
        let cur = &buf[..n];
        if classify_input_packet(cur, dev.transport) != IncomingPacketKind::State {
            continue;
        }
        if cur.len() != baseline.len() {
            println!(
                "[+{:6.3}s] report len changed {} -> {} (id=0x{:02X})",
                start.elapsed().as_secs_f64(),
                baseline.len(),
                cur.len(),
                cur[0]
            );
            continue;
        }

        let mut changed_vs_base = Vec::new();
        let mut non_motion_changed_since_last = false;
        let mut any_changed_since_last = false;

        for i in 0..cur.len() {
            if mask_motion && is_motion_or_counter_offset(cur[0], cur.len(), i) {
                continue;
            }
            if cur[i] != baseline[i] {
                changed_vs_base.push((i, baseline[i], cur[i]));
            }
            if cur[i] != last_snapshot[i] {
                any_changed_since_last = true;
                if !is_motion_or_counter_offset(cur[0], cur.len(), i) {
                    non_motion_changed_since_last = true;
                }
            }
        }

        if !any_changed_since_last {
            continue;
        }

        let allow_print =
            non_motion_changed_since_last || last_print.elapsed() >= Duration::from_millis(120);
        if !allow_print {
            continue;
        }

        if changed_vs_base.is_empty() {
            println!("[+{:6.3}s] (returned to baseline)", start.elapsed().as_secs_f64());
        } else {
            let mut parts = Vec::with_capacity(changed_vs_base.len());
            for (off, base_b, cur_b) in changed_vs_base {
                parts.push(format!("{off:02}(0x{off:02X}):{base_b:02X}->{cur_b:02X}"));
            }
            println!("[+{:6.3}s] {}", start.elapsed().as_secs_f64(), parts.join("  "));
        }

        last_snapshot.copy_from_slice(cur);
        last_print = Instant::now();
    }
    Ok(())
}

fn cmd_poll_bench(dev: &mut HidDevice, duration_sec: f64) -> Result<(), String> {
    print_device_banner(dev);
    let _ = dev.unlock_bt_enhanced();
    println!("Running HID polling & round-trip echo benchmark for {duration_sec:.2}s...");

    let start = Instant::now();
    let deadline = start + Duration::from_secs_f64(duration_sec.max(0.2));

    let mut buf = [0u8; 256];
    let mut state_pkts: u64 = 0;
    let mut opus_pkts: u64 = 0;
    let mut unknown_pkts: u64 = 0;
    let mut crc_ok: u64 = 0;
    let mut crc_fail: u64 = 0;

    let mut prev_state_ts: Option<Instant> = None;
    let mut min_dt_ms = f64::INFINITY;
    let mut max_dt_ms = 0.0f64;
    let mut sum_dt_ms = 0.0f64;
    let mut dt_count: u64 = 0;

    let mut next_probe_id: u32 = 1;
    let mut pending_probes: VecDeque<(u32, Instant)> = VecDeque::new();
    let mut last_probe_sent = Instant::now() - Duration::from_millis(50);
    let mut echo_count: u64 = 0;
    let mut echo_min_ms = f64::INFINITY;
    let mut echo_max_ms = 0.0f64;
    let mut echo_sum_ms = 0.0f64;

    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }

        // Periodically send a silent host_timestamp probe (~40 Hz) to measure echo RTT
        if now.duration_since(last_probe_sent) >= Duration::from_millis(25) {
            let token = next_probe_id;
            next_probe_id = next_probe_id.wrapping_add(1).max(1);
            let cmd = OutputReportCommand {
                host_timestamp: token,
                ..Default::default()
            };
            if dev.send_command(&cmd).is_ok() {
                if pending_probes.len() >= 64 {
                    pending_probes.pop_front();
                }
                pending_probes.push_back((token, Instant::now()));
            }
            last_probe_sent = now;
        }

        let rem_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(50) as i32;
        let n = dev.read_input(&mut buf, rem_ms.max(1))?;
        if n == 0 {
            continue;
        }
        let recv_ts = Instant::now();
        let pkt = &buf[..n];

        match classify_input_packet(pkt, dev.transport) {
            IncomingPacketKind::State => {
                state_pkts += 1;
                if let Some(prev) = prev_state_ts {
                    let dt_ms = recv_ts.duration_since(prev).as_secs_f64() * 1000.0;
                    if dt_ms < min_dt_ms {
                        min_dt_ms = dt_ms;
                    }
                    if dt_ms > max_dt_ms {
                        max_dt_ms = dt_ms;
                    }
                    sum_dt_ms += dt_ms;
                    dt_count += 1;
                }
                prev_state_ts = Some(recv_ts);

                if let Some(parsed) = parse_input_report(pkt, dev.transport) {
                    if dev.is_bt() && parsed.is_enhanced {
                        if parsed.crc_valid {
                            crc_ok += 1;
                        } else {
                            crc_fail += 1;
                        }
                    }
                    let echo = parsed.host_timestamp_echo;
                    if echo != 0 {
                        if let Some(pos) = pending_probes.iter().position(|&(id, _)| id == echo) {
                            let (_, sent_at) = pending_probes[pos];
                            let rtt_ms = recv_ts.duration_since(sent_at).as_secs_f64() * 1000.0;
                            if rtt_ms < echo_min_ms {
                                echo_min_ms = rtt_ms;
                            }
                            if rtt_ms > echo_max_ms {
                                echo_max_ms = rtt_ms;
                            }
                            echo_sum_ms += rtt_ms;
                            echo_count += 1;
                            // Drop matched & any older probes so each token is counted once
                            pending_probes.drain(..=pos);
                        }
                    }
                }
            }
            IncomingPacketKind::BtMicOpus => opus_pkts += 1,
            IncomingPacketKind::Unknown => unknown_pkts += 1,
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    let hz = if elapsed > 0.0 {
        state_pkts as f64 / elapsed
    } else {
        0.0
    };

    println!("\n=== Poll Benchmark Results ===");
    println!("  Elapsed             : {elapsed:.3} s");
    println!(
        "  Packets             : {state_pkts} state ({hz:.2} Hz), {opus_pkts} BT-mic-opus, {unknown_pkts} unknown"
    );
    if dt_count > 0 {
        let avg_dt = sum_dt_ms / dt_count as f64;
        println!(
            "  Inter-Packet (ms)   : min={min_dt_ms:.3}  avg={avg_dt:.3}  max={max_dt_ms:.3}"
        );
    } else {
        println!("  Inter-Packet (ms)   : insufficient packets");
    }

    if dev.is_bt() {
        let total_crc = crc_ok + crc_fail;
        let pct = if total_crc > 0 {
            (crc_ok as f64 / total_crc as f64) * 100.0
        } else {
            0.0
        };
        println!("  BT Input CRC-32     : {crc_ok}/{total_crc} valid ({pct:.2}%), {crc_fail} failed");
    } else {
        println!("  Input CRC-32        : N/A (USB transport)");
    }

    if echo_count > 0 {
        let echo_avg = echo_sum_ms / echo_count as f64;
        println!(
            "  Host Echo RTT (ms)  : min={echo_min_ms:.3}  avg={echo_avg:.3}  max={echo_max_ms:.3} ({echo_count} samples)"
        );
    } else {
        println!("  Host Echo RTT (ms)  : no echoed host_timestamp samples observed");
    }

    Ok(())
}

fn cmd_keepalive(dev: &mut HidDevice, interval_sec: f64) -> Result<(), String> {
    print_device_banner(dev);
    if !dev.is_bt() {
        println!("Note: device is connected via USB; sending lightweight 0x02 pings anyway.");
    }
    let interval = Duration::from_secs_f64(interval_sec.max(0.2));
    println!(
        "Sending keep-alive pings every {:.2}s (Ctrl-C to stop)...",
        interval.as_secs_f64()
    );

    let start = Instant::now();
    let mut counter: u32 = 1;
    loop {
        let ts = (start.elapsed().as_millis() & 0xFFFF_FFFF) as u32;
        let cmd = OutputReportCommand {
            host_timestamp: ts,
            ..Default::default()
        };
        let seq_used = dev.bt_seq;
        dev.send_command(&cmd)?;
        println!(
            "[+{:7.2}s] ping #{counter} sent ({}, seq={seq_used}, ts=0x{ts:08X})",
            start.elapsed().as_secs_f64(),
            if dev.is_bt() { "BT 0x31" } else { "USB 0x02" }
        );
        let _ = io::stdout().flush();
        counter += 1;
        thread::sleep(interval);
    }
}

fn parse_u8_auto(s: &str) -> Result<u8, String> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).map_err(|_| format!("invalid hex byte: '{s}'"))
    } else if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        u8::from_str_radix(bin, 2).map_err(|_| format!("invalid binary byte: '{s}'"))
    } else {
        s.parse::<u8>().map_err(|_| format!("invalid u8 value: '{s}'"))
    }
}

fn cmd_leds(dev: &mut HidDevice, args: &[String]) -> Result<(), String> {
    if args.len() < 3 || args.len() > 4 {
        return Err("Usage: leds <r> <g> <b> [player_mask]".to_string());
    }
    let r = parse_u8_auto(&args[0])?;
    let g = parse_u8_auto(&args[1])?;
    let b = parse_u8_auto(&args[2])?;
    let player_mask = if args.len() == 4 {
        Some(parse_u8_auto(&args[3])? & 0x3F)
    } else {
        None
    };

    print_device_banner(dev);

    // Over Bluetooth, DualSense starts in pulse animation until lightbar_setup=0x02 (LightOut)
    // unlocks direct RGB control.
    if dev.is_bt() {
        let mut unlock = OutputReportCommand::default();
        unlock.update_lightbar_setup = true;
        unlock.lightbar_setup = 0x02;
        unlock.update_lightbar = true;
        unlock.lightbar_r = r;
        unlock.lightbar_g = g;
        unlock.lightbar_b = b;
        if let Some(mask) = player_mask {
            unlock.update_player_leds = true;
            unlock.player_leds = mask;
            unlock.led_brightness = LedBrightness::High;
        }
        dev.send_command(&unlock)?;
        thread::sleep(Duration::from_millis(20));
    }

    let mut cmd = OutputReportCommand::default();
    cmd.update_lightbar = true;
    cmd.lightbar_r = r;
    cmd.lightbar_g = g;
    cmd.lightbar_b = b;
    if let Some(mask) = player_mask {
        cmd.update_player_leds = true;
        cmd.player_leds = mask;
        cmd.led_brightness = LedBrightness::High;
    }
    dev.send_command(&cmd)?;

    match player_mask {
        Some(mask) => println!(
            "Applied Lightbar RGB=({r}, {g}, {b}) and Player LEDs mask=0x{mask:02X} (0b{mask:05b})."
        ),
        None => println!("Applied Lightbar RGB=({r}, {g}, {b})."),
    }
    Ok(())
}

fn cmd_triggers(dev: &mut HidDevice, args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("Usage: triggers <off|weapon|feedback|bow|vibe>".to_string());
    }
    let preset = args[0].to_ascii_lowercase();
    let effect = match preset.as_str() {
        "off" => TriggerEffect::Off,
        "weapon" => TriggerEffect::Weapon {
            start: 2,
            end: 5,
            strength: 8,
        },
        "feedback" => TriggerEffect::Feedback {
            position: 2,
            strength: 6,
        },
        "bow" => TriggerEffect::Bow {
            start: 1,
            end: 6,
            strength: 6,
            snap_force: 8,
        },
        "vibe" => TriggerEffect::Vibration {
            position: 2,
            amplitude: 7,
            frequency: 35,
        },
        _ => {
            return Err(format!(
                "Unknown trigger preset '{}'. Expected: off | weapon | feedback | bow | vibe",
                args[0]
            ))
        }
    };

    print_device_banner(dev);

    let mut cmd = OutputReportCommand::default();
    cmd.update_l2_trigger = true;
    cmd.l2_trigger = effect;
    cmd.update_r2_trigger = true;
    cmd.r2_trigger = effect;
    dev.send_command(&cmd)?;

    let encoded = effect.encode();
    let hex: Vec<String> = encoded.iter().map(|b| format!("{b:02X}")).collect();
    println!("Applied trigger preset '{preset}' to L2 & R2.");
    println!("  11-byte block: [{}]", hex.join(" "));
    Ok(())
}

fn cmd_power_off(dev: &mut HidDevice) -> Result<(), String> {
    print_device_banner(dev);
    let mut dim = OutputReportCommand::default();
    dim.update_l2_trigger = true;
    dim.l2_trigger = TriggerEffect::Off;
    dim.update_r2_trigger = true;
    dim.r2_trigger = TriggerEffect::Off;
    dim.update_lightbar = true;
    dim.lightbar_r = 0;
    dim.lightbar_g = 0;
    dim.lightbar_b = 0;
    dim.update_player_leds = true;
    dim.player_leds = 0x20;
    dim.update_mute_led = true;
    dim.mute_led = dualsense_core::reports::MuteLedMode::Off;
    dim.update_power_save = true;
    dim.power_save_flags = 0xF0;
    let _ = dev.send_command(&dim);

    let feat = dualsense_core::reports::encode_power_off_feature_0x08();
    dev.set_feature(FEATURE_BT_CONTROL, &feat)?;
    println!("Sent Bluetooth Power-Off Feature Report 0x08 (CRC seed 0x53). Controller powering off.");
    Ok(())
}

fn print_usage() {
    eprintln!("ds-lab-cli - DualSense HID Reverse-Engineering & Diagnostics Workbench");
    eprintln!();
    eprintln!("USAGE:");
    eprintln!("  ds-lab-cli <COMMAND> [ARGS]");
    eprintln!();
    eprintln!("COMMANDS:");
    eprintln!("  info                             Read & parse Feature Reports 0x05, 0x09, 0x0B, 0x20, 0x22");
    eprintln!("  features                         Dump raw hex + ASCII of safe Feature Reports (0x05..0x22)");
    eprintln!("  monitor [seconds]                Live parsed stream of inputs, touch, IMU, triggers, power");
    eprintln!("  hex-diff [seconds] [--mask-motion]  Capture baseline Input Report & print changed offsets");
    eprintln!("  poll-bench [seconds]             Measure polling Hz, jitter, CRC rate & echo RTT (default 5s)");
    eprintln!("  keepalive [interval_sec]         Send periodic BT 0x31 / USB 0x02 keep-alive pings (default 5s)");
    eprintln!("  leds <r> <g> <b> [player_mask]   Set lightbar RGB and optional player LED bitmask (0..0x3F)");
    eprintln!("  triggers <off|weapon|feedback|bow|vibe>  Apply adaptive trigger preset to L2 & R2");
    eprintln!("  power-off                        Silently dim LEDs and power off a Bluetooth DualSense");
}

fn parse_opt_f64(arg: Option<&String>, name: &str) -> Result<Option<f64>, String> {
    match arg {
        Some(s) => {
            let v: f64 = s
                .parse()
                .map_err(|_| format!("invalid {name} value: '{s}'"))?;
            if !v.is_finite() || v < 0.0 {
                return Err(format!("{name} must be a non-negative finite number"));
            }
            Ok(Some(v))
        }
        None => Ok(None),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_usage();
        return Ok(());
    }

    let sub = args[0].as_str();
    let rest = &args[1..];

    let mut dev = HidDevice::open()?;

    match sub {
        "info" => cmd_info(&dev),
        "features" => cmd_features(&dev),
        "monitor" => {
            let dur = parse_opt_f64(rest.first(), "seconds")?;
            cmd_monitor(&dev, dur)
        }
        "hex-diff" => {
            let mut dur: Option<f64> = None;
            let mut mask_motion = false;
            for arg in rest {
                if arg == "--mask-motion" {
                    mask_motion = true;
                } else if dur.is_none() {
                    dur = parse_opt_f64(Some(arg), "seconds")?;
                } else {
                    return Err(format!("unexpected argument in hex-diff: '{arg}'"));
                }
            }
            cmd_hex_diff(&dev, dur, mask_motion)
        }
        "poll-bench" => {
            let dur = parse_opt_f64(rest.first(), "seconds")?.unwrap_or(5.0);
            cmd_poll_bench(&mut dev, dur)
        }
        "keepalive" => {
            let interval = parse_opt_f64(rest.first(), "interval_sec")?.unwrap_or(5.0);
            cmd_keepalive(&mut dev, interval)
        }
        "leds" => cmd_leds(&mut dev, rest),
        "triggers" => cmd_triggers(&mut dev, rest),
        "power-off" => cmd_power_off(&mut dev),
        other => {
            print_usage();
            Err(format!("Unknown subcommand: '{other}'"))
        }
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {err}");
        process::exit(1);
    }
}
