//! DualSense HID Input, Output, and Feature Report encoders & decoders.

use crate::crc::{
    fill_crc, verify_crc, SEED_BT_FEATURE_GET, SEED_BT_FEATURE_SET, SEED_BT_INPUT, SEED_BT_OUTPUT,
};
use crate::triggers::TriggerEffect;

pub const SONY_VID: u16 = 0x054C;
pub const DUALSENSE_PID: u16 = 0x0CE6;
pub const DUALSENSE_EDGE_PID: u16 = 0x0DF2;

pub const REPORT_INPUT_USB: u8 = 0x01;
pub const REPORT_INPUT_USB_SIZE: usize = 64;
pub const REPORT_INPUT_BT_SIMPLE_SIZE: usize = 10;
pub const REPORT_INPUT_BT: u8 = 0x31;
pub const REPORT_INPUT_BT_SIZE: usize = 78;

pub const REPORT_OUTPUT_USB: u8 = 0x02;
pub const REPORT_OUTPUT_USB_SIZE: usize = 63;
pub const REPORT_OUTPUT_BT: u8 = 0x31;
pub const REPORT_OUTPUT_BT_SIZE: usize = 78;

pub const FEATURE_CALIBRATION: u8 = 0x05;
pub const FEATURE_CALIBRATION_SIZE: usize = 41;
pub const FEATURE_BT_CONTROL: u8 = 0x08;
pub const FEATURE_BT_CONTROL_SIZE: usize = 48;
pub const FEATURE_PAIRING_INFO: u8 = 0x09;
pub const FEATURE_PAIRING_INFO_SIZE: usize = 20;
pub const FEATURE_MULTI_PAIRING: u8 = 0x0B;
pub const FEATURE_MULTI_PAIRING_SIZE: usize = 42;
pub const FEATURE_FIRMWARE_INFO: u8 = 0x20;
pub const FEATURE_FIRMWARE_INFO_SIZE: usize = 64;
pub const FEATURE_HARDWARE_INFO: u8 = 0x22;
pub const FEATURE_HARDWARE_INFO_SIZE: usize = 64;

/// Opus TOC byte observed in Bluetooth Mic Duplex frames arriving on Input Report 0x31.
pub const BT_MIC_OPUS_TOC: u8 = 0xD4;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Unknown = 0,
    Usb = 1,
    Bluetooth = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargingState {
    Discharging = 0x0,
    Charging = 0x1,
    Full = 0x2,
    AbnormalVoltageOrTemp = 0xA,
    TemperatureError = 0xB,
    ChargingError = 0xF,
    Unknown = 0xFF,
}

impl ChargingState {
    pub fn from_nibble(n: u8) -> Self {
        match n & 0x0F {
            0x0 => Self::Discharging,
            0x1 => Self::Charging,
            0x2 => Self::Full,
            0xA => Self::AbnormalVoltageOrTemp,
            0xB => Self::TemperatureError,
            0xF => Self::ChargingError,
            _ => Self::Unknown,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TouchPoint {
    pub active: bool,
    pub tracking_id: u8,
    pub x: u16, // 0..1919
    pub y: u16, // 0..1079
}

/// Decoded DualSense input state (unified across USB 0x01, BT 0x31, and BT Simple 0x01).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DualSenseInput {
    pub is_enhanced: bool,
    pub crc_valid: bool,
    pub report_id: u8,
    pub bt_seq: u8,

    // Analogue sticks (0..255, center 128) & triggers (0..255)
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub l2: u8,
    pub r2: u8,

    // D-pad hat (0..7 clockwise from N, 8 = neutral)
    pub dpad: u8,

    // Button bitmask (matches DS layout):
    // bit 0: Square, 1: Cross, 2: Circle, 3: Triangle
    // bit 4: L1, 5: R1, 6: L2 digital, 7: R2 digital
    // bit 8: Create, 9: Options, 10: L3, 11: R3
    // bit 12: PS, 13: Touchpad Click, 14: Mic Mute
    // bit 15: Edge Fn1, 16: Edge Fn2, 17: Edge Left Paddle, 18: Edge Right Paddle
    pub buttons: u32,

    pub seq_number: u8,
    pub packet_counter: u32,

    // Raw IMU
    pub gyro_raw: [i16; 3],  // pitch(x), yaw(y), roll(z)
    pub accel_raw: [i16; 3], // x, y, z
    pub sensor_timestamp: u32, // 3 MHz ticks (0.3333 us)
    pub sensor_temp: i8,

    // Capacitive 2-finger multitouch
    pub touch: [TouchPoint; 2],

    // Hardware Adaptive Trigger Feedback Readback
    pub r2_stop_location: u8, // 0..9
    pub r2_force_status: u8,  // 0=no load, 1=resisting, 2=fired
    pub l2_stop_location: u8, // 0..9
    pub l2_force_status: u8,
    pub r2_active_effect: u8, // 0=Off, 1=Feedback, 2=Weapon, 3=Vibration
    pub l2_active_effect: u8,

    pub host_timestamp_echo: u32,
    pub device_timestamp: u32,

    // Power & Connectivity
    pub battery_percent: u8, // 0..100
    pub battery_raw_level: u8,
    pub charging_state: u8, // ChargingState as u8
    pub headphone_plugged: bool,
    pub mic_plugged: bool,
    pub mic_muted_hw: bool,
    pub usb_data_connected: bool,
    pub usb_power_connected: bool,
    pub status0: u8,
    pub status1: u8,
    pub status2: u8,
}

impl Default for DualSenseInput {
    fn default() -> Self {
        Self {
            is_enhanced: false,
            crc_valid: true,
            report_id: 0,
            bt_seq: 0,
            lx: 128,
            ly: 128,
            rx: 128,
            ry: 128,
            l2: 0,
            r2: 0,
            dpad: 8,
            buttons: 0,
            seq_number: 0,
            packet_counter: 0,
            gyro_raw: [0; 3],
            accel_raw: [0; 3],
            sensor_timestamp: 0,
            sensor_temp: 0,
            touch: [TouchPoint::default(); 2],
            r2_stop_location: 9,
            r2_force_status: 0,
            l2_stop_location: 9,
            l2_force_status: 0,
            r2_active_effect: 0,
            l2_active_effect: 0,
            host_timestamp_echo: 0,
            device_timestamp: 0,
            battery_percent: 0,
            battery_raw_level: 0,
            charging_state: ChargingState::Unknown as u8,
            headphone_plugged: false,
            mic_plugged: false,
            mic_muted_hw: false,
            usb_data_connected: false,
            usb_power_connected: false,
            status0: 0,
            status1: 0,
            status2: 0,
        }
    }
}

/// Classification of an incoming HID packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncomingPacketKind {
    State,
    BtMicOpus,
    Unknown,
}

/// Quickly classify whether an incoming BT `0x31` report is a Gamepad State packet
/// or a BT Microphone Duplex Opus frame (`buf[3] == 0xD4`).
pub fn classify_input_packet(raw: &[u8], transport: Transport) -> IncomingPacketKind {
    if raw.is_empty() {
        return IncomingPacketKind::Unknown;
    }
    match (transport, raw[0]) {
        (Transport::Bluetooth, REPORT_INPUT_BT) if raw.len() >= 16 && raw[3] == BT_MIC_OPUS_TOC => {
            // In DualSense BT Mic Duplex, 0x31 frames carrying Opus audio start their payload
            // at raw[3] with the constant Opus TOC byte 0xD4 (48 kHz mono, 10ms) and have a
            // distinct framing header compared to standard gamepad state reports.
            // Note: Standard gamepad state has raw[3] == LY stick (normally ~0x80; could only
            // equal 0xD4 if user pushed Left Stick down ~65%, so also check raw[1] & 0x0F != 1
            // OR check if raw[2] == 0x11 / 0x00 / audio frame length tag).
            // Empirically in LinuxAudio4Dualsense5, BT mic frames have raw[0]==0x31 && raw[3]==0xD4
            // while standard gamepad state packets have (raw[1] & 0x0F) == 0x01 and valid 0xA1 CRC
            // with plausible stick/dpad values (dpad <= 8).
            let low_nibble = raw[1] & 0x0F;
            let dpad_if_state = if raw.len() > 9 { raw[9] & 0x0F } else { 0xFF };
            if low_nibble != 0x01 || dpad_if_state > 8 {
                IncomingPacketKind::BtMicOpus
            } else {
                // Still check if raw[2] is a sub-packet marker (0x00 or audio length) vs stick X
                if raw[2] == 0x00 && raw[4] != 0x80 {
                    IncomingPacketKind::BtMicOpus
                } else {
                    IncomingPacketKind::State
                }
            }
        }
        (_, REPORT_INPUT_USB) | (_, REPORT_INPUT_BT) => IncomingPacketKind::State,
        _ => IncomingPacketKind::Unknown,
    }
}

fn parse_touch_point(slice: &[u8]) -> TouchPoint {
    let contact = slice[0];
    let active = (contact & 0x80) == 0;
    let tracking_id = contact & 0x7F;
    let x = (slice[1] as u16) | (((slice[2] & 0x0F) as u16) << 8);
    let y = ((slice[2] >> 4) as u16) | ((slice[3] as u16) << 4);
    TouchPoint {
        active,
        tracking_id,
        x,
        y,
    }
}

fn parse_buttons(b0: u8, b1: u8, b2: u8) -> (u8, u32) {
    let dpad_raw = b0 & 0x0F;
    let dpad = if dpad_raw <= 7 { dpad_raw } else { 8 };
    let mut mask: u32 = 0;
    if (b0 & 0x10) != 0 { mask |= 1 << 0; } // Square
    if (b0 & 0x20) != 0 { mask |= 1 << 1; } // Cross
    if (b0 & 0x40) != 0 { mask |= 1 << 2; } // Circle
    if (b0 & 0x80) != 0 { mask |= 1 << 3; } // Triangle

    if (b1 & 0x01) != 0 { mask |= 1 << 4; } // L1
    if (b1 & 0x02) != 0 { mask |= 1 << 5; } // R1
    if (b1 & 0x04) != 0 { mask |= 1 << 6; } // L2 digital
    if (b1 & 0x08) != 0 { mask |= 1 << 7; } // R2 digital
    if (b1 & 0x10) != 0 { mask |= 1 << 8; } // Create
    if (b1 & 0x20) != 0 { mask |= 1 << 9; } // Options
    if (b1 & 0x40) != 0 { mask |= 1 << 10; } // L3
    if (b1 & 0x80) != 0 { mask |= 1 << 11; } // R3

    if (b2 & 0x01) != 0 { mask |= 1 << 12; } // PS
    if (b2 & 0x02) != 0 { mask |= 1 << 13; } // Touchpad Click
    if (b2 & 0x04) != 0 { mask |= 1 << 14; } // Mic Mute
    if (b2 & 0x10) != 0 { mask |= 1 << 15; } // Edge Fn1
    if (b2 & 0x20) != 0 { mask |= 1 << 16; } // Edge Fn2
    if (b2 & 0x40) != 0 { mask |= 1 << 17; } // Edge Left Paddle
    if (b2 & 0x80) != 0 { mask |= 1 << 18; } // Edge Right Paddle
    (dpad, mask)
}

/// Parse an input report from raw HID bytes (supports USB 0x01 64B, BT 0x31 78B, BT Simple 0x01 10B).
pub fn parse_input_report(raw: &[u8], transport: Transport) -> Option<DualSenseInput> {
    if raw.is_empty() {
        return None;
    }
    let id = raw[0];

    // BT Simple Report (0x01, 10 bytes)
    if transport == Transport::Bluetooth && id == REPORT_INPUT_USB && raw.len() >= 10 && raw.len() < 64 {
        let mut out = DualSenseInput::default();
        out.report_id = id;
        out.is_enhanced = false;
        out.crc_valid = true;
        out.lx = raw[1];
        out.ly = raw[2];
        out.rx = raw[3];
        out.ry = raw[4];
        let (dpad, buttons) = parse_buttons(raw[5], raw[6], raw[7] & 0x03);
        out.dpad = dpad;
        out.buttons = buttons;
        out.l2 = raw[8];
        out.r2 = raw[9];
        return Some(out);
    }

    let (p, bt_seq, crc_valid) = if id == REPORT_INPUT_BT && raw.len() >= REPORT_INPUT_BT_SIZE {
        let ok = verify_crc(SEED_BT_INPUT, &raw[..REPORT_INPUT_BT_SIZE]);
        (&raw[2..65], raw[1] >> 4, ok)
    } else if id == REPORT_INPUT_USB && raw.len() >= REPORT_INPUT_USB_SIZE {
        (&raw[1..64], 0, true)
    } else {
        return None;
    };

    let mut out = DualSenseInput::default();
    out.report_id = id;
    out.is_enhanced = true;
    out.crc_valid = crc_valid;
    out.bt_seq = bt_seq;

    out.lx = p[0];
    out.ly = p[1];
    out.rx = p[2];
    out.ry = p[3];
    out.l2 = p[4];
    out.r2 = p[5];
    out.seq_number = p[6];

    let (dpad, buttons) = parse_buttons(p[7], p[8], p[9]);
    out.dpad = dpad;
    out.buttons = buttons;

    out.packet_counter = u32::from_le_bytes([p[11], p[12], p[13], p[14]]);
    out.gyro_raw = [
        i16::from_le_bytes([p[15], p[16]]),
        i16::from_le_bytes([p[17], p[18]]),
        i16::from_le_bytes([p[19], p[20]]),
    ];
    out.accel_raw = [
        i16::from_le_bytes([p[21], p[22]]),
        i16::from_le_bytes([p[23], p[24]]),
        i16::from_le_bytes([p[25], p[26]]),
    ];
    out.sensor_timestamp = u32::from_le_bytes([p[27], p[28], p[29], p[30]]);
    out.sensor_temp = p[31] as i8;

    out.touch[0] = parse_touch_point(&p[32..36]);
    out.touch[1] = parse_touch_point(&p[36..40]);

    out.r2_stop_location = p[41] & 0x0F;
    out.r2_force_status = (p[41] >> 4) & 0x0F;
    out.l2_stop_location = p[42] & 0x0F;
    out.l2_force_status = (p[42] >> 4) & 0x0F;

    out.host_timestamp_echo = u32::from_le_bytes([p[43], p[44], p[45], p[46]]);
    out.r2_active_effect = p[47] & 0x0F;
    out.l2_active_effect = (p[47] >> 4) & 0x0F;

    out.device_timestamp = u32::from_le_bytes([p[48], p[49], p[50], p[51]]);

    out.status0 = p[52];
    out.status1 = p[53];
    out.status2 = p[54];

    let batt_lvl = p[52] & 0x0F;
    let chg = ChargingState::from_nibble((p[52] >> 4) & 0x0F);
    out.battery_raw_level = batt_lvl;
    out.charging_state = chg as u8;
    out.battery_percent = match chg {
        ChargingState::Full => 100,
        ChargingState::Discharging | ChargingState::Charging => {
            ((batt_lvl as u16 * 10) + 5).min(100) as u8
        }
        _ => 0,
    };

    out.headphone_plugged = (p[53] & 0x01) != 0;
    out.mic_plugged = (p[53] & 0x02) != 0;
    out.mic_muted_hw = (p[53] & 0x04) != 0;
    out.usb_data_connected = (p[53] & 0x08) != 0;
    out.usb_power_connected = (p[53] & 0x10) != 0;

    Some(out)
}

// =============================================================================
// Output Report Builder (USB 0x02 / BT 0x31)
// =============================================================================

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteLedMode {
    Off = 0,
    Solid = 1,
    Pulse = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedBrightness {
    High = 0,
    Medium = 1,
    Low = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioOutputPath {
    HeadphonesStereo = 0,     // L-R -> HP, Speaker muted
    HeadphonesMono = 1,       // L-L -> HP, Speaker muted
    HeadphonesAndSpeaker = 2, // L -> HP, R -> Speaker
    SpeakerOnly = 3,          // HP muted, R -> Speaker
}

/// Complete desired output state for DualSense USB `0x02` or BT `0x31` report.
#[derive(Debug, Clone)]
pub struct OutputReportCommand {
    // Rumble
    pub update_rumble: bool,
    pub use_rumble_v2: bool,
    pub audio_haptics_mode: bool, // When true, clears HAPTICS_SELECT so VCM audio haptics work!
    pub motor_left: u8,
    pub motor_right: u8,

    // Adaptive Triggers
    pub update_r2_trigger: bool,
    pub r2_trigger: TriggerEffect,
    pub update_l2_trigger: bool,
    pub l2_trigger: TriggerEffect,

    // Motor power reduction (0..=7, each step = -12.5%)
    pub update_motor_power: bool,
    pub trigger_power_reduction: u8,
    pub haptic_power_reduction: u8,
    pub haptic_low_pass_filter: bool,

    // Lighting
    pub update_lightbar: bool,
    pub lightbar_r: u8,
    pub lightbar_g: u8,
    pub lightbar_b: u8,
    pub update_lightbar_setup: bool,
    pub lightbar_setup: u8, // 0x01=LightOn, 0x02=LightOut (unlocks RGB on BT!)
    pub release_leds: bool,

    pub update_player_leds: bool,
    pub player_leds: u8, // bits 0..4 = 5 LEDs, bit 5 (0x20) = instant
    pub led_brightness: LedBrightness,

    pub update_mute_led: bool,
    pub mute_led: MuteLedMode,

    // Audio volumes & routing
    pub update_headphone_vol: bool,
    pub headphone_volume: u8, // 0..127
    pub update_speaker_vol: bool,
    pub speaker_volume: u8,   // 0 or 0x3D..0x64 safe PS5 range
    pub update_mic_vol: bool,
    pub mic_volume: u8,       // 0..64

    pub update_audio_control: bool,
    pub mic_select: u8, // 0=auto, 1=internal, 2=external headset
    pub echo_cancellation: bool,
    pub noise_cancellation: bool,
    pub output_path: AudioOutputPath,
    pub input_path: u8, // 0..3

    pub update_audio_control2: bool,
    pub speaker_preamp_gain: u8, // 0..7
    pub beamforming: bool,

    pub update_power_save: bool,
    pub power_save_flags: u8, // bit0=touch, 1=motion, 2=haptics, 3=audio, 4=mute_mic, 5=mute_spk, 6=mute_hp, 7=mute_haptics

    // Optional host timestamp echoed in input report
    pub host_timestamp: u32,
}

impl Default for OutputReportCommand {
    fn default() -> Self {
        Self {
            update_rumble: false,
            use_rumble_v2: true,
            audio_haptics_mode: false,
            motor_left: 0,
            motor_right: 0,
            update_r2_trigger: false,
            r2_trigger: TriggerEffect::Off,
            update_l2_trigger: false,
            l2_trigger: TriggerEffect::Off,
            update_motor_power: false,
            trigger_power_reduction: 0,
            haptic_power_reduction: 0,
            haptic_low_pass_filter: false,
            update_lightbar: false,
            lightbar_r: 0,
            lightbar_g: 0,
            lightbar_b: 255,
            update_lightbar_setup: false,
            lightbar_setup: 0,
            release_leds: false,
            update_player_leds: false,
            player_leds: 0x04,
            led_brightness: LedBrightness::High,
            update_mute_led: false,
            mute_led: MuteLedMode::Off,
            update_headphone_vol: false,
            headphone_volume: 0x7F,
            update_speaker_vol: false,
            speaker_volume: 0x64,
            update_mic_vol: false,
            mic_volume: 0x40,
            update_audio_control: false,
            mic_select: 0,
            echo_cancellation: true,
            noise_cancellation: true,
            output_path: AudioOutputPath::SpeakerOnly,
            input_path: 0,
            update_audio_control2: false,
            speaker_preamp_gain: 2,
            beamforming: true,
            update_power_save: false,
            power_save_flags: 0,
            host_timestamp: 0,
        }
    }
}

impl OutputReportCommand {
    /// Encode the 47-byte common payload shared between USB `0x02` and BT `0x31`.
    pub fn encode_common(&self) -> [u8; 47] {
        let mut c = [0u8; 47];
        let mut f0: u8 = 0;
        let mut f1: u8 = 0;
        let mut f2: u8 = 0;

        if self.update_rumble {
            if self.audio_haptics_mode {
                // Leave HAPTICS_SELECT (bit 1) clear so audio-driven haptics stay active!
            } else {
                f0 |= 0x02; // HAPTICS_SELECT (classic/emulated rumble)
                if self.use_rumble_v2 {
                    f2 |= 0x04; // COMPATIBLE_VIBRATION2
                } else {
                    f0 |= 0x01; // COMPATIBLE_VIBRATION
                }
                c[2] = self.motor_right;
                c[3] = self.motor_left;
            }
        }

        if self.update_r2_trigger {
            f0 |= 0x04;
            c[10..21].copy_from_slice(&self.r2_trigger.encode());
        }
        if self.update_l2_trigger {
            f0 |= 0x08;
            c[21..32].copy_from_slice(&self.l2_trigger.encode());
        }

        if self.update_headphone_vol {
            f0 |= 0x10;
            c[4] = self.headphone_volume.min(0x7F);
        }
        if self.update_speaker_vol {
            f0 |= 0x20;
            c[5] = self.speaker_volume;
        }
        if self.update_mic_vol {
            f0 |= 0x40;
            c[6] = self.mic_volume.min(0x40);
        }
        if self.update_audio_control {
            f0 |= 0x80;
            let mut ac: u8 = self.mic_select & 0x03;
            if self.echo_cancellation { ac |= 0x04; }
            if self.noise_cancellation { ac |= 0x08; }
            ac |= ((self.output_path as u8) & 0x03) << 4;
            ac |= (self.input_path & 0x03) << 6;
            c[7] = ac;
        }

        if self.update_mute_led {
            f1 |= 0x01;
            c[8] = self.mute_led as u8;
        }
        if self.update_power_save {
            f1 |= 0x02;
            c[9] = self.power_save_flags;
        }
        if self.update_lightbar {
            f1 |= 0x04;
            c[44] = self.lightbar_r;
            c[45] = self.lightbar_g;
            c[46] = self.lightbar_b;
        }
        if self.release_leds {
            f1 |= 0x08;
        }
        if self.update_player_leds {
            f1 |= 0x10;
            f2 |= 0x01; // AllowLightBrightnessChange (needed for c[42] LED brightness)
            c[42] = self.led_brightness as u8;
            c[43] = self.player_leds & 0x3F;
        }
        if self.update_motor_power {
            f1 |= 0x40;
            if self.haptic_low_pass_filter {
                f1 |= 0x20; // AllowHapticLowPassFilter
                c[39] |= 0x01; // HapticLowPassFilter (byte 39 bit 0 per SetStateData)
            }
            c[36] = (self.haptic_power_reduction & 0x07)
                | ((self.trigger_power_reduction & 0x07) << 4);
        }
        if self.update_audio_control2 {
            f1 |= 0x80;
            let mut ac2 = self.speaker_preamp_gain & 0x07;
            if self.beamforming {
                ac2 |= 0x08; // BeamformingEnable (byte 37 bit 3 per SetStateData)
            }
            c[37] = ac2;
        }

        if self.update_lightbar_setup {
            f2 |= 0x02;
            c[41] = self.lightbar_setup;
        }

        c[32..36].copy_from_slice(&self.host_timestamp.to_le_bytes());

        c[0] = f0;
        c[1] = f1;
        c[38] = f2;
        c
    }

    /// Encode full 63-byte USB Output Report `0x02`.
    pub fn encode_usb(&self) -> [u8; REPORT_OUTPUT_USB_SIZE] {
        let mut buf = [0u8; REPORT_OUTPUT_USB_SIZE];
        buf[0] = REPORT_OUTPUT_USB;
        buf[1..48].copy_from_slice(&self.encode_common());
        buf
    }

    /// Encode full 78-byte Bluetooth Output Report `0x31` with sequence number and `0xA2` CRC-32.
    pub fn encode_bt(&self, seq: u8) -> [u8; REPORT_OUTPUT_BT_SIZE] {
        let mut buf = [0u8; REPORT_OUTPUT_BT_SIZE];
        buf[0] = REPORT_OUTPUT_BT;
        buf[1] = (seq & 0x0F) << 4;
        buf[2] = 0x10; // DS_OUTPUT_TAG
        buf[3..50].copy_from_slice(&self.encode_common());
        fill_crc(SEED_BT_OUTPUT, &mut buf);
        buf
    }
}

/// Encode 48-byte Bluetooth Feature Report `0x08` (`DS_BLUETOOTH_CONTROL_OFF = 0x02`)
/// with `0x53` SET_REPORT CRC-32 to cleanly power off a Bluetooth DualSense controller.
pub fn encode_power_off_feature_0x08() -> [u8; FEATURE_BT_CONTROL_SIZE] {
    let mut buf = [0u8; FEATURE_BT_CONTROL_SIZE];
    buf[0] = FEATURE_BT_CONTROL; // 0x08
    buf[1] = 0x02;               // DS_BLUETOOTH_CONTROL_OFF
    fill_crc(SEED_BT_FEATURE_SET, &mut buf);
    buf
}

// =============================================================================
// Feature Report Parsers (0x05, 0x09, 0x0B, 0x20, 0x22)
// =============================================================================

/// Feature Report `0x05` (41 bytes): Factory IMU Calibration.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ImuCalibration {
    pub valid: bool,
    pub crc_valid: bool,
    pub gyro_bias: [i16; 3],       // pitch, yaw, roll
    pub gyro_plus: [i16; 3],
    pub gyro_minus: [i16; 3],
    pub gyro_speed_plus: i16,
    pub gyro_speed_minus: i16,
    pub accel_plus: [i16; 3],      // x, y, z
    pub accel_minus: [i16; 3],
    // Precomputed scaling factors:
    // gyro_deg_s[i] = (raw - bias) * gyro_scale[i]
    pub gyro_scale: [f32; 3],
    // accel_g[i] = (raw - accel_bias[i]) * accel_scale[i]
    pub accel_bias: [f32; 3],
    pub accel_scale: [f32; 3],
}

impl ImuCalibration {
    pub fn parse(raw: &[u8], is_bt: bool) -> Option<Self> {
        if raw.len() < 35 || raw[0] != FEATURE_CALIBRATION {
            return None;
        }
        let crc_valid = if is_bt && raw.len() >= FEATURE_CALIBRATION_SIZE {
            verify_crc(SEED_BT_FEATURE_GET, &raw[..FEATURE_CALIBRATION_SIZE])
        } else {
            true
        };
        let rd = |off: usize| i16::from_le_bytes([raw[off], raw[off + 1]]);
        let gyro_bias = [rd(1), rd(3), rd(5)];
        let gyro_plus = [rd(7), rd(11), rd(15)];
        let gyro_minus = [rd(9), rd(13), rd(17)];
        let gyro_speed_plus = rd(19);
        let gyro_speed_minus = rd(21);
        let accel_plus = [rd(23), rd(27), rd(31)];
        let accel_minus = [rd(25), rd(29), rd(33)];

        let speed_2x = (gyro_speed_plus as f32) + (gyro_speed_minus as f32);
        let mut gyro_scale = [2048.0 / 32767.0; 3];
        for i in 0..3 {
            let denom = (gyro_plus[i] as i32 - gyro_bias[i] as i32).abs()
                + (gyro_minus[i] as i32 - gyro_bias[i] as i32).abs();
            if denom > 0 && speed_2x > 0.0 {
                gyro_scale[i] = speed_2x / denom as f32;
            }
        }

        let mut accel_bias = [0.0f32; 3];
        let mut accel_scale = [1.0 / 8192.0; 3];
        for i in 0..3 {
            let range_2g = (accel_plus[i] as i32) - (accel_minus[i] as i32);
            if range_2g != 0 {
                accel_bias[i] = accel_plus[i] as f32 - (range_2g as f32 * 0.5);
                accel_scale[i] = 2.0 / range_2g as f32;
            }
        }

        Some(Self {
            valid: true,
            crc_valid,
            gyro_bias,
            gyro_plus,
            gyro_minus,
            gyro_speed_plus,
            gyro_speed_minus,
            accel_plus,
            accel_minus,
            gyro_scale,
            accel_bias,
            accel_scale,
        })
    }
}

/// Feature Report `0x09` (20 bytes): Active Pairing Info.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PairingInfo {
    pub valid: bool,
    pub crc_valid: bool,
    pub controller_mac: [u8; 6], // Big-endian display order (MSB first, e.g. D4:2F:4B:A6:15:35)
    pub device_class: [u8; 3],
    pub host_mac: [u8; 6],       // Big-endian display order
}

impl PairingInfo {
    pub fn parse(raw: &[u8], is_bt: bool) -> Option<Self> {
        if raw.len() < 16 || raw[0] != FEATURE_PAIRING_INFO {
            return None;
        }
        let crc_valid = if is_bt && raw.len() >= FEATURE_PAIRING_INFO_SIZE {
            verify_crc(SEED_BT_FEATURE_GET, &raw[..FEATURE_PAIRING_INFO_SIZE])
        } else {
            true
        };
        let mut cmac = [0u8; 6];
        let mut hmac = [0u8; 6];
        for i in 0..6 {
            cmac[i] = raw[6 - i];
            hmac[i] = raw[15 - i];
        }
        Some(Self {
            valid: true,
            crc_valid,
            controller_mac: cmac,
            device_class: [raw[9], raw[8], raw[7]],
            host_mac: hmac,
        })
    }
}

/// Single slot in Feature Report `0x0B` (4-device multi-pairing).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PairingSlot {
    pub slot_index: u8,    // 0=Triangle, 1=Circle, 2=Cross, 3=Square
    pub flags: u8,         // Observed 0x00 / 0x01
    pub is_paired: bool,   // Non-zero host MAC
    pub host_mac: [u8; 6], // Big-endian display order
}

/// Feature Report `0x0B` (42 bytes): 4-Device Multi-Pairing Slots (FW 0641 / 2025-2026+).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MultiPairingInfo {
    pub valid: bool,
    pub crc_valid: bool,
    pub controller_mac: [u8; 6],
    pub device_class: [u8; 3],
    pub slots: [PairingSlot; 4],
}

impl MultiPairingInfo {
    pub fn parse(raw: &[u8], is_bt: bool) -> Option<Self> {
        if raw.len() < 38 || raw[0] != FEATURE_MULTI_PAIRING {
            return None;
        }
        let crc_valid = if is_bt && raw.len() >= FEATURE_MULTI_PAIRING_SIZE {
            verify_crc(SEED_BT_FEATURE_GET, &raw[..FEATURE_MULTI_PAIRING_SIZE])
        } else {
            true
        };
        let mut cmac = [0u8; 6];
        for i in 0..6 {
            cmac[i] = raw[6 - i];
        }
        let mut slots = [PairingSlot::default(); 4];
        for s in 0..4 {
            let base = 10 + s * 7;
            let flags = raw[base];
            let mut mac = [0u8; 6];
            let mut non_zero = false;
            for i in 0..6 {
                let b = raw[base + 6 - i];
                mac[i] = b;
                if b != 0 {
                    non_zero = true;
                }
            }
            slots[s] = PairingSlot {
                slot_index: s as u8,
                flags,
                is_paired: non_zero,
                host_mac: mac,
            };
        }
        Some(Self {
            valid: true,
            crc_valid,
            controller_mac: cmac,
            device_class: [raw[9], raw[8], raw[7]],
            slots,
        })
    }
}

/// Feature Report `0x20` (64 bytes): Firmware Version & Build Metadata.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FirmwareInfo {
    pub valid: bool,
    pub crc_valid: bool,
    pub build_date: [u8; 12], // NUL-terminated ASCII (11 chars + NUL)
    pub build_time: [u8; 9],  // NUL-terminated ASCII (8 chars + NUL)
    pub fw_type: u16,
    pub sw_series: u16,
    pub hardware_info: u32,
    pub main_fw_version: u32,
    pub update_version: u16,
    pub sbl_fw_version: u32,
    pub venom_fw_version: u32,
    pub dsp_fw_version: u32,
}

impl Default for FirmwareInfo {
    fn default() -> Self {
        Self {
            valid: false,
            crc_valid: false,
            build_date: [0; 12],
            build_time: [0; 9],
            fw_type: 0,
            sw_series: 0,
            hardware_info: 0,
            main_fw_version: 0,
            update_version: 0,
            sbl_fw_version: 0,
            venom_fw_version: 0,
            dsp_fw_version: 0,
        }
    }
}

impl FirmwareInfo {
    pub fn parse(raw: &[u8], is_bt: bool) -> Option<Self> {
        if raw.len() < 60 || raw[0] != FEATURE_FIRMWARE_INFO {
            return None;
        }
        let crc_valid = if is_bt && raw.len() >= FEATURE_FIRMWARE_INFO_SIZE {
            verify_crc(SEED_BT_FEATURE_GET, &raw[..FEATURE_FIRMWARE_INFO_SIZE])
        } else {
            true
        };
        let mut info = Self::default();
        info.valid = true;
        info.crc_valid = crc_valid;
        info.build_date[..11].copy_from_slice(&raw[1..12]);
        info.build_time[..8].copy_from_slice(&raw[12..20]);
        info.fw_type = u16::from_le_bytes([raw[20], raw[21]]);
        info.sw_series = u16::from_le_bytes([raw[22], raw[23]]);
        info.hardware_info = u32::from_le_bytes([raw[24], raw[25], raw[26], raw[27]]);
        info.main_fw_version = u32::from_le_bytes([raw[28], raw[29], raw[30], raw[31]]);
        info.update_version = u16::from_le_bytes([raw[44], raw[45]]);
        info.sbl_fw_version = u32::from_le_bytes([raw[48], raw[49], raw[50], raw[51]]);
        info.venom_fw_version = u32::from_le_bytes([raw[52], raw[53], raw[54], raw[55]]);
        info.dsp_fw_version = u32::from_le_bytes([raw[56], raw[57], raw[58], raw[59]]);
        Some(info)
    }

    pub fn build_date_str(&self) -> &str {
        let len = self.build_date.iter().position(|&b| b == 0).unwrap_or(11);
        core::str::from_utf8(&self.build_date[..len]).unwrap_or("")
    }

    pub fn build_time_str(&self) -> &str {
        let len = self.build_time.iter().position(|&b| b == 0).unwrap_or(8);
        core::str::from_utf8(&self.build_time[..len]).unwrap_or("")
    }
}

/// Feature Report `0x22` (64 bytes): Hardware Info & PCB/MCU Serial.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HardwareInfo {
    pub valid: bool,
    pub crc_valid: bool,
    pub fw_type: u16,
    pub hardware_info: u32,
    pub main_fw_version: u32,
    pub controller_mac: [u8; 6],
    pub board_id: [u8; 16], // NUL-terminated ASCII (e.g. "AP58508")
}

impl Default for HardwareInfo {
    fn default() -> Self {
        Self {
            valid: false,
            crc_valid: false,
            fw_type: 0,
            hardware_info: 0,
            main_fw_version: 0,
            controller_mac: [0; 6],
            board_id: [0; 16],
        }
    }
}

impl HardwareInfo {
    pub fn parse(raw: &[u8], is_bt: bool) -> Option<Self> {
        if raw.len() < 60 || raw[0] != FEATURE_HARDWARE_INFO {
            return None;
        }
        let crc_valid = if is_bt && raw.len() >= FEATURE_HARDWARE_INFO_SIZE {
            verify_crc(SEED_BT_FEATURE_GET, &raw[..FEATURE_HARDWARE_INFO_SIZE])
        } else {
            true
        };
        let mut out = Self::default();
        out.valid = true;
        out.crc_valid = crc_valid;
        out.fw_type = u16::from_le_bytes([raw[1], raw[2]]);
        out.hardware_info = u32::from_le_bytes([raw[3], raw[4], raw[5], raw[6]]);
        out.main_fw_version = u32::from_le_bytes([raw[7], raw[8], raw[9], raw[10]]);
        for i in 0..6 {
            out.controller_mac[i] = raw[22 - i];
        }
        // Extract printable ASCII run around offset 45..52 (observed "AP58508")
        let mut idx = 0usize;
        for &b in &raw[45..52] {
            if b.is_ascii_graphic() && idx < 15 {
                out.board_id[idx] = b;
                idx += 1;
            }
        }
        Some(out)
    }

    pub fn board_id_str(&self) -> &str {
        let len = self.board_id.iter().position(|&b| b == 0).unwrap_or(0);
        core::str::from_utf8(&self.board_id[..len]).unwrap_or("")
    }
}
