//! Cross-platform Virtual Composite USB DualSense (UAC 1.0 4ch Audio + USB HID) over USB/IP 1.1.1.
//! Enables native PC game support (`libScePad` — Death Stranding 2, Spider-Man 2, Returnal, etc.)
//! including Adaptive Triggers, 4-channel HD Haptics, Controller Speaker, Gyro, and Touchpad over Bluetooth!

pub mod audio_pipe;
pub mod descriptors;
pub mod protocol;
pub mod virtual_device;

pub use audio_pipe::{
    battery_gradient_rgb, bt_feature_to_usb_feature, bt_input_0x31_to_usb_0x01,
    patch_usb_output_0x02, patch_usb_output_0x02_ext, shape_haptic_sample, BridgeAudioOptions,
    BridgeAudioPipeline, BtProtocolState, IdleLightbarMode, LightbarMode, OpusEncodeCallback,
    PLAYSTATION_BLUE_RGB,
};
pub use descriptors::{
    configuration_descriptor, device_descriptor, hid_report_descriptor, string_descriptor,
    DUALSENSE_EDGE_PID, DUALSENSE_PID, EP_AUDIO_OUT, EP_HID_IN, EP_HID_OUT, EP_MIC_IN, SONY_VID,
};
pub use protocol::{
    IsoPacketDesc, Urb, UsbIpConnection, UsbIpDevice, UsbIpDeviceInfo, UsbIpServer,
    OP_REP_DEVLIST, OP_REP_IMPORT, OP_REQ_DEVLIST, OP_REQ_IMPORT, STATUS_OK, STATUS_STALL,
    USBIP_CMD_SUBMIT, USBIP_CMD_UNLINK, USBIP_RET_SUBMIT, USBIP_RET_UNLINK, USBIP_VERSION,
};
pub use virtual_device::{VirtualDualSense, VirtualDualSenseHooks};

#[cfg(test)]
mod tests {
    use super::*;
    use dualsense_core::crc::{verify_crc, SEED_BT_OUTPUT};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn submit_urb(
        stream: &mut TcpStream,
        seq: u32,
        dir_in: bool,
        ep: u8,
        setup: [u8; 8],
        out_data: &[u8],
        in_len: usize,
    ) -> (i32, Vec<u8>) {
        let mut hdr = [0u8; 48];
        hdr[0..4].copy_from_slice(&USBIP_CMD_SUBMIT.to_be_bytes());
        hdr[4..8].copy_from_slice(&seq.to_be_bytes());
        hdr[8..12].copy_from_slice(&1u32.to_be_bytes());
        hdr[12..16].copy_from_slice(&(if dir_in { 1u32 } else { 0u32 }).to_be_bytes());
        hdr[16..20].copy_from_slice(&(ep as u32).to_be_bytes());
        let buf_len = if dir_in { in_len } else { out_data.len() };
        hdr[24..28].copy_from_slice(&(buf_len as u32).to_be_bytes());
        hdr[40..48].copy_from_slice(&setup);
        stream.write_all(&hdr).unwrap();
        if !dir_in && !out_data.is_empty() {
            stream.write_all(out_data).unwrap();
        }

        let mut ret = [0u8; 48];
        stream.read_exact(&mut ret).unwrap();
        assert_eq!(u32::from_be_bytes([ret[0], ret[1], ret[2], ret[3]]), USBIP_RET_SUBMIT);
        assert_eq!(u32::from_be_bytes([ret[4], ret[5], ret[6], ret[7]]), seq);
        let status = i32::from_be_bytes([ret[20], ret[21], ret[22], ret[23]]);
        let actual = u32::from_be_bytes([ret[24], ret[25], ret[26], ret[27]]) as usize;
        let mut data = vec![0u8; if dir_in { actual } else { 0 }];
        if dir_in && actual > 0 {
            stream.read_exact(&mut data).unwrap();
        }
        (status, data)
    }

    #[test]
    fn test_full_usbip_composite_dualsense_death_stranding_2_flow() {
        let captured_outputs = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let captured_vol = Arc::new(Mutex::new((0u8, false)));
        let audio_pipe = Arc::new(BridgeAudioPipeline::new(
            60,
            Some(Box::new(|_pcm| {
                let mut f = [0u8; 200];
                f[0] = 0xF4;
                Some(f)
            })),
        ));

        let out_c = Arc::clone(&captured_outputs);
        let vol_c = Arc::clone(&captured_vol);
        let pipe_c = Arc::clone(&audio_pipe);
        let hooks = VirtualDualSenseHooks {
            get_feature: Box::new(|id| match id {
                0x05 => Some(vec![0x05; 41]),
                0x09 => Some(bt_feature_to_usb_feature(
                    0x09,
                    &[0x09, 0x35, 0x15, 0xA6, 0x4B, 0x2F, 0xD4, 0x08, 0x25, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                    true,
                )),
                0x20 => Some(vec![0x20; 64]),
                _ => None,
            }),
            output_report: Box::new(move |bytes| {
                out_c.lock().unwrap().push(bytes.to_vec());
            }),
            audio_out_4ch: Box::new(move |pcm| {
                pipe_c.push_usb_4ch_pcm(pcm, true);
            }),
            volume_changed: Box::new(move |vol, mute| {
                *vol_c.lock().unwrap() = (vol, mute);
            }),
            ..Default::default()
        };

        let vds = Arc::new(VirtualDualSense::new("1-1", false, hooks));
        let mut srv = UsbIpServer::start(0, Arc::clone(&vds), |_| {}, |_| {}).unwrap();
        let addr = srv.local_addr();

        // 1. OP_REQ_DEVLIST (like `usbip.exe list -r 127.0.0.1`)
        {
            let mut s = TcpStream::connect(addr).unwrap();
            let mut req = [0u8; 8];
            req[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
            req[2..4].copy_from_slice(&OP_REQ_DEVLIST.to_be_bytes());
            s.write_all(&req).unwrap();

            let mut hdr = [0u8; 12];
            s.read_exact(&mut hdr).unwrap();
            assert_eq!(u16::from_be_bytes([hdr[2], hdr[3]]), OP_REP_DEVLIST);
            assert_eq!(u32::from_be_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]), 1);
            let mut dev_info = [0u8; 312 + 16]; // 312B device + 4*4B interfaces
            s.read_exact(&mut dev_info).unwrap();
            assert_eq!(u16::from_be_bytes([dev_info[300], dev_info[301]]), SONY_VID);
            assert_eq!(u16::from_be_bytes([dev_info[302], dev_info[303]]), DUALSENSE_PID);
            assert_eq!(dev_info[311], 4); // 4 interfaces
        }

        // 2. OP_REQ_IMPORT (like `usbip.exe attach -r 127.0.0.1 -b 1-1`)
        let mut s = TcpStream::connect(addr).unwrap();
        let mut imp = [0u8; 40];
        imp[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
        imp[2..4].copy_from_slice(&OP_REQ_IMPORT.to_be_bytes());
        imp[8..11].copy_from_slice(b"1-1");
        s.write_all(&imp).unwrap();
        let mut imp_rep = [0u8; 8 + 312];
        s.read_exact(&mut imp_rep).unwrap();
        assert_eq!(u16::from_be_bytes([imp_rep[2], imp_rep[3]]), OP_REP_IMPORT);

        // 3. GET_DESCRIPTOR (Device + Configuration + HID Report Descriptor)
        let (st, dev_desc) = submit_urb(&mut s, 1, true, 0, [0x80, 0x06, 0x00, 0x01, 0, 0, 18, 0], &[], 18);
        assert_eq!(st, STATUS_OK);
        assert_eq!(dev_desc.len(), 18);
        assert_eq!(u16::from_le_bytes([dev_desc[8], dev_desc[9]]), SONY_VID);
        assert_eq!(u16::from_le_bytes([dev_desc[10], dev_desc[11]]), DUALSENSE_PID);

        let (st, cfg_desc) = submit_urb(&mut s, 2, true, 0, [0x80, 0x06, 0x00, 0x02, 0, 0, 227, 0], &[], 227);
        assert_eq!(st, STATUS_OK);
        assert_eq!(cfg_desc.len(), 227);

        // 4. GET_REPORT Feature 0x09 (verify locally-administered synthetic MAC!)
        let (st, f09) = submit_urb(&mut s, 3, true, 0, [0xA1, 0x01, 0x09, 0x03, 3, 0, 20, 0], &[], 20);
        assert_eq!(st, STATUS_OK);
        assert_eq!(f09[0], 0x09);
        assert_eq!(f09[1], 0x34); // 0x35 ^ 0x01
        assert_eq!(f09[6] & 0x02, 0x02); // locally-administered bit set

        // 5. UAC 1.0 SET_CUR Speaker Volume (-12 dB -> 88%)
        let vol_le = (-12i16 * 256).to_le_bytes();
        let (st, _) = submit_urb(&mut s, 4, false, 0, [0x21, 0x01, 0x00, 0x02, 0x00, 0x02, 2, 0], &vol_le, 0);
        assert_eq!(st, STATUS_OK);
        assert_eq!(*captured_vol.lock().unwrap(), (88, false));

        // 6. Death Stranding 2 sends Adaptive Trigger Output Report 0x02 on EP 0x03
        let mut usb_out = [0u8; 63];
        usb_out[0] = 0x02;
        usb_out[1] = 0x04 | 0x08; // R2 & L2 adaptive triggers
        usb_out[11] = 0x25; // Weapon opcode on R2
        let (st, _) = submit_urb(&mut s, 5, false, EP_HID_OUT, [0; 8], &usb_out, 0);
        assert_eq!(st, STATUS_OK);
        assert_eq!(captured_outputs.lock().unwrap().len(), 1);

        // 7. Push a simulated BT 0x31 input -> read back USB 0x01 on EP 0x84
        let mut bt_in = [0u8; 78];
        bt_in[0] = 0x31;
        bt_in[2] = 0x99; // LX
        let usb_in = bt_input_0x31_to_usb_0x01(&bt_in).unwrap();
        vds.push_input(usb_in);
        let (st, read_in) = submit_urb(&mut s, 6, true, EP_HID_IN, [0; 8], &[], 64);
        assert_eq!(st, STATUS_OK);
        assert_eq!(read_in[0], 0x01);
        assert_eq!(read_in[1], 0x99);

        // 8. Verify PS5-native embedded 0x36 & 0x39 packets + audio pipeline
        let mut pcm_4ch = vec![0u8; 512 * 8];
        for i in 0..512 {
            let s16 = ((i as f32 * 0.1).sin() * 16000.0) as i16;
            let o = i * 8;
            pcm_4ch[o..o + 2].copy_from_slice(&s16.to_le_bytes());
            pcm_4ch[o + 2..o + 4].copy_from_slice(&s16.to_le_bytes());
            pcm_4ch[o + 4..o + 6].copy_from_slice(&s16.to_le_bytes());
            pcm_4ch[o + 6..o + 8].copy_from_slice(&s16.to_le_bytes());
        }
        audio_pipe.push_usb_4ch_pcm(&pcm_4ch, true);
        audio_pipe.push_usb_4ch_pcm(&pcm_4ch, true);
        assert!(audio_pipe.is_haptics_active(Duration::from_secs(1)));
        let (hap64, has_sig) = audio_pipe.pop_haptic_frame_64(1.0);
        assert!(has_sig);
        let (opus_arr_full, opus_len) = audio_pipe.take_opus_frames(1).unwrap();
        assert_eq!(opus_len, 200);
        assert_eq!(opus_arr_full[0], 0xF4);

        let mut proto = BtProtocolState::new();
        let opus_arr: [u8; 200] = opus_arr_full[..200].try_into().unwrap();
        let pkt36 = proto.build_bt_0x36_embedded_usb_state(
            &usb_out,
            &BridgeAudioOptions::default(),
            85,
            false,
            &hap64,
            Some(&opus_arr),
        );
        assert_eq!(pkt36[0], 0x36);
        assert_eq!(pkt36[2], 0x91);
        assert_eq!(pkt36[11], 0x90);
        assert_eq!(pkt36[142], 0x93);
        assert!(verify_crc(SEED_BT_OUTPUT, &pkt36));

        // Verify subtle Death Stranding 2 footsteps (~0.008 amplitude -> ±1 i8) are preserved & active
        let mut subtle_pcm = vec![0u8; 512 * 8];
        for i in 0..512 {
            let o = i * 8;
            let tiny: i16 = 260; // ~0.0079 -> ~1 in i8
            subtle_pcm[o + 4..o + 6].copy_from_slice(&tiny.to_le_bytes());
        }
        audio_pipe.clear();
        audio_pipe.push_usb_4ch_pcm(&subtle_pcm, false);
        let (sub_hap, sub_sig) = audio_pipe.pop_haptic_frame_64(1.0);
        assert!(sub_sig, "subtle footsteps must not be dropped by silence gate");
        assert!(sub_hap.iter().any(|&v| v != 0));

        // Verify trigger_power_cap uses high nibble (bits 4..7) of c[36] without clobbering haptics (bits 0..3)
        let mut opts_cap = BridgeAudioOptions::default();
        opts_cap.trigger_power_cap = 3;
        let mut raw_out = [0u8; 63];
        raw_out[0] = 0x02;
        raw_out[37] = 0x02; // existing haptic reduction in low nibble
        let patched = patch_usb_output_0x02(&raw_out, &opts_cap, 90);
        assert_eq!(patched[37], 0x32);

        // Verify narrow 2-sample gravel/footstep impulse passes through 4th-order Butterworth IIR LPF
        let mut impulse_pcm = vec![0u8; 512 * 8];
        let spike: i16 = 16000; // ~0.49 impulse on phase 7 & 8
        for idx in [7usize, 8usize] {
            let o = idx * 8;
            impulse_pcm[o + 4..o + 6].copy_from_slice(&spike.to_le_bytes());
        }
        audio_pipe.clear();
        audio_pipe.push_usb_4ch_pcm(&impulse_pcm, false);
        let (imp_hap, imp_sig) = audio_pipe.pop_haptic_frame_64_shaped(1.35, true);
        assert!(imp_sig, "narrow impulse spike must survive Butterworth decimation");
        assert!(imp_hap.iter().any(|&v| v >= 4), "footstep impulse should produce non-trivial i8 peak across frame");

        // Verify continuous 80 Hz road-vibration sine decimation produces smooth alternating cycles without dropouts
        audio_pipe.clear();
        let mut road_pcm = vec![0u8; 2048 * 8]; // 42.67 ms @ 48 kHz = 128 @ 3 kHz frames
        for i in 0..2048 {
            let v = (2.0 * std::f32::consts::PI * 80.0 * (i as f32 / 48_000.0)).sin() * 0.65;
            let s16 = (v * 32767.0) as i16;
            let o = i * 8;
            road_pcm[o + 4..o + 6].copy_from_slice(&s16.to_le_bytes());
            road_pcm[o + 6..o + 8].copy_from_slice(&s16.to_le_bytes());
        }
        audio_pipe.push_usb_4ch_pcm(&road_pcm, false);
        let (road_hap, road_len, road_sig) = audio_pipe
            .pop_haptic_frames_if_ready(2, 96, 1.0, true, false)
            .expect("primed 2-frame road vibration must pop cleanly");
        assert!(road_sig);
        assert_eq!(road_len, 128);
        assert!(road_hap[..128].iter().any(|&v| v > 50) && road_hap[..128].iter().any(|&v| v < -50));

        // Verify soft-knee footstep boost lifts quiet footsteps while keeping noise silent and explosions clean
        assert_eq!(shape_haptic_sample(0.001, 1.35, true), 0);
        let lin_step = shape_haptic_sample(0.04, 1.0, false);
        let boost_step = shape_haptic_sample(0.04, 1.35, true);
        assert!(boost_step > lin_step + 4, "boosted footstep ({boost_step}) should feel much clearer than linear ({lin_step})");
        let loud = shape_haptic_sample(1.0, 2.0, true);
        assert!(loud >= 120);

        // Verify MicMute preservation and init motor power reset
        let mut proto2 = BtProtocolState::new();
        let vol_pkt = proto2.build_bt_volume_0x31_ex(88, true, true, false);
        assert_eq!(vol_pkt[3], 0x00); // didn't clobber speaker/HP volume
        assert_eq!(vol_pkt[4], 0x02); // AllowAudioMute
        assert_eq!(vol_pkt[12], 0x70); // SpeakerMute | HeadphoneMute | MicMute preserved!
        assert!(verify_crc(SEED_BT_OUTPUT, &vol_pkt));

        let init_pkt = proto2.build_bt_init_motor_power_0x31();
        assert_eq!(init_pkt[4], 0x60); // AllowMotorPowerLevel | AllowHapticLowPassFilter
        assert_eq!(init_pkt[39], 0x00); // 100% full trigger & haptic power
        assert_eq!(init_pkt[42], 0x00); // HapticLowPassFilter off
        assert!(verify_crc(SEED_BT_OUTPUT, &init_pkt));

        // Verify active HD haptics guard strips stray zero-motor AND real-signal non-zero rumble takeover polls
        let mut stray_poll = [0u8; 64];
        stray_poll[0] = 0x02;
        stray_poll[1] = 0x03; // EnableRumbleEmulation | UseRumbleNotHaptics
        stray_poll[39] = 0x0C; // UseRumbleNotHaptics2 | EnableImprovedRumbleEmulation
        let guarded = patch_usb_output_0x02_ext(
            &stray_poll,
            &BridgeAudioOptions::default(),
            80,
            true,
            false,
            false,
            false,
            true,
            false,
        );
        assert_eq!(guarded[1] & 0x03, 0);
        assert_eq!(guarded[39] & 0x0C, 0);
        // Trigger/rumble-only packet should NOT force AllowAudioMute (c[1] & 0x02) on when orig didn't touch audio
        assert_eq!(guarded[2] & 0x02, 0);

        let mut rumble_takeover = stray_poll;
        rumble_takeover[3] = 40; // non-zero motor while Ch 3/4 HD haptics are live
        rumble_takeover[4] = 40;
        let guarded_live = patch_usb_output_0x02_ext(
            &rumble_takeover,
            &BridgeAudioOptions::default(),
            80,
            true,
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!(guarded_live[1] & 0x03, 0);
        assert_eq!(guarded_live[39] & 0x0C, 0);

        // Verify strict speaker mute + overdrive clamp (0x64) + MicMute & HeadphoneMute preservation
        let mut loud_game_out = [0u8; 64];
        loud_game_out[0] = 0x02;
        loud_game_out[1] = 0x20; // AllowSpeakerVolume
        loud_game_out[6] = 0x7F; // overdrive > 0x64
        loud_game_out[10] = 0x00; // unmuted
        let muted_hp = patch_usb_output_0x02_ext(
            &loud_game_out,
            &BridgeAudioOptions::default(),
            80,
            true,
            true,
            true,
            true,
            true,
            false,
        );
        assert_eq!(muted_hp[6], 0x64, "speaker gain must clamp to PS5 safe 0x64");
        assert_eq!(muted_hp[10] & 0x20, 0x20, "SpeakerMute must be enforced");
        assert_eq!(muted_hp[10] & 0x10, 0x10, "Hardware MicMute must be preserved");
        assert_eq!(muted_hp[10] & 0x40, 0x00, "HeadphoneMute must stay off when unmuted on host");

        // Verify speaker-off noise gate ignores -68 dBFS floor noise (12/32768) while waking on real audio
        audio_pipe.clear();
        let mut floor_noise = vec![0u8; 512 * 8];
        for i in 0..512 {
            let n16: i16 = if (i & 1) == 0 { 12 } else { -12 };
            let o = i * 8;
            floor_noise[o..o + 2].copy_from_slice(&n16.to_le_bytes());
            floor_noise[o + 2..o + 4].copy_from_slice(&n16.to_le_bytes());
        }
        audio_pipe.push_usb_4ch_pcm(&floor_noise, true);
        assert!(!audio_pipe.is_speaker_active(Duration::from_secs(1)));

        let mut real_spk = vec![0u8; 512 * 8];
        for i in 0..512 {
            let s16 = (0.05 * 32767.0) as i16;
            let o = i * 8;
            real_spk[o..o + 2].copy_from_slice(&s16.to_le_bytes());
            real_spk[o + 2..o + 4].copy_from_slice(&s16.to_le_bytes());
        }
        audio_pipe.push_usb_4ch_pcm(&real_spk, true);
        assert!(audio_pipe.is_speaker_active(Duration::from_secs(1)));

        // Verify consistent pre-increment pkt_counter across 0x39 <-> 0x32 <-> 0x36 transitions
        let mut proto3 = BtProtocolState::new();
        let pkt39 = proto3.build_bt_0x39(36, false, false, &[0i8; 128], &[0u8; 400]);
        assert_eq!(pkt39[9], 2);
        let pkt32_2 = proto3.build_bt_0x32_haptics(36, false, &[0i8; 128]);
        assert_eq!(pkt32_2[7], 4);
        let pkt36_1 = proto3.build_bt_0x36(36, false, false, &[0i8; 64], &[0u8; 200]);
        assert_eq!(pkt36_1[10], 5);
        let pkt39_2 = proto3.build_bt_0x39(36, false, false, &[0i8; 128], &[0u8; 400]);
        assert_eq!(pkt39_2[9], 7);

        // Verify take_opus_frames(2) never pops & drops a single Opus frame when only 1 frame is queued
        let pipe2 = BridgeAudioPipeline::new(60, Some(Box::new(|_pcm| Some([0xF4u8; 200]))));
        let mut single_blk = vec![0u8; 512 * 8];
        for i in 0..512 {
            let s16 = (0.1 * 32767.0) as i16;
            single_blk[i * 8..i * 8 + 2].copy_from_slice(&s16.to_le_bytes());
        }
        pipe2.push_usb_4ch_pcm_ex(&single_blk, true, false); // 1 block -> 1 opus frame
        assert!(pipe2.take_opus_frames(2).is_none());
        pipe2.push_usb_4ch_pcm_ex(&single_blk, true, false); // 2nd block -> 2 frames (< prime_target 3)
        pipe2.push_usb_4ch_pcm_ex(&single_blk, true, false); // 3rd block -> 3 frames, primes Opus
        assert_eq!(pipe2.opus_frames_ready(), 3);
        assert!(pipe2.take_opus_frames(2).is_some()); // pops 2, leaves 1 frame while primed
        assert_eq!(pipe2.opus_frames_ready(), 1);
        assert!(pipe2.take_opus_frames(2).is_none(), "must NOT pop partial 1 frame when requesting 2");
        let single_pop = pipe2.take_opus_frames(1).expect("1st frame must still be intact for take_opus_frames(1)");
        assert_eq!(single_pop.1, 200);

        drop(s);
        srv.stop();
    }

    #[test]
    fn test_v024_decoupled_opus_idle_wait_and_protocol_guards() {
        // 1. Decoupled fast PCM ingestion + drain_speaker_encoder produces both haptics and Opus
        let pipe = BridgeAudioPipeline::new(
            60,
            Some(Box::new(|_pcm| {
                let mut f = [0u8; 200];
                f[0] = 0xF4;
                Some(f)
            })),
        );
        let mut pcm = vec![0u8; 1024 * 8];
        for i in 0..1024 {
            let s16 = ((i as f32 * 0.08).sin() * 14000.0) as i16;
            let o = i * 8;
            pcm[o..o + 2].copy_from_slice(&s16.to_le_bytes());
            pcm[o + 2..o + 4].copy_from_slice(&s16.to_le_bytes());
            pcm[o + 4..o + 6].copy_from_slice(&s16.to_le_bytes());
            pcm[o + 6..o + 8].copy_from_slice(&s16.to_le_bytes());
        }
        pipe.push_usb_4ch_pcm_fast(&pcm, true);
        assert_eq!(pipe.opus_frames_ready(), 0, "urb_loop fast push must defer Opus encode");
        assert!(pipe.drain_speaker_encoder(true));
        assert_eq!(pipe.opus_frames_ready(), 2);
        // Unprimed take_opus_frames(1) succeeds at 2 queued frames (eliminating double_mode 4-frame startup overshoot)
        assert!(pipe.take_opus_frames(1).is_some());
        pipe.push_usb_4ch_pcm_fast(&pcm[..512 * 8], true);
        assert!(pipe.drain_speaker_encoder(true));
        assert_eq!(pipe.opus_frames_ready(), 2);
        assert!(pipe.take_opus_frames(2).is_some());

        // 2. trim_haptics_to(0) clears primed and wait_for_audio_activity respects timeout cleanly
        let (hap_pop, hap_len, _) = pipe
            .pop_haptic_frames_if_ready(1, 32, 1.0, true, false)
            .expect("should prime and pop");
        assert_eq!(hap_len, 64);
        assert_eq!(hap_pop.len(), 128);
        assert!(pipe.is_haptics_primed());
        pipe.trim_haptics_to(0);
        assert!(!pipe.is_haptics_primed());
        assert_eq!(pipe.haptic_samples_3khz_ready(), 0);
        pipe.clear();
        assert!(!pipe.wait_for_audio_activity(true, Duration::from_millis(12)));
        pipe.push_usb_4ch_pcm_fast(&pcm[..512 * 8], true);
        assert!(pipe.wait_for_audio_activity(true, Duration::from_millis(2)));

        // 3. Lightbar override clears ResetLights (0x08) and Setup-LightOn conflict
        let mut reset_pkt = [0u8; 64];
        reset_pkt[0] = 0x02;
        reset_pkt[2] = 0x08; // ResetLights
        reset_pkt[39] = 0x02; // AllowLightbarSetup
        reset_pkt[42] = 0x01; // LightOn
        let mut opts_rgb = BridgeAudioOptions::default();
        opts_rgb.lightbar_mode = LightbarMode::StaticRgb(10, 200, 255);
        let patched_rgb = patch_usb_output_0x02_ext(
            &reset_pkt,
            &opts_rgb,
            80,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(patched_rgb[2] & 0x08, 0, "StaticRgb must clear ResetLights");
        assert_eq!(patched_rgb[2] & 0x04, 0x04);
        assert_eq!(patched_rgb[39] & 0x02, 0);

        opts_rgb.lightbar_mode = LightbarMode::BatteryGradient;
        let patched_bat = patch_usb_output_0x02_ext(
            &reset_pkt,
            &opts_rgb,
            15,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(patched_bat[2] & 0x08, 0, "BatteryGradient must clear ResetLights");
        assert_eq!(patched_bat[45], 255);

        // 4. 0x36 embedded state preserves classic rumble when real_haptics_signal=false and strips when true
        let mut rumble_out = [0u8; 64];
        rumble_out[0] = 0x02;
        rumble_out[1] = 0x03;
        rumble_out[3] = 120;
        rumble_out[4] = 90;
        let mut proto = BtProtocolState::new();
        let pkt_keep = proto.build_bt_0x36_embedded_usb_state_full(
            &rumble_out,
            &BridgeAudioOptions::default(),
            80,
            false,
            false,
            false,
            false,
            48,
            false,
            &[0i8; 64],
            Some(&[0xF4u8; 200]),
        );
        // Embedded 0x02 SetStateData begins at pkt[13] (pkt[11]=0x90 tag, pkt[12]=63 len)
        assert_ne!(pkt_keep[13] & 0x03, 0, "classic rumble must pass during speaker-only audio");
        let pkt_strip = proto.build_bt_0x36_embedded_usb_state_full(
            &rumble_out,
            &BridgeAudioOptions::default(),
            80,
            false,
            false,
            false,
            false,
            48,
            true,
            &[0i8; 64],
            Some(&[0xF4u8; 200]),
        );
        assert_eq!(pkt_strip[13] & 0x03, 0, "classic rumble must strip while VCM haptics are active");

        // 5. Superseded OP_REQ_IMPORT cleanly shuts down old client without stealing new session HID IN reports
        let vds = Arc::new(VirtualDualSense::new(
            "1-1",
            false,
            VirtualDualSenseHooks::default(),
        ));
        let mut srv = UsbIpServer::start(0, Arc::clone(&vds), |_| {}, |_| {}).unwrap();
        let addr = srv.local_addr();

        let connect_import = || {
            let mut s = TcpStream::connect(addr).unwrap();
            let mut imp = [0u8; 40];
            imp[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
            imp[2..4].copy_from_slice(&OP_REQ_IMPORT.to_be_bytes());
            imp[8..11].copy_from_slice(b"1-1");
            s.write_all(&imp).unwrap();
            let mut rep = [0u8; 8 + 312];
            s.read_exact(&mut rep).unwrap();
            assert_eq!(u16::from_be_bytes([rep[2], rep[3]]), OP_REP_IMPORT);
            s
        };

        let mut old_s = connect_import();
        let mut new_s = connect_import();
        old_s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let mut eof_buf = [0u8; 16];
        let old_res = old_s.read(&mut eof_buf);
        assert!(matches!(old_res, Ok(0) | Err(_)), "superseded session must be closed");

        let mut in_pkt = [0u8; 64];
        in_pkt[0] = 0x01;
        in_pkt[1] = 0xAB;
        vds.push_input(in_pkt);
        let (st, got_in) = submit_urb(&mut new_s, 1, true, EP_HID_IN, [0; 8], &[], 64);
        assert_eq!(st, STATUS_OK);
        assert_eq!(got_in[1], 0xAB);

        drop(new_s);
        drop(old_s);
        srv.stop();
    }

    #[test]
    fn test_v025_idle_lightbar_fallback_in_game_native() {
        let mut opts = BridgeAudioOptions::default();
        opts.lightbar_mode = LightbarMode::GameNative;
        opts.idle_lightbar_mode = IdleLightbarMode::StaticRgb(
            PLAYSTATION_BLUE_RGB.0,
            PLAYSTATION_BLUE_RGB.1,
            PLAYSTATION_BLUE_RGB.2,
        );

        // 1. release_leds (0x08) in GameNative substitutes idle color instead of going dark
        let mut release_pkt = [0u8; 64];
        release_pkt[0] = 0x02;
        release_pkt[2] = 0x08;
        let out_rel = patch_usb_output_0x02_ext(
            &release_pkt,
            &opts,
            75,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(out_rel[2] & 0x08, 0);
        assert_eq!(out_rel[2] & 0x04, 0x04);
        assert_eq!((out_rel[45], out_rel[46], out_rel[47]), PLAYSTATION_BLUE_RGB);

        // 2. LightOut (0x02) + Player LED 0 keeps controller visibly lit with BatteryCharge
        opts.idle_lightbar_mode = IdleLightbarMode::BatteryCharge;
        let mut light_out_pkt = [0u8; 64];
        light_out_pkt[0] = 0x02;
        light_out_pkt[2] = 0x10; // Update player LEDs
        light_out_pkt[39] = 0x02; // AllowLightbarSetup
        light_out_pkt[42] = 0x02; // LightOut
        let out_lo = patch_usb_output_0x02_ext(
            &light_out_pkt,
            &opts,
            20,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(out_lo[39] & 0x02, 0);
        assert_eq!(out_lo[42], 0);
        assert_eq!((out_lo[45], out_lo[46], out_lo[47]), (255, 30, 30)); // Red (<25%)
        assert_eq!(out_lo[44], 0x04); // Player 1 center LED

        // 3. Desktop/Steam black RGB while !haptics_active substitutes idle color;
        //    real in-game color & active-haptics black pass through untouched
        let mut black_pkt = [0u8; 64];
        black_pkt[0] = 0x02;
        black_pkt[2] = 0x04;
        let out_blk_idle = patch_usb_output_0x02_ext(
            &black_pkt,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_blk_idle[45], out_blk_idle[46], out_blk_idle[47]), (20, 220, 120)); // Green (>=60%)

        let out_blk_game = patch_usb_output_0x02_ext(
            &black_pkt,
            &opts,
            85,
            true,
            true,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_blk_game[45], out_blk_game[46], out_blk_game[47]), (0, 0, 0));

        let mut game_rgb = [0u8; 64];
        game_rgb[0] = 0x02;
        game_rgb[2] = 0x04;
        game_rgb[45] = 255;
        game_rgb[46] = 120;
        game_rgb[47] = 10;
        let out_rgb = patch_usb_output_0x02_ext(
            &game_rgb,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_rgb[45], out_rgb[46], out_rgb[47]), (255, 120, 10));

        // 4. GameNative with co-set LightOut (0x02) + non-zero RGB keeps game RGB & clears setup flag
        let mut rgb_with_light_out = game_rgb;
        rgb_with_light_out[39] = 0x02;
        rgb_with_light_out[42] = 0x02;
        let out_rgb_lo = patch_usb_output_0x02_ext(
            &rgb_with_light_out,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_rgb_lo[45], out_rgb_lo[46], out_rgb_lo[47]), (255, 120, 10));
        assert_eq!(out_rgb_lo[39] & 0x02, 0);
        assert_eq!(out_rgb_lo[42], 0);

        // 5. GameNative with LightOn (0x01) + non-zero RGB (and alone) clears setup flag & keeps RGB
        let mut rgb_with_light_on = game_rgb;
        rgb_with_light_on[39] = 0x02;
        rgb_with_light_on[42] = 0x01;
        let out_rgb_lon = patch_usb_output_0x02_ext(
            &rgb_with_light_on,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_rgb_lon[45], out_rgb_lon[46], out_rgb_lon[47]), (255, 120, 10));
        assert_eq!(out_rgb_lon[39] & 0x02, 0);
        assert_eq!(out_rgb_lon[42], 0);

        let mut light_on_only = [0u8; 64];
        light_on_only[0] = 0x02;
        light_on_only[39] = 0x02;
        light_on_only[42] = 0x01;
        let out_lon_only = patch_usb_output_0x02_ext(
            &light_on_only,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(out_lon_only[39] & 0x02, 0);
        assert_eq!(out_lon_only[42], 0);

        // 6. GameNative with co-set release_leds (0x08) + non-zero RGB preserves RGB and clears 0x08
        let mut rgb_with_rel = game_rgb;
        rgb_with_rel[2] |= 0x08;
        let out_rgb_rel = patch_usb_output_0x02_ext(
            &rgb_with_rel,
            &opts,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!((out_rgb_rel[45], out_rgb_rel[46], out_rgb_rel[47]), (255, 120, 10));
        assert_eq!(out_rgb_rel[2] & 0x08, 0);

        // 7. StaticRgb and BatteryGradient clear LightOut (0x02) as well as LightOn (0x01)
        let mut opts_static = opts;
        opts_static.lightbar_mode = LightbarMode::StaticRgb(10, 20, 255);
        let out_static_lo = patch_usb_output_0x02_ext(
            &light_out_pkt,
            &opts_static,
            85,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(out_static_lo[39] & 0x02, 0);
        assert_eq!(out_static_lo[42], 0);
        assert_eq!((out_static_lo[45], out_static_lo[46], out_static_lo[47]), (10, 20, 255));

        let mut opts_bat = opts;
        opts_bat.lightbar_mode = LightbarMode::BatteryGradient;
        let out_bat_lo = patch_usb_output_0x02_ext(
            &light_out_pkt,
            &opts_bat,
            15,
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert_eq!(out_bat_lo[39] & 0x02, 0);
        assert_eq!(out_bat_lo[42], 0);
        assert_eq!((out_bat_lo[45], out_bat_lo[46], out_bat_lo[47]), (255, 30, 30));
    }

    #[test]
    fn test_build_bt_volume_regs_0x31_and_audio_control_mute_guard() {
        let mut proto = BtProtocolState::new();

        // Exact registers clamped to hardware ceilings + all mute flags + valid CRC
        let pkt = proto.build_bt_volume_regs_0x31(0x7F, 0x99, true, true, true, true, true);
        assert_eq!(pkt[0], 0x31);
        assert_eq!(pkt[3], 0x30); // AllowHeadphoneVolume | AllowSpeakerVolume
        assert_eq!(pkt[4], 0x02); // AllowAudioMute
        assert_eq!(pkt[7], 0x7F); // c[4] headphone volume clamped to 0x7F
        assert_eq!(pkt[8], 0x64); // c[5] speaker volume clamped to 0x64
        assert_eq!(pkt[12], 0x08 | 0x10 | 0x20 | 0x40); // AudioOff | MicMute | SpeakerMute | HeadphoneMute
        assert!(verify_crc(SEED_BT_OUTPUT, &pkt));

        // include_volume=false leaves volume flags/bytes zero while applying exact mute bits
        let pkt_novol = proto.build_bt_volume_regs_0x31(0x42, 0x55, true, false, false, false, false);
        assert_eq!(pkt_novol[3], 0x00);
        assert_eq!(pkt_novol[4], 0x02);
        assert_eq!(pkt_novol[7], 0x00);
        assert_eq!(pkt_novol[8], 0x00);
        assert_eq!(pkt_novol[12], 0x20); // SpeakerMute only
        assert!(verify_crc(SEED_BT_OUTPUT, &pkt_novol));

        // AllowAudioControl (c[0] & 0x80) with force_mute_speaker must enforce SpeakerMute (c[9] |= 0x20)
        let mut ac_pkt = [0u8; 64];
        ac_pkt[0] = 0x02;
        ac_pkt[1] = 0x80; // AllowAudioControl
        ac_pkt[8] = 0x00; // output_path = HeadphonesStereo (0)
        let patched = patch_usb_output_0x02_ext(
            &ac_pkt,
            &BridgeAudioOptions::default(),
            80,
            true,
            true,
            true,
            false,
            false,
            false,
        );
        assert_eq!(patched[2] & 0x02, 0x02, "AllowAudioMute must be set");
        assert_eq!(patched[10] & 0x20, 0x20, "SpeakerMute must be enforced when AllowAudioControl touches audio");
        assert_eq!(patched[8] & 0x08, 0x08, "NoiseCancelEnable preserved");
    }
}
