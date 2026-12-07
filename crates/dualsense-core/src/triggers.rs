//! DualSense Adaptive Trigger Effect Generators (Official, Unofficial, & Legacy opcodes).
//!
//! Encodes 11-byte trigger effect blocks compatible with DualSense & DualSense Edge firmware.

/// Hardware opcode byte (Byte 0 of the 11-byte trigger effect block).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerOpcode {
    Off = 0x05,
    Feedback = 0x21,
    Bow = 0x22,
    Galloping = 0x23,
    Weapon = 0x25,
    Vibration = 0x26,
    Machine = 0x27,
    SimpleFeedback = 0x01,
    SimpleWeapon = 0x02,
    SimpleVibration = 0x06,
}

/// High-level trigger effect specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerEffect {
    /// Disable adaptive trigger effect and return stop to neutral.
    Off,
    /// Constant resistance beyond `position` (0..=9), `strength` (0..=8).
    Feedback { position: u8, strength: u8 },
    /// Two-stage weapon trigger break: `start` (2..=7), `end` (start+1..=8), `strength` (0..=8).
    Weapon { start: u8, end: u8, strength: u8 },
    /// Continuous trigger oscillation beyond `position` (0..=9), `amplitude` (0..=8), `frequency` (Hz, 0..=255).
    Vibration { position: u8, amplitude: u8, frequency: u8 },
    /// Linear resistance ramp from `(start_pos, start_strength)` to `(end_pos, end_strength)`.
    SlopeFeedback {
        start_pos: u8,
        end_pos: u8,
        start_strength: u8,
        end_strength: u8,
    },
    /// Custom 10-zone resistance profile (`0..=8` per zone).
    MultiPositionFeedback { zones: [u8; 10] },
    /// Custom 10-zone vibration amplitude (`0..=8` per zone) at `frequency` Hz.
    MultiPositionVibration { frequency: u8, zones: [u8; 10] },
    /// Unofficial FW mode `0x22`: Resistance section with snap-back tension.
    Bow {
        start: u8,
        end: u8,
        strength: u8,
        snap_force: u8,
    },
    /// Unofficial FW mode `0x23`: Rhythmic dual-impulse galloping oscillation.
    Galloping {
        start: u8,
        end: u8,
        first_foot: u8,
        second_foot: u8,
        frequency: u8,
    },
    /// Unofficial FW mode `0x27`: Cycling vibration oscillating between two amplitudes.
    Machine {
        start: u8,
        end: u8,
        amp_a: u8,
        amp_b: u8,
        frequency: u8,
        period: u8,
    },
    /// Legacy raw continuous feedback (`0x01`).
    SimpleFeedback { position: u8, strength: u8 },
    /// Legacy raw section resistance (`0x02`).
    SimpleWeapon { start: u8, end: u8, strength: u8 },
    /// Legacy raw vibration (`0x06`).
    SimpleVibration { position: u8, amplitude: u8, frequency: u8 },
}

impl Default for TriggerEffect {
    fn default() -> Self {
        Self::Off
    }
}

impl TriggerEffect {
    /// Encode into the 11-byte DualSense trigger effect block.
    pub fn encode(&self) -> [u8; 11] {
        match *self {
            TriggerEffect::Off => encode_off(),
            TriggerEffect::Feedback { position, strength } => encode_feedback(position, strength),
            TriggerEffect::Weapon { start, end, strength } => encode_weapon(start, end, strength),
            TriggerEffect::Vibration { position, amplitude, frequency } => {
                encode_vibration(position, amplitude, frequency)
            }
            TriggerEffect::SlopeFeedback {
                start_pos,
                end_pos,
                start_strength,
                end_strength,
            } => encode_slope_feedback(start_pos, end_pos, start_strength, end_strength),
            TriggerEffect::MultiPositionFeedback { zones } => encode_multi_feedback(&zones),
            TriggerEffect::MultiPositionVibration { frequency, zones } => {
                encode_multi_vibration(frequency, &zones)
            }
            TriggerEffect::Bow { start, end, strength, snap_force } => {
                encode_bow(start, end, strength, snap_force)
            }
            TriggerEffect::Galloping { start, end, first_foot, second_foot, frequency } => {
                encode_galloping(start, end, first_foot, second_foot, frequency)
            }
            TriggerEffect::Machine { start, end, amp_a, amp_b, frequency, period } => {
                encode_machine(start, end, amp_a, amp_b, frequency, period)
            }
            TriggerEffect::SimpleFeedback { position, strength } => [
                TriggerOpcode::SimpleFeedback as u8,
                position,
                strength,
                0, 0, 0, 0, 0, 0, 0, 0,
            ],
            TriggerEffect::SimpleWeapon { start, end, strength } => [
                TriggerOpcode::SimpleWeapon as u8,
                start,
                end,
                strength,
                0, 0, 0, 0, 0, 0, 0,
            ],
            TriggerEffect::SimpleVibration { position, amplitude, frequency } => {
                if frequency == 0 || amplitude == 0 {
                    encode_off()
                } else {
                    [
                        TriggerOpcode::SimpleVibration as u8,
                        frequency,
                        amplitude,
                        position,
                        0, 0, 0, 0, 0, 0, 0,
                    ]
                }
            }
        }
    }
}

pub fn encode_off() -> [u8; 11] {
    let mut out = [0u8; 11];
    out[0] = TriggerOpcode::Off as u8;
    out
}

pub fn encode_feedback(position: u8, strength: u8) -> [u8; 11] {
    let pos = position.min(9);
    let str_clamped = strength.min(8);
    if str_clamped == 0 {
        return encode_off();
    }
    let mut zones = [0u8; 10];
    for z in &mut zones[pos as usize..] {
        *z = str_clamped;
    }
    encode_multi_feedback(&zones)
}

pub fn encode_multi_feedback(zones: &[u8; 10]) -> [u8; 11] {
    let mut active_zones: u16 = 0;
    let mut force_zones: u32 = 0;
    for (i, &raw) in zones.iter().enumerate() {
        let s = raw.min(8);
        if s > 0 {
            let force_val = ((s - 1) & 0x07) as u32;
            force_zones |= force_val << (3 * i);
            active_zones |= 1u16 << i;
        }
    }
    if active_zones == 0 {
        return encode_off();
    }
    let az = active_zones.to_le_bytes();
    let fz = force_zones.to_le_bytes();
    [
        TriggerOpcode::Feedback as u8,
        az[0], az[1],
        fz[0], fz[1], fz[2], fz[3],
        0, 0, 0, 0,
    ]
}

pub fn encode_slope_feedback(
    start_pos: u8,
    end_pos: u8,
    start_strength: u8,
    end_strength: u8,
) -> [u8; 11] {
    let sp = start_pos.min(8);
    let ep = end_pos.clamp(sp + 1, 9);
    let ss = start_strength.clamp(1, 8);
    let es = end_strength.clamp(1, 8);
    let mut zones = [0u8; 10];
    let slope = (es as f32 - ss as f32) / (ep as f32 - sp as f32);
    for i in sp..10 {
        if i <= ep {
            let v = (ss as f32 + slope * (i - sp) as f32).round();
            zones[i as usize] = v.clamp(1.0, 8.0) as u8;
        } else {
            zones[i as usize] = es;
        }
    }
    encode_multi_feedback(&zones)
}

pub fn encode_weapon(start: u8, end: u8, strength: u8) -> [u8; 11] {
    let sp = start.clamp(2, 7);
    let ep = end.clamp(sp + 1, 8);
    let s = strength.min(8);
    if s == 0 {
        return encode_off();
    }
    let mask: u16 = (1u16 << sp) | (1u16 << ep);
    let m = mask.to_le_bytes();
    [
        TriggerOpcode::Weapon as u8,
        m[0], m[1],
        (s - 1) & 0x07,
        0, 0, 0, 0, 0, 0, 0,
    ]
}

pub fn encode_vibration(position: u8, amplitude: u8, frequency: u8) -> [u8; 11] {
    let pos = position.min(9);
    let amp = amplitude.min(8);
    if amp == 0 || frequency == 0 {
        return encode_off();
    }
    let mut zones = [0u8; 10];
    for z in &mut zones[pos as usize..] {
        *z = amp;
    }
    encode_multi_vibration(frequency, &zones)
}

pub fn encode_multi_vibration(frequency: u8, zones: &[u8; 10]) -> [u8; 11] {
    if frequency == 0 {
        return encode_off();
    }
    let mut active_zones: u16 = 0;
    let mut amp_zones: u32 = 0;
    for (i, &raw) in zones.iter().enumerate() {
        let a = raw.min(8);
        if a > 0 {
            let val = ((a - 1) & 0x07) as u32;
            amp_zones |= val << (3 * i);
            active_zones |= 1u16 << i;
        }
    }
    if active_zones == 0 {
        return encode_off();
    }
    let az = active_zones.to_le_bytes();
    let fz = amp_zones.to_le_bytes();
    [
        TriggerOpcode::Vibration as u8,
        az[0], az[1],
        fz[0], fz[1], fz[2], fz[3],
        0, 0,
        frequency,
        0,
    ]
}

pub fn encode_bow(start: u8, end: u8, strength: u8, snap_force: u8) -> [u8; 11] {
    let sp = start.min(7);
    let ep = end.clamp(sp + 1, 8);
    let s = strength.min(8);
    let sf = snap_force.min(8);
    if s == 0 || sf == 0 {
        return encode_off();
    }
    let mask: u16 = (1u16 << sp) | (1u16 << ep);
    let m = mask.to_le_bytes();
    let force_pair: u8 = ((s - 1) & 0x07) | (((sf - 1) & 0x07) << 3);
    [
        TriggerOpcode::Bow as u8,
        m[0], m[1],
        force_pair,
        0, 0, 0, 0, 0, 0, 0,
    ]
}

pub fn encode_galloping(
    start: u8,
    end: u8,
    first_foot: u8,
    second_foot: u8,
    frequency: u8,
) -> [u8; 11] {
    if frequency == 0 {
        return encode_off();
    }
    let sp = start.min(8);
    let ep = end.clamp(sp + 1, 9);
    let f1 = first_foot.min(6);
    let f2 = second_foot.clamp(f1 + 1, 7);
    let mask: u16 = (1u16 << sp) | (1u16 << ep);
    let m = mask.to_le_bytes();
    let ratio: u8 = (f2 & 0x07) | ((f1 & 0x07) << 3);
    [
        TriggerOpcode::Galloping as u8,
        m[0], m[1],
        ratio,
        frequency,
        0, 0, 0, 0, 0, 0,
    ]
}

pub fn encode_machine(
    start: u8,
    end: u8,
    amp_a: u8,
    amp_b: u8,
    frequency: u8,
    period: u8,
) -> [u8; 11] {
    if frequency == 0 {
        return encode_off();
    }
    let sp = start.min(8);
    let ep = end.clamp(sp + 1, 9);
    let mask: u16 = (1u16 << sp) | (1u16 << ep);
    let m = mask.to_le_bytes();
    let pair: u8 = (amp_a.min(7) & 0x07) | ((amp_b.min(7) & 0x07) << 3);
    [
        TriggerOpcode::Machine as u8,
        m[0], m[1],
        pair,
        frequency,
        period,
        0, 0, 0, 0, 0,
    ]
}
