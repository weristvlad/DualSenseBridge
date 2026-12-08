//! C ABI Foreign Function Interface matching `crates/dualsense-core/include/dualsense_core.h`.

use core::slice;

use crate::crc::verify_crc;
use crate::haptics::{
    bt_build_audio_0x36, bt_build_audio_0x36_with_state, bt_build_audio_0x39,
    bt_build_audio_control, bt_build_haptics_0x32, resample_512_to_480_stereo,
    SincResampler512To480, SynthEngine, REPORT_BT_0X32_SIZE, REPORT_BT_0X36_SIZE,
    REPORT_BT_0X39_SIZE,
};
use crate::imu::{ImuFilter, ImuOutput};
use crate::marbles::{MarbleEngine, MarbleSnapshot};
use crate::reports::{
    classify_input_packet, parse_input_report, AudioOutputPath, DualSenseInput, FirmwareInfo,
    HardwareInfo, ImuCalibration, IncomingPacketKind, LedBrightness, MultiPairingInfo, MuteLedMode,
    OutputReportCommand, PairingInfo, Transport, REPORT_OUTPUT_BT_SIZE, REPORT_OUTPUT_USB_SIZE,
};
use crate::triggers::TriggerEffect;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DsTriggerSpec {
    pub mode: u8,
    pub p0: u8,
    pub p1: u8,
    pub p2: u8,
    pub p3: u8,
    pub p4: u8,
    pub p5: u8,
    pub zones: [u8; 10],
}

impl From<&DsTriggerSpec> for TriggerEffect {
    fn from(s: &DsTriggerSpec) -> Self {
        match s.mode {
            1 => TriggerEffect::Feedback { position: s.p0, strength: s.p1 },
            2 => TriggerEffect::Weapon { start: s.p0, end: s.p1, strength: s.p2 },
            3 => TriggerEffect::Vibration { position: s.p0, amplitude: s.p1, frequency: s.p2 },
            4 => TriggerEffect::SlopeFeedback {
                start_pos: s.p0,
                end_pos: s.p1,
                start_strength: s.p2,
                end_strength: s.p3,
            },
            5 => TriggerEffect::MultiPositionFeedback { zones: s.zones },
            6 => TriggerEffect::MultiPositionVibration { frequency: s.p2, zones: s.zones },
            7 => TriggerEffect::Bow {
                start: s.p0,
                end: s.p1,
                strength: s.p2,
                snap_force: s.p3,
            },
            8 => TriggerEffect::Galloping {
                start: s.p0,
                end: s.p1,
                first_foot: s.p2,
                second_foot: s.p3,
                frequency: s.p4,
            },
            9 => TriggerEffect::Machine {
                start: s.p0,
                end: s.p1,
                amp_a: s.p2,
                amp_b: s.p3,
                frequency: s.p4,
                period: s.p5,
            },
            10 => TriggerEffect::SimpleFeedback { position: s.p0, strength: s.p1 },
            11 => TriggerEffect::SimpleWeapon { start: s.p0, end: s.p1, strength: s.p2 },
            12 => TriggerEffect::SimpleVibration {
                position: s.p0,
                amplitude: s.p1,
                frequency: s.p2,
            },
            _ => TriggerEffect::Off,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DsOutputSpec {
    pub update_rumble: bool,
    pub use_rumble_v2: bool,
    pub audio_haptics_mode: bool,
    pub motor_left: u8,
    pub motor_right: u8,

    pub update_r2_trigger: bool,
    pub r2_trigger: DsTriggerSpec,
    pub update_l2_trigger: bool,
    pub l2_trigger: DsTriggerSpec,

    pub update_motor_power: bool,
    pub trigger_power_reduction: u8,
    pub haptic_power_reduction: u8,
    pub haptic_low_pass_filter: bool,

    pub update_lightbar: bool,
    pub lightbar_r: u8,
    pub lightbar_g: u8,
    pub lightbar_b: u8,
    pub update_lightbar_setup: bool,
    pub lightbar_setup: u8,
    pub release_leds: bool,

    pub update_player_leds: bool,
    pub player_leds: u8,
    pub led_brightness: u8,

    pub update_mute_led: bool,
    pub mute_led: u8,

    pub update_headphone_vol: bool,
    pub headphone_volume: u8,
    pub update_speaker_vol: bool,
    pub speaker_volume: u8,
    pub update_mic_vol: bool,
    pub mic_volume: u8,

    pub update_audio_control: bool,
    pub mic_select: u8,
    pub echo_cancellation: bool,
    pub noise_cancellation: bool,
    pub output_path: u8,
    pub input_path: u8,

    pub update_audio_control2: bool,
    pub speaker_preamp_gain: u8,
    pub beamforming: bool,

    pub update_power_save: bool,
    pub power_save_flags: u8,

    pub host_timestamp: u32,
}

impl From<&DsOutputSpec> for OutputReportCommand {
    fn from(s: &DsOutputSpec) -> Self {
        let led_brightness = match s.led_brightness {
            1 => LedBrightness::Medium,
            2 => LedBrightness::Low,
            _ => LedBrightness::High,
        };
        let mute_led = match s.mute_led {
            1 => MuteLedMode::Solid,
            2 => MuteLedMode::Pulse,
            _ => MuteLedMode::Off,
        };
        let output_path = match s.output_path {
            0 => AudioOutputPath::HeadphonesStereo,
            1 => AudioOutputPath::HeadphonesMono,
            2 => AudioOutputPath::HeadphonesAndSpeaker,
            _ => AudioOutputPath::SpeakerOnly,
        };

        Self {
            update_rumble: s.update_rumble,
            use_rumble_v2: s.use_rumble_v2,
            audio_haptics_mode: s.audio_haptics_mode,
            motor_left: s.motor_left,
            motor_right: s.motor_right,

            update_r2_trigger: s.update_r2_trigger,
            r2_trigger: TriggerEffect::from(&s.r2_trigger),
            update_l2_trigger: s.update_l2_trigger,
            l2_trigger: TriggerEffect::from(&s.l2_trigger),

            update_motor_power: s.update_motor_power,
            trigger_power_reduction: s.trigger_power_reduction,
            haptic_power_reduction: s.haptic_power_reduction,
            haptic_low_pass_filter: s.haptic_low_pass_filter,

            update_lightbar: s.update_lightbar,
            lightbar_r: s.lightbar_r,
            lightbar_g: s.lightbar_g,
            lightbar_b: s.lightbar_b,
            update_lightbar_setup: s.update_lightbar_setup,
            lightbar_setup: s.lightbar_setup,
            release_leds: s.release_leds,

            update_player_leds: s.update_player_leds,
            player_leds: s.player_leds,
            led_brightness,

            update_mute_led: s.update_mute_led,
            mute_led,

            update_headphone_vol: s.update_headphone_vol,
            headphone_volume: s.headphone_volume,
            update_speaker_vol: s.update_speaker_vol,
            speaker_volume: s.speaker_volume,
            update_mic_vol: s.update_mic_vol,
            mic_volume: s.mic_volume,

            update_audio_control: s.update_audio_control,
            mic_select: s.mic_select,
            echo_cancellation: s.echo_cancellation,
            noise_cancellation: s.noise_cancellation,
            output_path,
            input_path: s.input_path,

            update_audio_control2: s.update_audio_control2,
            speaker_preamp_gain: s.speaker_preamp_gain,
            beamforming: s.beamforming,

            update_power_save: s.update_power_save,
            power_save_flags: s.power_save_flags,

            host_timestamp: s.host_timestamp,
        }
    }
}

#[inline]
fn transport_from_u8(t: u8) -> Transport {
    match t {
        1 => Transport::Usb,
        2 => Transport::Bluetooth,
        _ => Transport::Unknown,
    }
}

// --- Reports & CRC ---

#[no_mangle]
pub unsafe extern "C" fn ds_classify_input(raw: *const u8, len: usize, transport: u8) -> u8 {
    if raw.is_null() || len == 0 {
        return 0;
    }
    let bytes = slice::from_raw_parts(raw, len);
    match classify_input_packet(bytes, transport_from_u8(transport)) {
        IncomingPacketKind::State => 1,
        IncomingPacketKind::BtMicOpus => 2,
        IncomingPacketKind::Unknown => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_input(
    raw: *const u8,
    len: usize,
    transport: u8,
    out: *mut DualSenseInput,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(parsed) = parse_input_report(bytes, transport_from_u8(transport)) {
        *out = parsed;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_crc32_verify(seed: u8, data: *const u8, len: usize) -> bool {
    if data.is_null() || len < 5 {
        return false;
    }
    let bytes = slice::from_raw_parts(data, len);
    verify_crc(seed, bytes)
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_calibration(
    raw: *const u8,
    len: usize,
    is_bt: bool,
    out: *mut ImuCalibration,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(cal) = ImuCalibration::parse(bytes, is_bt) {
        *out = cal;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_pairing(
    raw: *const u8,
    len: usize,
    is_bt: bool,
    out: *mut PairingInfo,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(info) = PairingInfo::parse(bytes, is_bt) {
        *out = info;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_multi_pairing(
    raw: *const u8,
    len: usize,
    is_bt: bool,
    out: *mut MultiPairingInfo,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(info) = MultiPairingInfo::parse(bytes, is_bt) {
        *out = info;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_firmware_info(
    raw: *const u8,
    len: usize,
    is_bt: bool,
    out: *mut FirmwareInfo,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(info) = FirmwareInfo::parse(bytes, is_bt) {
        *out = info;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_parse_hardware_info(
    raw: *const u8,
    len: usize,
    is_bt: bool,
    out: *mut HardwareInfo,
) -> bool {
    if raw.is_null() || out.is_null() || len == 0 {
        return false;
    }
    let bytes = slice::from_raw_parts(raw, len);
    if let Some(info) = HardwareInfo::parse(bytes, is_bt) {
        *out = info;
        true
    } else {
        false
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_encode_trigger(spec: *const DsTriggerSpec, out_11: *mut u8) {
    if spec.is_null() || out_11.is_null() {
        return;
    }
    let encoded = TriggerEffect::from(&*spec).encode();
    slice::from_raw_parts_mut(out_11, 11).copy_from_slice(&encoded);
}

#[no_mangle]
pub unsafe extern "C" fn ds_encode_output_usb(spec: *const DsOutputSpec, out_63: *mut u8) {
    if spec.is_null() || out_63.is_null() {
        return;
    }
    let cmd = OutputReportCommand::from(&*spec);
    let encoded = cmd.encode_usb();
    slice::from_raw_parts_mut(out_63, REPORT_OUTPUT_USB_SIZE).copy_from_slice(&encoded);
}

#[no_mangle]
pub unsafe extern "C" fn ds_encode_output_bt(spec: *const DsOutputSpec, seq: u8, out_78: *mut u8) {
    if spec.is_null() || out_78.is_null() {
        return;
    }
    let cmd = OutputReportCommand::from(&*spec);
    let encoded = cmd.encode_bt(seq);
    slice::from_raw_parts_mut(out_78, REPORT_OUTPUT_BT_SIZE).copy_from_slice(&encoded);
}

#[no_mangle]
pub unsafe extern "C" fn ds_encode_keepalive_bt(
    seq: u8,
    host_timestamp: u32,
    out_78: *mut u8,
) {
    if out_78.is_null() {
        return;
    }
    let cmd = OutputReportCommand {
        host_timestamp,
        ..Default::default()
    };
    let encoded = cmd.encode_bt(seq);
    slice::from_raw_parts_mut(out_78, REPORT_OUTPUT_BT_SIZE).copy_from_slice(&encoded);
}

#[no_mangle]
pub unsafe extern "C" fn ds_encode_power_off_feature(out_48: *mut u8) {
    if out_48.is_null() {
        return;
    }
    let encoded = crate::reports::encode_power_off_feature_0x08();
    slice::from_raw_parts_mut(out_48, crate::reports::FEATURE_BT_CONTROL_SIZE)
        .copy_from_slice(&encoded);
}

// --- Bluetooth Audio & Haptics Packets ---

#[no_mangle]
pub unsafe extern "C" fn ds_bt_build_audio_control(
    seq: u8,
    mic_enabled: bool,
    out_142: *mut u8,
) {
    if out_142.is_null() {
        return;
    }
    let pkt = bt_build_audio_control(seq, mic_enabled);
    slice::from_raw_parts_mut(out_142, REPORT_BT_0X32_SIZE).copy_from_slice(&pkt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_bt_build_haptics_0x32(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    mic_enabled: bool,
    frames: *const i8,
    frames_len: usize,
    out_142: *mut u8,
) {
    if out_142.is_null() {
        return;
    }
    let frame_slice = if frames.is_null() || frames_len == 0 {
        &[][..]
    } else {
        slice::from_raw_parts(frames, frames_len)
    };
    let pkt = bt_build_haptics_0x32(seq, pkt_counter, buf_len, mic_enabled, frame_slice);
    slice::from_raw_parts_mut(out_142, REPORT_BT_0X32_SIZE).copy_from_slice(&pkt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_bt_build_audio_0x36(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    hap_64: *const i8,
    opus_200: *const u8,
    out_398: *mut u8,
) {
    if out_398.is_null() || hap_64.is_null() || opus_200.is_null() {
        return;
    }
    let hap_arr: &[i8; 64] = &*(hap_64 as *const [i8; 64]);
    let opus_arr: &[u8; 200] = &*(opus_200 as *const [u8; 200]);
    let pkt = bt_build_audio_0x36(
        seq,
        pkt_counter,
        buf_len,
        headphones,
        mic_enabled,
        hap_arr,
        opus_arr,
    );
    slice::from_raw_parts_mut(out_398, REPORT_BT_0X36_SIZE).copy_from_slice(&pkt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_bt_build_audio_0x36_with_state(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    state_spec: *const DsOutputSpec,
    hap_64: *const i8,
    opus_200_or_null: *const u8,
    out_398: *mut u8,
) {
    if out_398.is_null() || state_spec.is_null() || hap_64.is_null() {
        return;
    }
    let state_usb_63 = OutputReportCommand::from(&*state_spec).encode_usb();
    let mut state_usb_64 = [0u8; 64];
    state_usb_64[..63].copy_from_slice(&state_usb_63);
    let hap_arr: &[i8; 64] = &*(hap_64 as *const [i8; 64]);
    let opus_opt: Option<&[u8; 200]> = if opus_200_or_null.is_null() {
        None
    } else {
        Some(&*(opus_200_or_null as *const [u8; 200]))
    };
    let pkt = bt_build_audio_0x36_with_state(
        seq,
        pkt_counter,
        buf_len,
        headphones,
        mic_enabled,
        &state_usb_64,
        hap_arr,
        opus_opt,
    );
    slice::from_raw_parts_mut(out_398, REPORT_BT_0X36_SIZE).copy_from_slice(&pkt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_bt_build_audio_0x39(
    seq: u8,
    pkt_counter: u8,
    buf_len: u8,
    headphones: bool,
    mic_enabled: bool,
    hap_128: *const i8,
    opus_400: *const u8,
    out_547: *mut u8,
) {
    if out_547.is_null() || hap_128.is_null() || opus_400.is_null() {
        return;
    }
    let hap_arr: &[i8; 128] = &*(hap_128 as *const [i8; 128]);
    let opus_arr: &[u8; 400] = &*(opus_400 as *const [u8; 400]);
    let pkt = bt_build_audio_0x39(
        seq,
        pkt_counter,
        buf_len,
        headphones,
        mic_enabled,
        hap_arr,
        opus_arr,
    );
    slice::from_raw_parts_mut(out_547, REPORT_BT_0X39_SIZE).copy_from_slice(&pkt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_resample_512_to_480_stereo(in_512: *const f32, out_480: *mut f32) {
    if in_512.is_null() || out_480.is_null() {
        return;
    }
    let src: &[f32; 1024] = &*(in_512 as *const [f32; 1024]);
    let dst: &mut [f32; 960] = &mut *(out_480 as *mut [f32; 960]);
    resample_512_to_480_stereo(src, dst);
}

#[no_mangle]
pub extern "C" fn ds_resampler_new() -> *mut SincResampler512To480 {
    Box::into_raw(Box::new(SincResampler512To480::new()))
}

#[no_mangle]
pub unsafe extern "C" fn ds_resampler_free(r: *mut SincResampler512To480) {
    if !r.is_null() {
        drop(Box::from_raw(r));
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_resampler_reset(r: *mut SincResampler512To480) {
    if !r.is_null() {
        (*r).reset();
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_resampler_process_512_to_480(
    r: *mut SincResampler512To480,
    in_512: *const f32,
    out_480: *mut f32,
) {
    if r.is_null() || in_512.is_null() || out_480.is_null() {
        return;
    }
    let src: &[f32; 1024] = &*(in_512 as *const [f32; 1024]);
    let dst: &mut [f32; 960] = &mut *(out_480 as *mut [f32; 960]);
    (*r).process(src, dst);
}

// --- IMU Filter ---

#[no_mangle]
pub extern "C" fn ds_imu_new() -> *mut ImuFilter {
    Box::into_raw(Box::new(ImuFilter::new()))
}

#[no_mangle]
pub unsafe extern "C" fn ds_imu_free(f: *mut ImuFilter) {
    if !f.is_null() {
        drop(Box::from_raw(f));
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_imu_set_calibration(f: *mut ImuFilter, cal: *const ImuCalibration) {
    if f.is_null() {
        return;
    }
    let cal_opt = if cal.is_null() { None } else { Some(*cal) };
    (*f).set_calibration(cal_opt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_imu_reset_orientation(f: *mut ImuFilter) {
    if !f.is_null() {
        (*f).reset_orientation();
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_imu_start_drift_calibration(f: *mut ImuFilter) {
    if !f.is_null() {
        (*f).start_drift_calibration();
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_imu_update(
    f: *mut ImuFilter,
    input: *const DualSenseInput,
    out: *mut ImuOutput,
) {
    if f.is_null() || input.is_null() || out.is_null() {
        return;
    }
    *out = (*f).update(&*input);
}

// --- Marbles Physics + Modal Speaker + Stereo HD Haptics ---

#[no_mangle]
pub extern "C" fn ds_marbles_new(count: u32) -> *mut MarbleEngine {
    Box::into_raw(Box::new(MarbleEngine::new(count)))
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_free(e: *mut MarbleEngine) {
    if !e.is_null() {
        drop(Box::from_raw(e));
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_configure(
    e: *mut MarbleEngine,
    count: u32,
    material: u8,
    bounciness: f32,
    friction: f32,
    haptic_gain: f32,
    speaker_gain: f32,
) {
    if e.is_null() {
        return;
    }
    (*e).configure(count, material, bounciness, friction, haptic_gain, speaker_gain);
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_shake_impulse(e: *mut MarbleEngine, ix: f32, iy: f32) {
    if !e.is_null() {
        (*e).shake_impulse(ix, iy);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_step(
    e: *mut MarbleEngine,
    accel_x: f32,
    accel_y: f32,
    accel_z: f32,
    gyro_x: f32,
    gyro_y: f32,
    gyro_z: f32,
    dt: f32,
) {
    if !e.is_null() {
        (*e).step(accel_x, accel_y, accel_z, gyro_x, gyro_y, gyro_z, dt);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_render_block(
    e: *mut MarbleEngine,
    speaker_stereo_512: *mut f32,
    haptic_stereo_512: *mut f32,
    bt_haptic_64: *mut i8,
) {
    if e.is_null() {
        return;
    }
    let mut spk_scratch = [0.0f32; 1024];
    let mut hap_scratch = [0.0f32; 1024];
    let mut bt_scratch = [0i8; 64];

    let spk = if speaker_stereo_512.is_null() {
        &mut spk_scratch
    } else {
        &mut *(speaker_stereo_512 as *mut [f32; 1024])
    };
    let hap = if haptic_stereo_512.is_null() {
        &mut hap_scratch
    } else {
        &mut *(haptic_stereo_512 as *mut [f32; 1024])
    };
    let bt = if bt_haptic_64.is_null() {
        &mut bt_scratch
    } else {
        &mut *(bt_haptic_64 as *mut [i8; 64])
    };

    (*e).render_block(spk, hap, bt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_marbles_get_snapshot(
    e: *const MarbleEngine,
    out: *mut MarbleSnapshot,
) {
    if e.is_null() || out.is_null() {
        return;
    }
    *out = (*e).snapshot();
}

// --- Procedural Haptics + Showcase SFX Synthesizer ---

#[no_mangle]
pub extern "C" fn ds_synth_new() -> *mut SynthEngine {
    Box::into_raw(Box::new(SynthEngine::new()))
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_free(s: *mut SynthEngine) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_set_mode(
    s: *mut SynthEngine,
    mode: u8,
    param1: f32,
    param2: f32,
    param3: f32,
    gain_l: f32,
    gain_r: f32,
) {
    if !s.is_null() {
        (*s).set_mode(mode, param1, param2, param3, gain_l, gain_r);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_trigger_event(
    s: *mut SynthEngine,
    event_id: u8,
    intensity: f32,
    pan: f32,
) {
    if !s.is_null() {
        (*s).trigger_event(event_id, intensity, pan);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_set_engine(
    s: *mut SynthEngine,
    active: bool,
    rpm_norm: f32,
    throttle: f32,
    brake_abs: f32,
) {
    if !s.is_null() {
        (*s).set_engine(active, rpm_norm, throttle, brake_abs);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_render_block(
    s: *mut SynthEngine,
    speaker_stereo_512: *mut f32,
    haptic_stereo_512: *mut f32,
    bt_haptic_64: *mut i8,
) {
    if s.is_null() {
        return;
    }
    let mut spk_scratch = [0.0f32; 1024];
    let mut hap_scratch = [0.0f32; 1024];
    let mut bt_scratch = [0i8; 64];

    let spk = if speaker_stereo_512.is_null() {
        &mut spk_scratch
    } else {
        &mut *(speaker_stereo_512 as *mut [f32; 1024])
    };
    let hap = if haptic_stereo_512.is_null() {
        &mut hap_scratch
    } else {
        &mut *(haptic_stereo_512 as *mut [f32; 1024])
    };
    let bt = if bt_haptic_64.is_null() {
        &mut bt_scratch
    } else {
        &mut *(bt_haptic_64 as *mut [i8; 64])
    };

    (*s).render_block(spk, hap, bt);
}

#[no_mangle]
pub unsafe extern "C" fn ds_synth_audio_to_haptics(
    s: *mut SynthEngine,
    in_stereo_512: *const f32,
    cutoff_hz: f32,
    gain: f32,
    amp_cap: u8,
    out_haptic_512: *mut f32,
    out_bt_64: *mut i8,
) {
    if s.is_null() || in_stereo_512.is_null() {
        return;
    }
    let src: &[f32; 1024] = &*(in_stereo_512 as *const [f32; 1024]);
    let mut hap_scratch = [0.0f32; 1024];
    let mut bt_scratch = [0i8; 64];

    let dst_hap = if out_haptic_512.is_null() {
        &mut hap_scratch
    } else {
        &mut *(out_haptic_512 as *mut [f32; 1024])
    };
    let dst_bt = if out_bt_64.is_null() {
        &mut bt_scratch
    } else {
        &mut *(out_bt_64 as *mut [i8; 64])
    };

    (*s).audio_to_haptics(src, cutoff_hz, gain, amp_cap, dst_hap, dst_bt);
}
