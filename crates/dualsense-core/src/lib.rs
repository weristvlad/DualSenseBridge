//! Cross-platform Sony DualSense HID protocol, adaptive triggers, 6-DOF IMU fusion,
//! Bluetooth audio/haptics packet builders, Marbles physics + modal DSP, and procedural haptics synth.

pub mod crc;
pub mod ffi;
pub mod haptics;
pub mod imu;
pub mod marbles;
pub mod reports;
pub mod triggers;

pub use crc::{
    crc32_seeded, fill_crc, verify_crc, SEED_BT_FEATURE_GET, SEED_BT_FEATURE_SET, SEED_BT_INPUT,
    SEED_BT_OUTPUT,
};
pub use haptics::{
    bt_build_audio_0x36, bt_build_audio_0x36_with_state, bt_build_audio_0x39,
    bt_build_audio_control, bt_build_haptics_0x32, resample_512_to_480_stereo,
    SincResampler512To480, SynthEngine, EVT_ABS_PULSE, EVT_BOW_CREAK, EVT_BOW_RELEASE,
    EVT_GEAR_SHIFT, EVT_IMPACT_BOOM, EVT_MACHINE_GUN, EVT_PISTOL_SHOT, EVT_SAFE_PIN_LOCK,
    EVT_SAFE_TUMBLER, EVT_SAFE_VAULT_OPEN, EVT_SHOTGUN_BLAST, EVT_TOUCHPAD_CLICK,
    REPORT_BT_0X32_SIZE, REPORT_BT_0X36_SIZE, REPORT_BT_0X39_SIZE, SYNTH_ENGINE,
    SYNTH_FOOTSTEPS, SYNTH_FREQ_SWEEP, SYNTH_IMPACT_LOOP, SYNTH_PURE_TONE, SYNTH_RAIN,
    SYNTH_SILENT, SYNTH_TERRAIN,
};
pub use imu::{ImuFilter, ImuOutput};
pub use marbles::{
    MarbleBody, MarbleEngine, MarbleSnapshot, DEFAULT_MARBLE_COUNT, MAT_GLASS, MAT_STEEL,
    MAT_TUNGSTEN, MAT_WOOD, MAX_MARBLES,
};
pub use reports::{
    classify_input_packet, parse_input_report, AudioOutputPath, ChargingState, DualSenseInput,
    FirmwareInfo, HardwareInfo, ImuCalibration, IncomingPacketKind, LedBrightness,
    MultiPairingInfo, MuteLedMode, OutputReportCommand, PairingInfo, PairingSlot, TouchPoint,
    Transport,
};
pub use triggers::{TriggerEffect, TriggerOpcode};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi::*;

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        let s = hex.trim();
        assert_eq!(s.len() % 2, 0);
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn test_captured_feature_reports_05_09_0b_20_22() {
        // Feature 0x05 (41B): Factory IMU Calibration
        let f05 = hex_to_bytes(
            "050100feff00008a2278dd642298ddc02240dd1c021c02ae1fd4dfb71fa7df652092e00100a9b843ed",
        );
        assert_eq!(f05.len(), 41);
        let cal = ImuCalibration::parse(&f05, true).expect("parse 0x05");
        assert!(cal.valid);
        assert!(cal.crc_valid);
        assert_eq!(cal.gyro_bias, [1, -2, 0]);
        assert_eq!(cal.gyro_speed_plus, 540);
        assert_eq!(cal.gyro_speed_minus, 540);
        for s in cal.gyro_scale {
            assert!(s > 0.05 && s < 0.08, "unexpected gyro_scale: {s}");
        }
        for s in cal.accel_scale {
            assert!((s - 1.0 / 8192.0).abs() < 0.00002, "unexpected accel_scale: {s}");
        }

        // Feature 0x09 (20B): Active Pairing Info
        let f09 = hex_to_bytes("093515a64b2fd40825007731951ee95cbe4ee18e");
        assert_eq!(f09.len(), 20);
        let p09 = PairingInfo::parse(&f09, true).expect("parse 0x09");
        assert!(p09.valid);
        assert!(p09.crc_valid);
        assert_eq!(p09.controller_mac, [0xD4, 0x2F, 0x4B, 0xA6, 0x15, 0x35]);
        assert_eq!(p09.host_mac, [0x5C, 0xE9, 0x1E, 0x95, 0x31, 0x77]);

        // Feature 0x0B (42B): 4-device multi-pairing
        let f0b = hex_to_bytes(
            "0b3515a64b2fd4082500007731951ee95c000000000000000198064345691800000000000000114bc646",
        );
        assert_eq!(f0b.len(), 42);
        let mp = MultiPairingInfo::parse(&f0b, true).expect("parse 0x0B");
        assert!(mp.valid);
        assert!(mp.crc_valid);
        assert_eq!(mp.controller_mac, [0xD4, 0x2F, 0x4B, 0xA6, 0x15, 0x35]);
        assert!(mp.slots[0].is_paired);
        assert_eq!(mp.slots[0].host_mac, [0x5C, 0xE9, 0x1E, 0x95, 0x31, 0x77]);
        assert!(!mp.slots[1].is_paired);
        assert!(mp.slots[2].is_paired);
        assert_eq!(mp.slots[2].flags, 0x01);
        assert_eq!(mp.slots[2].host_mac, [0x18, 0x69, 0x45, 0x43, 0x06, 0x98]);
        assert!(!mp.slots[3].is_paired);

        // Feature 0x20 (64B): Firmware Info ("Mar 17 2026", "16:18:15", 0x0641)
        let f20 = hex_to_bytes(
            "204d6172203137203230323631363a31383a313503000e00160900000a000d0100a801000000000000000000410600000e0004000a0002000a000000d1e3938f",
        );
        assert_eq!(f20.len(), 64);
        let fw = FirmwareInfo::parse(&f20, true).expect("parse 0x20");
        assert!(fw.valid);
        assert!(fw.crc_valid);
        assert_eq!(fw.build_date_str(), "Mar 17 2026");
        assert_eq!(fw.build_time_str(), "16:18:15");
        assert_eq!(fw.update_version, 0x0641);

        // Feature 0x22 (64B): Hardware Info ("AP58508")
        let f22 = hex_to_bytes(
            "220300160900000a000d010000000000003515a64b2fd40a0002000a000000050000001d6c0e1f04010103000041503538353038060e000400330600b32bf3bb",
        );
        assert_eq!(f22.len(), 64);
        let hw = HardwareInfo::parse(&f22, true).expect("parse 0x22");
        assert!(hw.valid);
        assert!(hw.crc_valid);
        assert_eq!(hw.board_id_str(), "AP58508");
        assert_eq!(hw.controller_mac, [0xD4, 0x2F, 0x4B, 0xA6, 0x15, 0x35]);
    }

    #[test]
    fn test_captured_input_0x31_and_imu_fusion() {
        let f05 = hex_to_bytes(
            "050100feff00008a2278dd642298ddc02240dd1c021c02ae1fd4dfb71fa7df652092e00100a9b843ed",
        );
        let cal = ImuCalibration::parse(&f05, true).unwrap();

        let in31 = hex_to_bytes(
            "31117f818080000001080000005dca0b490000ffff0000b3ffcc1fb7055dbd416b0d80000000800000000009090000000000dc73426b08000069d6c8856a687b720000000000000000007ccf961b",
        );
        assert_eq!(in31.len(), 78);
        assert_eq!(
            classify_input_packet(&in31, Transport::Bluetooth),
            IncomingPacketKind::State
        );
        let state = parse_input_report(&in31, Transport::Bluetooth).expect("parse 0x31");
        assert!(state.is_enhanced);
        assert!(state.crc_valid);
        assert_eq!(state.bt_seq, 1);
        assert_eq!(state.lx, 0x7f);
        assert_eq!(state.ly, 0x81);
        assert_eq!(state.dpad, 8);
        assert_eq!(state.gyro_raw, [0, -1, 0]);
        assert_eq!(state.accel_raw, [-77, 8140, 1463]);
        assert_eq!(state.battery_percent, 85);

        let mut imu = ImuFilter::new();
        imu.set_calibration(Some(cal));
        let out = imu.update(&state);
        assert!((out.dt_sec - 0.004).abs() < 1e-6);
        assert!((out.accel_g[1] - 1.0).abs() < 0.05);
        assert!(out.pitch_deg < -5.0 && out.pitch_deg > -16.0);
        assert!(out.yaw_deg.abs() < 1e-3);
    }

    #[test]
    fn test_trigger_opcodes_and_ffi_specs() {
        let cases = [
            (TriggerEffect::Off, TriggerOpcode::Off as u8),
            (TriggerEffect::Feedback { position: 3, strength: 6 }, TriggerOpcode::Feedback as u8),
            (TriggerEffect::Weapon { start: 2, end: 5, strength: 8 }, TriggerOpcode::Weapon as u8),
            (TriggerEffect::Vibration { position: 2, amplitude: 6, frequency: 40 }, TriggerOpcode::Vibration as u8),
            (
                TriggerEffect::SlopeFeedback {
                    start_pos: 1,
                    end_pos: 8,
                    start_strength: 2,
                    end_strength: 8,
                },
                TriggerOpcode::Feedback as u8,
            ),
            (
                TriggerEffect::MultiPositionFeedback { zones: [1, 2, 3, 4, 5, 6, 7, 8, 8, 8] },
                TriggerOpcode::Feedback as u8,
            ),
            (
                TriggerEffect::MultiPositionVibration {
                    frequency: 35,
                    zones: [0, 0, 4, 4, 6, 6, 8, 8, 8, 8],
                },
                TriggerOpcode::Vibration as u8,
            ),
            (
                TriggerEffect::Bow { start: 2, end: 7, strength: 6, snap_force: 7 },
                TriggerOpcode::Bow as u8,
            ),
            (
                TriggerEffect::Galloping {
                    start: 1,
                    end: 8,
                    first_foot: 2,
                    second_foot: 5,
                    frequency: 24,
                },
                TriggerOpcode::Galloping as u8,
            ),
            (
                TriggerEffect::Machine {
                    start: 2,
                    end: 8,
                    amp_a: 3,
                    amp_b: 7,
                    frequency: 30,
                    period: 2,
                },
                TriggerOpcode::Machine as u8,
            ),
            (
                TriggerEffect::SimpleFeedback { position: 2, strength: 5 },
                TriggerOpcode::SimpleFeedback as u8,
            ),
            (
                TriggerEffect::SimpleWeapon { start: 2, end: 6, strength: 7 },
                TriggerOpcode::SimpleWeapon as u8,
            ),
            (
                TriggerEffect::SimpleVibration { position: 1, amplitude: 5, frequency: 30 },
                TriggerOpcode::SimpleVibration as u8,
            ),
        ];

        for (eff, expected_opcode) in cases {
            let enc = eff.encode();
            assert_eq!(enc[0], expected_opcode);
        }

        // Verify FFI DsTriggerSpec conversion
        let spec = DsTriggerSpec {
            mode: 7, // DS_TRIG_BOW
            p0: 2,
            p1: 7,
            p2: 5,
            p3: 6,
            p4: 0,
            p5: 0,
            zones: [0; 10],
        };
        let mut out_11 = [0u8; 11];
        unsafe { ds_encode_trigger(&spec, out_11.as_mut_ptr()) };
        assert_eq!(out_11[0], TriggerOpcode::Bow as u8);
    }

    #[test]
    fn test_bt_packets_crc_and_resampler() {
        let ctrl = bt_build_audio_control(5, true);
        assert_eq!(ctrl.len(), 142);
        assert_eq!(ctrl[0], 0x32);
        assert_eq!(ctrl[1], 0x50);
        assert_eq!(ctrl[2], 0x91);
        assert_eq!(ctrl[3], 1);
        assert_eq!(ctrl[4], 3);
        assert!(verify_crc(SEED_BT_OUTPUT, &ctrl));

        let hap_64 = [17i8; 64];
        let p32_single = bt_build_haptics_0x32(3, 9, 64, false, &hap_64);
        assert_eq!(p32_single.len(), 142);
        assert_eq!(p32_single[3], 4);
        assert_eq!(p32_single[4], 0b0110_0110);
        assert_eq!(p32_single[8], 0x92);
        assert_eq!(p32_single[9], 64);
        assert_eq!(p32_single[10], 17);
        assert!(verify_crc(SEED_BT_OUTPUT, &p32_single));

        let hap_128 = [-42i8; 128];
        let p32_double = bt_build_haptics_0x32(4, 10, 128, true, &hap_128);
        assert_eq!(p32_double[4], 0b0110_0111);
        assert_eq!(p32_double[8], 0xD2);
        assert_eq!(p32_double[137], (-42i8) as u8);
        assert!(verify_crc(SEED_BT_OUTPUT, &p32_double));

        let opus_200 = [0xABu8; 200];
        let p36 = bt_build_audio_0x36(7, 12, 64, true, false, &hap_64, &opus_200);
        assert_eq!(p36.len(), 398);
        assert_eq!(p36[0], 0x36);
        assert_eq!(p36[4], 0xFE);
        assert_eq!(p36[5..10], [64, 64, 64, 64, 64]);
        assert_eq!(p36[77], 0x96);
        assert_eq!(p36[78], 200);
        assert_eq!(p36[79], 0xAB);
        assert_eq!(p36[278], 0xAB);
        assert!(verify_crc(SEED_BT_OUTPUT, &p36));

        let opus_400 = [0xCDu8; 400];
        let p39 = bt_build_audio_0x39(2, 33, 128, false, true, &hap_128, &opus_400);
        assert_eq!(p39.len(), 547);
        assert_eq!(p39[0], 0x39);
        assert_eq!(p39[4], 0b0111_1111);
        assert_eq!(p39[5..9], [128, 128, 128, 128]);
        assert_eq!(p39[10], 0xD2);
        assert_eq!(p39[140], 0xD3);
        assert_eq!(p39[141], 200);
        assert_eq!(p39[142], 0xCD);
        assert_eq!(p39[541], 0xCD);
        assert!(verify_crc(SEED_BT_OUTPUT, &p39));

        // Linear resampler 512 -> 480 preserves ramp & DC accurately
        let mut src = [0.0f32; 1024];
        for i in 0..512 {
            src[i * 2] = i as f32 / 511.0;
            src[i * 2 + 1] = -0.5;
        }
        let mut dst = [0.0f32; 960];
        resample_512_to_480_stereo(&src, &mut dst);
        assert!((dst[0] - 0.0).abs() < 1e-5);
        let expected_end = (479.0f32 * (512.0 / 480.0)) / 511.0;
        assert!((dst[958] - expected_end).abs() < 1e-4);
        assert!((dst[1] + 0.5).abs() < 1e-5);
        assert!((dst[959] + 0.5).abs() < 1e-5);
    }

    #[test]
    fn test_imu_madgwick_flat_tilt_drift_and_reset() {
        let mut imu = ImuFilter::new();

        // Flat on desk: accel = [0, +8192, 0] -> identity quat, roll=0, pitch=0, yaw=0
        let mut pkt = DualSenseInput::default();
        pkt.is_enhanced = true;
        pkt.accel_raw = [0, 8192, 0];
        pkt.gyro_raw = [0, 0, 0];
        pkt.sensor_timestamp = 10_000;

        let out0 = imu.update(&pkt);
        assert!((out0.dt_sec - 0.004).abs() < 1e-6);
        assert!((out0.quat[0] - 1.0).abs() < 1e-4);
        assert!(out0.roll_deg.abs() < 0.1);
        assert!(out0.pitch_deg.abs() < 0.1);
        assert!(out0.yaw_deg.abs() < 0.1);

        // Timestamp clamping test (3 MHz ticks: 12000 ticks = 4ms, 100 ticks -> clamped 0.0005, 500000 ticks -> clamped 0.05)
        pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(100);
        let out_min_dt = imu.update(&pkt);
        assert!((out_min_dt.dt_sec - 0.0005).abs() < 1e-6);

        pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(500_000);
        let out_max_dt = imu.update(&pkt);
        assert!((out_max_dt.dt_sec - 0.05).abs() < 1e-6);

        // Drift calibration over 120 samples with constant small gyro bias
        imu.start_drift_calibration();
        pkt.gyro_raw = [32, -16, 16]; // ~2 dps, -1 dps, +1 dps
        for step in 0..120 {
            pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(12_000);
            let out = imu.update(&pkt);
            if step < 119 {
                assert!(out.drift_calibrating);
            } else {
                assert!(!out.drift_calibrating);
                assert!((out.drift_progress - 1.0).abs() < 1e-6);
                assert!(out.gyro_dps[0].abs() < 1e-4);
                assert!(out.gyro_dps[1].abs() < 1e-4);
                assert!(out.gyro_dps[2].abs() < 1e-4);
            }
        }

        // Yaw integration (100 dps around Y for 0.4s -> ~40 deg yaw)
        let yaw_raw = (100.0 / (2048.0 / 32767.0)) as i16 - 16;
        pkt.gyro_raw = [32, yaw_raw, 16];
        for _ in 0..100 {
            pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(12_000);
            imu.update(&pkt);
        }
        pkt.gyro_raw = [32, -16, 16];
        pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(12_000);
        let turned = imu.update(&pkt);
        assert!(turned.yaw_deg.abs() > 30.0);

        // Reset orientation zeros yaw cleanly & aligns to gravity
        imu.reset_orientation();
        pkt.sensor_timestamp = pkt.sensor_timestamp.wrapping_add(12_000);
        let reset = imu.update(&pkt);
        assert!(reset.yaw_deg.abs() < 0.2);
        assert!(reset.roll_deg.abs() < 0.2);
        assert!(reset.pitch_deg.abs() < 0.2);

        // Verify gyro pitch-up (+X) agrees with accelerometer tilt (-Z) in Madgwick filter
        let mut imu2 = ImuFilter::new();
        let mut p2 = DualSenseInput::default();
        p2.is_enhanced = true;
        p2.accel_raw = [0, 8192, 0];
        p2.sensor_timestamp = 0;
        imu2.update(&p2);
        // Pitch up +90 deg/s for 0.3s (~27 deg), then hold tilted accel [0, cos(27), -sin(27)]
        let pitch_raw = (90.0 / (2048.0 / 32767.0)) as i16;
        p2.gyro_raw = [pitch_raw, 0, 0];
        for i in 1..=75 {
            let deg = (i as f32) * 0.36;
            let rad = deg.to_radians();
            p2.accel_raw = [0, (8192.0 * rad.cos()) as i16, (-8192.0 * rad.sin()) as i16];
            p2.sensor_timestamp = p2.sensor_timestamp.wrapping_add(12_000);
            imu2.update(&p2);
        }
        p2.gyro_raw = [0, 0, 0];
        p2.sensor_timestamp = p2.sensor_timestamp.wrapping_add(12_000);
        let pitched = imu2.update(&p2);
        assert!(
            (pitched.pitch_deg - 27.0).abs() < 1.0,
            "expected ~+27 deg pitch, got {}",
            pitched.pitch_deg
        );
    }

    #[test]
    fn test_marbles_physics_spatial_panning_and_materials() {
        // Test Left vs Right wall impact spatial panning
        let mut left_engine = MarbleEngine::new(1);
        left_engine.configure(1, MAT_STEEL, 0.85, 0.05, 1.0, 1.0);
        left_engine.shake_impulse(-10.0, 0.0);
        for _ in 0..25 {
            left_engine.step(1.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.004);
        }
        let mut spk = [0.0f32; 1024];
        let mut hap = [0.0f32; 1024];
        let mut bt = [0i8; 64];
        left_engine.render_block(&mut spk, &mut hap, &mut bt);

        let snap_l = left_engine.snapshot();
        assert!(snap_l.total_collisions > 0);
        let rms_hap_l: f32 = hap.chunks_exact(2).map(|c| c[0] * c[0]).sum();
        let rms_hap_r: f32 = hap.chunks_exact(2).map(|c| c[1] * c[1]).sum();
        assert!(
            rms_hap_l > rms_hap_r * 3.0,
            "left impact should dominate left palm: L={rms_hap_l} R={rms_hap_r}"
        );
        assert!(bt.iter().any(|&b| b != 0));

        // Test all 4 materials produce distinct audible & haptic energy without NaN
        for mat in [MAT_STEEL, MAT_GLASS, MAT_TUNGSTEN, MAT_WOOD] {
            let mut eng = MarbleEngine::new(8);
            eng.configure(8, mat, 0.75, 0.1, 1.0, 1.0);
            eng.shake_impulse(8.0, -5.0);
            for _ in 0..30 {
                eng.step(-0.8, 0.8, 0.4, 20.0, 80.0, -15.0, 0.004);
            }
            eng.render_block(&mut spk, &mut hap, &mut bt);
            assert!(spk.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            assert!(hap.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            let spk_energy: f32 = spk.iter().map(|v| v * v).sum();
            let hap_energy: f32 = hap.iter().map(|v| v * v).sum();
            assert!(spk_energy > 0.01, "mat {mat} speaker silent");
            assert!(hap_energy > 0.01, "mat {mat} haptic silent");
        }
    }

    #[test]
    fn test_synth_modes_events_engine_and_audio_to_haptics() {
        let mut synth = SynthEngine::new();
        let mut spk = [0.0f32; 1024];
        let mut hap = [0.0f32; 1024];
        let mut bt = [0i8; 64];

        // Test all 7 active continuous modes
        for mode in 1u8..=7 {
            synth.set_mode(mode, 120.0, 0.5, 0.8, 1.0, 1.0);
            let mut total_hap = 0.0f32;
            for _ in 0..4 {
                synth.render_block(&mut spk, &mut hap, &mut bt);
                total_hap += hap.iter().map(|v| v * v).sum::<f32>();
                assert!(spk.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
                assert!(hap.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
            }
            assert!(total_hap > 0.01, "mode {mode} produced silence");
        }

        // Test all 12 one-shot showcase events
        synth.set_mode(SYNTH_SILENT, 0.0, 0.0, 0.0, 1.0, 1.0);
        for evt in 1u8..=12 {
            synth.trigger_event(evt, 1.0, 0.0);
            synth.render_block(&mut spk, &mut hap, &mut bt);
            let e_spk: f32 = spk.iter().map(|v| v * v).sum();
            let e_hap: f32 = hap.iter().map(|v| v * v).sum();
            assert!(e_spk > 1e-4, "event {evt} speaker silent");
            assert!(e_hap > 1e-4, "event {evt} haptic silent");
        }

        // Test supercar live engine + ABS pulsing
        synth.set_engine(true, 0.7, 0.9, 0.8);
        synth.render_block(&mut spk, &mut hap, &mut bt);
        let e_eng: f32 = hap.iter().map(|v| v * v).sum();
        assert!(e_eng > 1.0);
        synth.set_engine(false, 0.0, 0.0, 0.0);

        // Test audio_to_haptics Butterworth LPF (passes 60 Hz, strongly attenuates 4 kHz)
        let mut low_in = [0.0f32; 1024];
        let mut high_in = [0.0f32; 1024];
        for i in 0..512 {
            let t = i as f32 / 48_000.0;
            let lo = (core::f32::consts::TAU * 60.0 * t).sin() * 0.6;
            let hi = (core::f32::consts::TAU * 4000.0 * t).sin() * 0.6;
            low_in[i * 2] = lo;
            low_in[i * 2 + 1] = lo;
            high_in[i * 2] = hi;
            high_in[i * 2 + 1] = hi;
        }
        let mut out_low = [0.0f32; 1024];
        let mut out_high = [0.0f32; 1024];
        for _ in 0..4 {
            synth.audio_to_haptics(&low_in, 150.0, 1.0, 100, &mut out_low, &mut bt);
        }
        let mut synth2 = SynthEngine::new();
        for _ in 0..4 {
            synth2.audio_to_haptics(&high_in, 150.0, 1.0, 100, &mut out_high, &mut bt);
        }
        let rms_low: f32 = out_low.iter().map(|v| v * v).sum();
        let rms_high: f32 = out_high.iter().map(|v| v * v).sum();
        assert!(rms_low > rms_high * 100.0, "LPF failed: low={rms_low} high={rms_high}");
        assert!(bt.iter().all(|&b| b.abs() <= 100));
    }

    #[test]
    fn test_ffi_end_to_end() {
        use core::mem::size_of;
        assert_eq!(size_of::<TouchPoint>(), 6);
        assert_eq!(size_of::<DualSenseInput>(), 80);
        assert_eq!(size_of::<DsTriggerSpec>(), 17);
        assert_eq!(size_of::<DsOutputSpec>(), 80);
        assert_eq!(size_of::<ImuCalibration>(), 72);
        assert_eq!(size_of::<PairingInfo>(), 17);
        assert_eq!(size_of::<MultiPairingInfo>(), 47);
        assert_eq!(size_of::<FirmwareInfo>(), 52);
        assert_eq!(size_of::<HardwareInfo>(), 36);
        assert_eq!(size_of::<ImuOutput>(), 64);
        assert_eq!(size_of::<MarbleBody>(), 28);
        assert_eq!(size_of::<MarbleSnapshot>(), 704);

        unsafe {
            let imu = ds_imu_new();
            assert!(!imu.is_null());
            let mut out_imu = ImuOutput::default();
            let mut inp = DualSenseInput::default();
            inp.is_enhanced = true;
            inp.accel_raw = [0, 8192, 0];
            ds_imu_update(imu, &inp, &mut out_imu);
            assert!((out_imu.quat[0] - 1.0).abs() < 1e-4);
            ds_imu_free(imu);

            let m = ds_marbles_new(8);
            assert!(!m.is_null());
            ds_marbles_shake_impulse(m, 5.0, 2.0);
            ds_marbles_step(m, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.004);
            let mut snap = MarbleSnapshot::default();
            ds_marbles_get_snapshot(m, &mut snap);
            assert_eq!(snap.count, 8);
            ds_marbles_free(m);

            let s = ds_synth_new();
            assert!(!s.is_null());
            ds_synth_trigger_event(s, EVT_SAFE_VAULT_OPEN, 1.0, 0.0);
            let mut spk = [0.0f32; 1024];
            let mut hap = [0.0f32; 1024];
            let mut bt = [0i8; 64];
            ds_synth_render_block(s, spk.as_mut_ptr(), hap.as_mut_ptr(), bt.as_mut_ptr());
            assert!(hap.iter().any(|&v| v.abs() > 1e-4));
            ds_synth_free(s);

            let mut ka = [0u8; 78];
            ds_encode_keepalive_bt(2, 0x12345678, ka.as_mut_ptr());
            assert_eq!(ka[0], 0x31);
            assert_eq!(ka[1], 0x20);
            assert!(verify_crc(SEED_BT_OUTPUT, &ka));
        }
    }

    #[test]
    fn test_ps5_embedded_0x36_and_sinc_resampler() {
        let mut cmd = OutputReportCommand::default();
        cmd.update_lightbar = true;
        cmd.lightbar_r = 10;
        cmd.lightbar_g = 200;
        cmd.lightbar_b = 255;
        cmd.host_timestamp = 0x1357_2468;
        let usb63 = cmd.encode_usb();
        let mut usb = [0u8; 64];
        usb[..63].copy_from_slice(&usb63);
        usb[63] = 0x5A; // Verify DualSense Edge byte 63 survives embedded 0x36!

        let hap = [12i8; 64];
        let mut opus = [0u8; 200];
        opus[0] = 0xF4;
        let pkt = bt_build_audio_0x36_with_state(3, 17, 56, false, false, &usb, &hap, Some(&opus));
        assert_eq!(pkt[75], 0x5A);
        assert_eq!(pkt[0], 0x36);
        assert_eq!(pkt[1], 0x30);
        assert_eq!(pkt[2], 0x91);
        assert_eq!(pkt[3], 7);
        assert_eq!(pkt[9], 56);
        assert_eq!(pkt[10], 17);
        assert_eq!(pkt[11], 0x90);
        assert_eq!(pkt[12], 63);
        assert_eq!(pkt[76], 0x92);
        assert_eq!(pkt[142], 0x93);
        assert_eq!(pkt[144], 0xF4);
        assert!(verify_crc(SEED_BT_OUTPUT, &pkt));

        // Verify SincResampler512To480 unity DC gain and smooth sine continuity across block boundary
        let mut resamp = SincResampler512To480::new();
        let dc_in = [0.75f32; 1024];
        let mut out = [0.0f32; 960];
        resamp.process(&dc_in, &mut out);
        resamp.process(&dc_in, &mut out);
        for &v in &out {
            assert!((v - 0.75).abs() < 1e-4, "DC ripple {v}");
        }

        // Seamless 440 Hz sine wave across 4 consecutive blocks
        resamp.reset();
        let mut phase = 0.0f64;
        let dphase = core::f64::consts::TAU * 440.0 / 48_000.0;
        let mut prev_last = 0.0f32;
        for blk in 0..4 {
            let mut in_buf = [0.0f32; 1024];
            for i in 0..512 {
                let s = (phase.sin() * 0.5) as f32;
                in_buf[i * 2] = s;
                in_buf[i * 2 + 1] = s;
                phase += dphase;
            }
            resamp.process(&in_buf, &mut out);
            if blk >= 2 {
                let expected_step = (out[2] - out[0]).abs();
                let seam_step = (out[0] - prev_last).abs();
                assert!(
                    (seam_step - expected_step).abs() < 0.005,
                    "seam discontinuity: seam={seam_step} expected={expected_step}"
                );
            }
            prev_last = out[479 * 2];
        }
    }
}
