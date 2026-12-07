#ifndef DUALSENSE_CORE_H
#define DUALSENSE_CORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Constants
#define DS_SONY_VID            0x054C
#define DS_DUALSENSE_PID       0x0CE6
#define DS_DUALSENSE_EDGE_PID  0x0DF2

#define DS_TRANSPORT_UNKNOWN   0
#define DS_TRANSPORT_USB       1
#define DS_TRANSPORT_BLUETOOTH 2

#define DS_PACKET_UNKNOWN      0
#define DS_PACKET_STATE        1
#define DS_PACKET_BT_MIC_OPUS  2

#define DS_REPORT_USB_OUT_SIZE 63
#define DS_REPORT_BT_OUT_SIZE  78
#define DS_REPORT_BT_0x32_SIZE 142
#define DS_REPORT_BT_0x36_SIZE 398
#define DS_REPORT_BT_0x39_SIZE 547

// Button bit indices in DsInputState.buttons
#define DS_BTN_SQUARE       (1u << 0)
#define DS_BTN_CROSS        (1u << 1)
#define DS_BTN_CIRCLE       (1u << 2)
#define DS_BTN_TRIANGLE     (1u << 3)
#define DS_BTN_L1           (1u << 4)
#define DS_BTN_R1           (1u << 5)
#define DS_BTN_L2_DIGITAL   (1u << 6)
#define DS_BTN_R2_DIGITAL   (1u << 7)
#define DS_BTN_CREATE       (1u << 8)
#define DS_BTN_OPTIONS      (1u << 9)
#define DS_BTN_L3           (1u << 10)
#define DS_BTN_R3           (1u << 11)
#define DS_BTN_PS           (1u << 12)
#define DS_BTN_TOUCHPAD     (1u << 13)
#define DS_BTN_MIC_MUTE     (1u << 14)
#define DS_BTN_EDGE_FN1     (1u << 15)
#define DS_BTN_EDGE_FN2     (1u << 16)
#define DS_BTN_EDGE_LPADDLE (1u << 17)
#define DS_BTN_EDGE_RPADDLE (1u << 18)

// Trigger mode enum for DsTriggerSpec.mode
#define DS_TRIG_OFF              0
#define DS_TRIG_FEEDBACK         1
#define DS_TRIG_WEAPON           2
#define DS_TRIG_VIBRATION        3
#define DS_TRIG_SLOPE_FEEDBACK   4
#define DS_TRIG_MULTI_FEEDBACK   5
#define DS_TRIG_MULTI_VIBRATION  6
#define DS_TRIG_BOW              7
#define DS_TRIG_GALLOPING        8
#define DS_TRIG_MACHINE          9
#define DS_TRIG_SIMPLE_FEEDBACK  10
#define DS_TRIG_SIMPLE_WEAPON    11
#define DS_TRIG_SIMPLE_VIBRATION 12

// Synth continuous modes
#define DS_SYNTH_SILENT          0
#define DS_SYNTH_PURE_TONE       1
#define DS_SYNTH_FREQ_SWEEP      2
#define DS_SYNTH_FOOTSTEPS       3
#define DS_SYNTH_RAIN            4
#define DS_SYNTH_TERRAIN         5
#define DS_SYNTH_ENGINE          6
#define DS_SYNTH_IMPACT_LOOP     7

// Synth one-shot events
#define DS_EVT_PISTOL_SHOT       1
#define DS_EVT_SHOTGUN_BLAST     2
#define DS_EVT_MACHINE_GUN       3
#define DS_EVT_BOW_CREAK         4
#define DS_EVT_BOW_RELEASE       5
#define DS_EVT_SAFE_TUMBLER      6
#define DS_EVT_SAFE_PIN_LOCK     7
#define DS_EVT_SAFE_VAULT_OPEN   8
#define DS_EVT_TOUCHPAD_CLICK    9
#define DS_EVT_IMPACT_BOOM       10
#define DS_EVT_ABS_PULSE         11
#define DS_EVT_GEAR_SHIFT        12

// Marble materials
#define DS_MAT_STEEL             0
#define DS_MAT_GLASS             1
#define DS_MAT_TUNGSTEN          2
#define DS_MAT_WOOD              3

#define DS_MAX_MARBLES           24

typedef struct {
    bool active;
    uint8_t tracking_id;
    uint16_t x;
    uint16_t y;
} DsTouchPoint;

typedef struct {
    bool is_enhanced;
    bool crc_valid;
    uint8_t report_id;
    uint8_t bt_seq;

    uint8_t lx;
    uint8_t ly;
    uint8_t rx;
    uint8_t ry;
    uint8_t l2;
    uint8_t r2;

    uint8_t dpad;
    uint32_t buttons;

    uint8_t seq_number;
    uint32_t packet_counter;

    int16_t gyro_raw[3];
    int16_t accel_raw[3];
    uint32_t sensor_timestamp;
    int8_t sensor_temp;

    DsTouchPoint touch[2];

    uint8_t r2_stop_location;
    uint8_t r2_force_status;
    uint8_t l2_stop_location;
    uint8_t l2_force_status;
    uint8_t r2_active_effect;
    uint8_t l2_active_effect;

    uint32_t host_timestamp_echo;
    uint32_t device_timestamp;

    uint8_t battery_percent;
    uint8_t battery_raw_level;
    uint8_t charging_state;
    bool headphone_plugged;
    bool mic_plugged;
    bool mic_muted_hw;
    bool usb_data_connected;
    bool usb_power_connected;
    uint8_t status0;
    uint8_t status1;
    uint8_t status2;
} DsInputState;

typedef struct {
    uint8_t mode; // DS_TRIG_*
    uint8_t p0;   // position / start_pos
    uint8_t p1;   // strength / end_pos / amplitude
    uint8_t p2;   // strength / frequency / start_strength / first_foot / amp_a
    uint8_t p3;   // end_strength / snap_force / second_foot / amp_b
    uint8_t p4;   // frequency (for galloping/machine)
    uint8_t p5;   // period (for machine)
    uint8_t zones[10]; // for MULTI_FEEDBACK / MULTI_VIBRATION
} DsTriggerSpec;

typedef struct {
    bool update_rumble;
    bool use_rumble_v2;
    bool audio_haptics_mode;
    uint8_t motor_left;
    uint8_t motor_right;

    bool update_r2_trigger;
    DsTriggerSpec r2_trigger;
    bool update_l2_trigger;
    DsTriggerSpec l2_trigger;

    bool update_motor_power;
    uint8_t trigger_power_reduction;
    uint8_t haptic_power_reduction;
    bool haptic_low_pass_filter;

    bool update_lightbar;
    uint8_t lightbar_r;
    uint8_t lightbar_g;
    uint8_t lightbar_b;
    bool update_lightbar_setup;
    uint8_t lightbar_setup;
    bool release_leds;

    bool update_player_leds;
    uint8_t player_leds;
    uint8_t led_brightness;

    bool update_mute_led;
    uint8_t mute_led;

    bool update_headphone_vol;
    uint8_t headphone_volume;
    bool update_speaker_vol;
    uint8_t speaker_volume;
    bool update_mic_vol;
    uint8_t mic_volume;

    bool update_audio_control;
    uint8_t mic_select;
    bool echo_cancellation;
    bool noise_cancellation;
    uint8_t output_path;
    uint8_t input_path;

    bool update_audio_control2;
    uint8_t speaker_preamp_gain;
    bool beamforming;

    bool update_power_save;
    uint8_t power_save_flags;

    uint32_t host_timestamp;
} DsOutputSpec;

typedef struct {
    bool valid;
    bool crc_valid;
    int16_t gyro_bias[3];
    int16_t gyro_plus[3];
    int16_t gyro_minus[3];
    int16_t gyro_speed_plus;
    int16_t gyro_speed_minus;
    int16_t accel_plus[3];
    int16_t accel_minus[3];
    float gyro_scale[3];
    float accel_bias[3];
    float accel_scale[3];
} DsImuCalibration;

typedef struct {
    bool valid;
    bool crc_valid;
    uint8_t controller_mac[6];
    uint8_t device_class[3];
    uint8_t host_mac[6];
} DsPairingInfo;

typedef struct {
    uint8_t slot_index;
    uint8_t flags;
    bool is_paired;
    uint8_t host_mac[6];
} DsPairingSlot;

typedef struct {
    bool valid;
    bool crc_valid;
    uint8_t controller_mac[6];
    uint8_t device_class[3];
    DsPairingSlot slots[4];
} DsMultiPairingInfo;

typedef struct {
    bool valid;
    bool crc_valid;
    uint8_t build_date[12];
    uint8_t build_time[9];
    uint16_t fw_type;
    uint16_t sw_series;
    uint32_t hardware_info;
    uint32_t main_fw_version;
    uint16_t update_version;
    uint32_t sbl_fw_version;
    uint32_t venom_fw_version;
    uint32_t dsp_fw_version;
} DsFirmwareInfo;

typedef struct {
    bool valid;
    bool crc_valid;
    uint16_t fw_type;
    uint32_t hardware_info;
    uint32_t main_fw_version;
    uint8_t controller_mac[6];
    uint8_t board_id[16];
} DsHardwareInfo;

typedef struct {
    float gyro_dps[3];
    float accel_g[3];
    float quat[4];      // w, x, y, z
    float roll_deg;
    float pitch_deg;
    float yaw_deg;
    float dt_sec;
    bool drift_calibrating;
    float drift_progress; // 0.0 .. 1.0
} DsImuOutput;

typedef struct {
    float x;       // -1.0 .. +1.0 (left .. right inside controller)
    float y;       // -1.0 .. +1.0 (bottom .. top)
    float vx;
    float vy;
    float radius;
    float flash;   // 0.0 .. 1.0 collision spark glow
    float spin;    // accumulated roll angle for visual highlight
} DsMarbleBody;

typedef struct {
    uint32_t count;
    uint8_t material;
    float gravity_x;
    float gravity_y;
    float impact_energy_l;
    float impact_energy_r;
    float rolling_energy;
    uint32_t total_collisions;
    DsMarbleBody bodies[DS_MAX_MARBLES];
} DsMarbleSnapshot;

// Opaque handles
typedef struct DsImuFilter DsImuFilter;
typedef struct DsMarbleEngine DsMarbleEngine;
typedef struct DsSynthEngine DsSynthEngine;
typedef struct DsSincResampler DsSincResampler;

// --- Reports & CRC ---
uint8_t ds_classify_input(const uint8_t *raw, size_t len, uint8_t transport);
bool ds_parse_input(const uint8_t *raw, size_t len, uint8_t transport, DsInputState *out);
bool ds_crc32_verify(uint8_t seed, const uint8_t *data, size_t len);

bool ds_parse_calibration(const uint8_t *raw, size_t len, bool is_bt, DsImuCalibration *out);
bool ds_parse_pairing(const uint8_t *raw, size_t len, bool is_bt, DsPairingInfo *out);
bool ds_parse_multi_pairing(const uint8_t *raw, size_t len, bool is_bt, DsMultiPairingInfo *out);
bool ds_parse_firmware_info(const uint8_t *raw, size_t len, bool is_bt, DsFirmwareInfo *out);
bool ds_parse_hardware_info(const uint8_t *raw, size_t len, bool is_bt, DsHardwareInfo *out);

void ds_encode_trigger(const DsTriggerSpec *spec, uint8_t out_11[11]);
void ds_encode_output_usb(const DsOutputSpec *spec, uint8_t out_63[63]);
void ds_encode_output_bt(const DsOutputSpec *spec, uint8_t seq, uint8_t out_78[78]);
void ds_encode_keepalive_bt(uint8_t seq, uint32_t host_timestamp, uint8_t out_78[78]);
void ds_encode_power_off_feature(uint8_t out_48[48]);

// --- Bluetooth Audio & Haptics Packets ---
void ds_bt_build_audio_control(uint8_t seq, bool mic_enabled, uint8_t out_142[142]);
void ds_bt_build_haptics_0x32(
    uint8_t seq, uint8_t pkt_counter, uint8_t buf_len, bool mic_enabled,
    const int8_t *frames, size_t frames_len, uint8_t out_142[142]
);
void ds_bt_build_audio_0x36(
    uint8_t seq, uint8_t pkt_counter, uint8_t buf_len, bool headphones, bool mic_enabled,
    const int8_t hap_64[64], const uint8_t opus_200[200], uint8_t out_398[398]
);
void ds_bt_build_audio_0x36_with_state(
    uint8_t seq, uint8_t pkt_counter, uint8_t buf_len, bool headphones, bool mic_enabled,
    const DsOutputSpec *state_spec, const int8_t hap_64[64], const uint8_t *opus_200_or_null,
    uint8_t out_398[398]
);
void ds_bt_build_audio_0x39(
    uint8_t seq, uint8_t pkt_counter, uint8_t buf_len, bool headphones, bool mic_enabled,
    const int8_t hap_128[128], const uint8_t opus_400[400], uint8_t out_547[547]
);
void ds_resample_512_to_480_stereo(const float in_512[1024], float out_480[960]);
DsSincResampler *ds_resampler_new(void);
void ds_resampler_free(DsSincResampler *r);
void ds_resampler_reset(DsSincResampler *r);
void ds_resampler_process_512_to_480(DsSincResampler *r, const float in_512[1024], float out_480[960]);

// --- IMU Filter ---
DsImuFilter *ds_imu_new(void);
void ds_imu_free(DsImuFilter *f);
void ds_imu_set_calibration(DsImuFilter *f, const DsImuCalibration *cal);
void ds_imu_reset_orientation(DsImuFilter *f);
void ds_imu_start_drift_calibration(DsImuFilter *f);
void ds_imu_update(DsImuFilter *f, const DsInputState *input, DsImuOutput *out);

// --- Marbles Physics + Modal Speaker + Stereo HD Haptics ---
DsMarbleEngine *ds_marbles_new(uint32_t count);
void ds_marbles_free(DsMarbleEngine *e);
void ds_marbles_configure(
    DsMarbleEngine *e, uint32_t count, uint8_t material,
    float bounciness, float friction, float haptic_gain, float speaker_gain
);
void ds_marbles_shake_impulse(DsMarbleEngine *e, float ix, float iy);
void ds_marbles_step(
    DsMarbleEngine *e,
    float accel_x, float accel_y, float accel_z,
    float gyro_x, float gyro_y, float gyro_z,
    float dt
);
void ds_marbles_render_block(
    DsMarbleEngine *e,
    float speaker_stereo_512[1024],
    float haptic_stereo_512[1024],
    int8_t bt_haptic_64[64]
);
void ds_marbles_get_snapshot(const DsMarbleEngine *e, DsMarbleSnapshot *out);

// --- Procedural Haptics + Showcase SFX Synthesizer ---
DsSynthEngine *ds_synth_new(void);
void ds_synth_free(DsSynthEngine *s);
void ds_synth_set_mode(
    DsSynthEngine *s, uint8_t mode,
    float param1, float param2, float param3,
    float gain_l, float gain_r
);
void ds_synth_trigger_event(DsSynthEngine *s, uint8_t event_id, float intensity, float pan);
void ds_synth_set_engine(DsSynthEngine *s, bool active, float rpm_norm, float throttle, float brake_abs);
void ds_synth_render_block(
    DsSynthEngine *s,
    float speaker_stereo_512[1024],
    float haptic_stereo_512[1024],
    int8_t bt_haptic_64[64]
);
void ds_synth_audio_to_haptics(
    DsSynthEngine *s,
    const float in_stereo_512[1024],
    float cutoff_hz, float gain, uint8_t amp_cap,
    float out_haptic_512[1024], int8_t out_bt_64[64]
);

#ifdef __cplusplus
}
#endif

#endif // DUALSENSE_CORE_H
