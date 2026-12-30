//! Pure-std JSON settings persistence (`%APPDATA%\DualSenseBridge\settings.json`).

use std::fs;
use std::path::PathBuf;

use dualsense_usbip::{
    BridgeAudioOptions, IdleLightbarMode, LightbarMode, PLAYSTATION_BLUE_RGB,
};

#[derive(Debug, Clone, PartialEq)]
pub struct BridgeSettings {
    pub bridge_enabled: bool,
    pub auto_attach_usbip: bool,
    pub synthetic_mac: bool,
    pub hidhide_cloak_bt: bool,
    pub keepalive_enabled: bool,
    pub haptics_gain: f32,
    pub footstep_boost: bool,
    pub speaker_enabled: bool,
    pub mute_amp_when_silent: bool,
    pub mic_duplex_enabled: bool,
    pub double_frame_0x39: bool,
    pub bt_buffer_length: u8,
    pub max_haptic_latency_ms: usize,
    pub trigger_power_cap: u8,
    pub lightbar_mode: LightbarMode,
    pub idle_lightbar_mode: IdleLightbarMode,
    pub led_brightness: u8,
    pub idle_power_off_minutes: u32,
    pub start_with_windows: bool,
    pub minimize_to_tray: bool,
    pub auto_check_updates: bool,
    pub weak_bt_mode: bool,
    pub language: String,
    pub usbip_port: u16,
}

impl Default for BridgeSettings {
    fn default() -> Self {
        Self {
            bridge_enabled: true,
            auto_attach_usbip: true,
            synthetic_mac: true,
            hidhide_cloak_bt: true,
            keepalive_enabled: false,
            haptics_gain: 1.0,
            footstep_boost: true,
            speaker_enabled: true,
            mute_amp_when_silent: true,
            mic_duplex_enabled: false,
            double_frame_0x39: true,
            bt_buffer_length: 48,
            max_haptic_latency_ms: 60,
            trigger_power_cap: 0,
            lightbar_mode: LightbarMode::GameNative,
            idle_lightbar_mode: IdleLightbarMode::StaticRgb(
                PLAYSTATION_BLUE_RGB.0,
                PLAYSTATION_BLUE_RGB.1,
                PLAYSTATION_BLUE_RGB.2,
            ),
            led_brightness: 0,
            idle_power_off_minutes: 0,
            start_with_windows: false,
            minimize_to_tray: true,
            auto_check_updates: true,
            weak_bt_mode: false,
            language: "en".to_string(),
            usbip_port: 3240,
        }
    }
}

impl BridgeSettings {
    pub fn to_audio_options(&self) -> BridgeAudioOptions {
        let gain = if self.haptics_gain.is_finite() {
            self.haptics_gain.clamp(0.1, 4.0)
        } else {
            1.0
        };
        BridgeAudioOptions {
            haptics_gain: gain,
            footstep_boost: self.footstep_boost,
            speaker_enabled: self.speaker_enabled,
            mute_amp_when_silent: self.mute_amp_when_silent,
            double_frame_0x39: self.double_frame_0x39,
            bt_buffer_length: self.bt_buffer_length.clamp(32, 96),
            max_haptic_latency_ms: self.max_haptic_latency_ms.clamp(20, 200),
            mic_duplex_enabled: self.mic_duplex_enabled,
            trigger_power_cap: self.trigger_power_cap.min(7),
            lightbar_mode: self.lightbar_mode,
            idle_lightbar_mode: self.idle_lightbar_mode,
            led_brightness: self.led_brightness.min(2),
        }
    }

    pub fn config_path() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata)
                .join("DualSenseBridge")
                .join("settings.json");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("DualSenseBridge")
                .join("settings.json");
        }
        PathBuf::from("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(txt) => Self::from_json(&txt),
            Err(_) => Self::default(),
        }
    }

    #[allow(dead_code)]
    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, self.to_json())?;
        if fs::rename(&tmp, &path).is_err() {
            fs::write(&path, self.to_json())?;
            let _ = fs::remove_file(&tmp);
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let (lb_kind, lb_r, lb_g, lb_b) = match self.lightbar_mode {
            LightbarMode::GameNative => (
                "game_native",
                PLAYSTATION_BLUE_RGB.0,
                PLAYSTATION_BLUE_RGB.1,
                PLAYSTATION_BLUE_RGB.2,
            ),
            LightbarMode::BatteryGradient => ("battery", 0u8, 220u8, 120u8),
            LightbarMode::StaticRgb(r, g, b) => ("static", r, g, b),
        };
        let (idle_lb_kind, idle_lb_r, idle_lb_g, idle_lb_b) = match self.idle_lightbar_mode {
            IdleLightbarMode::BatteryCharge => ("battery", 20u8, 220u8, 120u8),
            IdleLightbarMode::StaticRgb(r, g, b) => ("static", r, g, b),
        };
        let safe_gain = if self.haptics_gain.is_finite() {
            self.haptics_gain.clamp(0.1, 4.0)
        } else {
            1.0
        };
        let safe_lang = if self.language.eq_ignore_ascii_case("ru") {
            "ru"
        } else {
            "en"
        };
        format!(
            "{{\n\
  \"bridge_enabled\": {},\n\
  \"auto_attach_usbip\": {},\n\
  \"synthetic_mac\": {},\n\
  \"hidhide_cloak_bt\": {},\n\
  \"keepalive_enabled\": {},\n\
  \"haptics_gain\": {:.3},\n\
  \"footstep_boost\": {},\n\
  \"speaker_enabled\": {},\n\
  \"mute_amp_when_silent\": {},\n\
  \"mic_duplex_enabled\": {},\n\
  \"double_frame_0x39\": {},\n\
  \"bt_buffer_length\": {},\n\
  \"max_haptic_latency_ms\": {},\n\
  \"trigger_power_cap\": {},\n\
  \"lightbar_mode\": \"{}\",\n\
  \"lightbar_r\": {},\n\
  \"lightbar_g\": {},\n\
  \"lightbar_b\": {},\n\
  \"idle_lightbar_mode\": \"{}\",\n\
  \"idle_lightbar_r\": {},\n\
  \"idle_lightbar_g\": {},\n\
  \"idle_lightbar_b\": {},\n\
  \"led_brightness\": {},\n\
  \"idle_power_off_minutes\": {},\n\
  \"start_with_windows\": {},\n\
  \"minimize_to_tray\": {},\n\
  \"auto_check_updates\": {},\n\
  \"weak_bt_mode\": {},\n\
  \"language\": \"{}\",\n\
  \"usbip_port\": {}\n\
}}\n",
            self.bridge_enabled,
            self.auto_attach_usbip,
            self.synthetic_mac,
            self.hidhide_cloak_bt,
            self.keepalive_enabled,
            safe_gain,
            self.footstep_boost,
            self.speaker_enabled,
            self.mute_amp_when_silent,
            self.mic_duplex_enabled,
            self.double_frame_0x39,
            self.bt_buffer_length,
            self.max_haptic_latency_ms,
            self.trigger_power_cap,
            lb_kind,
            lb_r,
            lb_g,
            lb_b,
            idle_lb_kind,
            idle_lb_r,
            idle_lb_g,
            idle_lb_b,
            self.led_brightness,
            self.idle_power_off_minutes,
            self.start_with_windows,
            self.minimize_to_tray,
            self.auto_check_updates,
            self.weak_bt_mode,
            safe_lang,
            self.usbip_port
        )
    }

    pub fn from_json(text: &str) -> Self {
        let mut s = Self::default();
        let mut lb_kind = String::from("game_native");
        let mut lb_r = PLAYSTATION_BLUE_RGB.0;
        let mut lb_g = PLAYSTATION_BLUE_RGB.1;
        let mut lb_b = PLAYSTATION_BLUE_RGB.2;
        let mut idle_lb_kind = String::from("static");
        let mut idle_lb_r = PLAYSTATION_BLUE_RGB.0;
        let mut idle_lb_g = PLAYSTATION_BLUE_RGB.1;
        let mut idle_lb_b = PLAYSTATION_BLUE_RGB.2;

        let clean = text
            .trim_start_matches('\u{FEFF}')
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}');
        let mut entries: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut escaped = false;
        for ch in clean.chars() {
            if escaped {
                cur.push(ch);
                escaped = false;
                continue;
            }
            if ch == '\\' && in_quotes {
                cur.push(ch);
                escaped = true;
                continue;
            }
            if ch == '"' {
                in_quotes = !in_quotes;
                cur.push(ch);
                continue;
            }
            if !in_quotes && (ch == ',' || ch == '\n' || ch == '\r') {
                if !cur.trim().is_empty() {
                    entries.push(std::mem::take(&mut cur));
                }
            } else {
                cur.push(ch);
            }
        }
        if !cur.trim().is_empty() {
            entries.push(cur);
        }

        for entry in entries {
            let line = entry.trim();
            let Some((k_raw, v_raw)) = line.split_once(':') else {
                continue;
            };
            let key = k_raw.trim().trim_matches('"');
            let val = v_raw.trim().trim_matches('"');
            match key {
                "bridge_enabled" => if let Ok(b) = val.parse() { s.bridge_enabled = b; },
                "auto_attach_usbip" => if let Ok(b) = val.parse() { s.auto_attach_usbip = b; },
                "synthetic_mac" => if let Ok(b) = val.parse() { s.synthetic_mac = b; },
                "hidhide_cloak_bt" => if let Ok(b) = val.parse() { s.hidhide_cloak_bt = b; },
                "keepalive_enabled" => if let Ok(b) = val.parse() { s.keepalive_enabled = b; },
                "haptics_gain" => if let Ok(v) = val.parse::<f32>() { if v.is_finite() { s.haptics_gain = v.clamp(0.1, 4.0); } },
                "footstep_boost" => if let Ok(b) = val.parse() { s.footstep_boost = b; },
                "speaker_enabled" => if let Ok(b) = val.parse() { s.speaker_enabled = b; },
                "mute_amp_when_silent" => if let Ok(b) = val.parse() { s.mute_amp_when_silent = b; },
                "mic_duplex_enabled" => if let Ok(b) = val.parse() { s.mic_duplex_enabled = b; },
                "double_frame_0x39" => if let Ok(b) = val.parse() { s.double_frame_0x39 = b; },
                "bt_buffer_length" => if let Ok(v) = val.parse::<u8>() { s.bt_buffer_length = v.clamp(32, 96); },
                "max_haptic_latency_ms" => if let Ok(v) = val.parse::<usize>() { s.max_haptic_latency_ms = v.clamp(20, 200); },
                "trigger_power_cap" => if let Ok(v) = val.parse::<u8>() { s.trigger_power_cap = v.min(7); },
                "lightbar_mode" => lb_kind = val.to_string(),
                "lightbar_r" => if let Ok(v) = val.parse::<u8>() { lb_r = v; },
                "lightbar_g" => if let Ok(v) = val.parse::<u8>() { lb_g = v; },
                "lightbar_b" => if let Ok(v) = val.parse::<u8>() { lb_b = v; },
                "idle_lightbar_mode" => idle_lb_kind = val.to_string(),
                "idle_lightbar_r" => if let Ok(v) = val.parse::<u8>() { idle_lb_r = v; },
                "idle_lightbar_g" => if let Ok(v) = val.parse::<u8>() { idle_lb_g = v; },
                "idle_lightbar_b" => if let Ok(v) = val.parse::<u8>() { idle_lb_b = v; },
                "led_brightness" => if let Ok(v) = val.parse::<u8>() { s.led_brightness = v.min(2); },
                "idle_power_off_minutes" => if let Ok(v) = val.parse::<u32>() { s.idle_power_off_minutes = v.min(180); },
                "start_with_windows" => if let Ok(b) = val.parse() { s.start_with_windows = b; },
                "minimize_to_tray" => if let Ok(b) = val.parse() { s.minimize_to_tray = b; },
                "auto_check_updates" => if let Ok(b) = val.parse() { s.auto_check_updates = b; },
                "weak_bt_mode" => if let Ok(b) = val.parse() { s.weak_bt_mode = b; },
                "language" => {
                    s.language = if val.eq_ignore_ascii_case("ru") {
                        "ru".to_string()
                    } else {
                        "en".to_string()
                    };
                }
                "usbip_port" => if let Ok(v) = val.parse::<u16>() { if v >= 1024 { s.usbip_port = v; } },
                _ => {}
            }
        }

        s.lightbar_mode = match lb_kind.as_str() {
            "battery" => LightbarMode::BatteryGradient,
            "static" => {
                // Migrate legacy v0.2.5 cyan-tinted PlayStation Blue default to pure (0, 0, 255)
                if (lb_r, lb_g, lb_b) == (0, 140, 255) {
                    LightbarMode::StaticRgb(
                        PLAYSTATION_BLUE_RGB.0,
                        PLAYSTATION_BLUE_RGB.1,
                        PLAYSTATION_BLUE_RGB.2,
                    )
                } else {
                    LightbarMode::StaticRgb(lb_r, lb_g, lb_b)
                }
            }
            _ => LightbarMode::GameNative,
        };
        s.idle_lightbar_mode = match idle_lb_kind.as_str() {
            "battery" => IdleLightbarMode::BatteryCharge,
            _ => {
                // Migrate legacy v0.2.5 cyan-tinted PlayStation Blue default to pure (0, 0, 255)
                if (idle_lb_r, idle_lb_g, idle_lb_b) == (0, 110, 255) {
                    IdleLightbarMode::StaticRgb(
                        PLAYSTATION_BLUE_RGB.0,
                        PLAYSTATION_BLUE_RGB.1,
                        PLAYSTATION_BLUE_RGB.2,
                    )
                } else {
                    IdleLightbarMode::StaticRgb(idle_lb_r, idle_lb_g, idle_lb_b)
                }
            }
        };
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_json_roundtrip() {
        let mut s = BridgeSettings::default();
        s.haptics_gain = 1.75;
        s.bt_buffer_length = 56;
        s.trigger_power_cap = 2;
        s.lightbar_mode = LightbarMode::StaticRgb(0, 180, 255);
        s.idle_lightbar_mode = IdleLightbarMode::BatteryCharge;
        s.idle_power_off_minutes = 15;
        s.start_with_windows = true;
        s.weak_bt_mode = true;
        s.language = "ru".to_string();
        let json = s.to_json();
        let parsed = BridgeSettings::from_json(&json);
        assert_eq!(s, parsed);

        let single_line = format!(
            "\u{FEFF}{}",
            json.lines()
                .map(|l| l.trim())
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert_eq!(s, BridgeSettings::from_json(&single_line));

        // Legacy settings JSON without idle_lightbar_mode must default cleanly to pure PS Blue (0, 0, 255)
        let legacy = BridgeSettings::from_json(r#"{"lightbar_mode": "game_native"}"#);
        assert_eq!(
            legacy.idle_lightbar_mode,
            IdleLightbarMode::StaticRgb(0, 0, 255)
        );

        // Legacy v0.2.5 cyan-tinted PlayStation Blue values migrate automatically to pure (0, 0, 255)
        let migrated_idle = BridgeSettings::from_json(
            r#"{"idle_lightbar_mode": "static", "idle_lightbar_r": 0, "idle_lightbar_g": 110, "idle_lightbar_b": 255}"#,
        );
        assert_eq!(
            migrated_idle.idle_lightbar_mode,
            IdleLightbarMode::StaticRgb(0, 0, 255)
        );

        let migrated_static = BridgeSettings::from_json(
            r#"{"lightbar_mode": "static", "lightbar_r": 0, "lightbar_g": 140, "lightbar_b": 255}"#,
        );
        assert_eq!(
            migrated_static.lightbar_mode,
            LightbarMode::StaticRgb(0, 0, 255)
        );
    }
}
