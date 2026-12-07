//! DualSense 6-DOF IMU Fusion (Madgwick AHRS), Factory Calibration, and Runtime Drift Cancellation.

use crate::reports::{DualSenseInput, ImuCalibration};

/// 3 MHz hardware sensor timestamp clock frequency (0.3333 us/tick).
const SENSOR_CLOCK_HZ: f32 = 3_000_000.0;
const DEFAULT_DT_SEC: f32 = 0.004;
const MIN_DT_SEC: f32 = 0.0005;
const MAX_DT_SEC: f32 = 0.05;

/// Fallback uncalibrated DualSense scaling (~+/-2000 dps, +/-4g).
const DEFAULT_GYRO_SCALE: f32 = 2048.0 / 32767.0;
const DEFAULT_ACCEL_SCALE: f32 = 1.0 / 8192.0;

/// Madgwick steady-state gain (rad/s).
const MADGWICK_BETA: f32 = 0.08;

/// Number of stationary packets averaged during runtime drift calibration.
const DRIFT_CALIBRATION_SAMPLES: u32 = 120;
/// Maximum angular speed (deg/s) considered "still" during runtime drift calibration.
const DRIFT_STILL_THRESHOLD_DPS: f32 = 25.0;

/// FFI-compatible IMU filter output matching `DsImuOutput` in `dualsense_core.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImuOutput {
    pub gyro_dps: [f32; 3],
    pub accel_g: [f32; 3],
    pub quat: [f32; 4], // [w, x, y, z]
    pub roll_deg: f32,
    pub pitch_deg: f32,
    pub yaw_deg: f32,
    pub dt_sec: f32,
    pub drift_calibrating: bool,
    pub drift_progress: f32,
}

impl Default for ImuOutput {
    fn default() -> Self {
        Self {
            gyro_dps: [0.0; 3],
            accel_g: [0.0, 1.0, 0.0],
            quat: [1.0, 0.0, 0.0, 0.0],
            roll_deg: 0.0,
            pitch_deg: 0.0,
            yaw_deg: 0.0,
            dt_sec: DEFAULT_DT_SEC,
            drift_calibrating: false,
            drift_progress: 0.0,
        }
    }
}

/// Smooth, gimbal-lock-free 6-DOF Madgwick AHRS quaternion filter for DualSense IMU.
///
/// Coordinate frame (right-handed, flat on desk = identity `[1, 0, 0, 0]`):
/// - `+X`: Right (left grip -> right grip)
/// - `+Y`: Up (perpendicular out of top face / buttons)
/// - `+Z`: Toward user (front triggers -> grips)
#[derive(Debug, Clone)]
pub struct ImuFilter {
    calibration: Option<ImuCalibration>,
    drift_offset_dps: [f32; 3],
    drift_calibrating: bool,
    drift_accum: [f32; 3],
    drift_count: u32,
    prev_timestamp: u32,
    has_prev_timestamp: bool,
    initialized_from_accel: bool,
    last_accel_g: [f32; 3],
    has_accel: bool,
    quat: [f32; 4], // [w, x, y, z]
}

impl Default for ImuFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl ImuFilter {
    pub fn new() -> Self {
        Self {
            calibration: None,
            drift_offset_dps: [0.0; 3],
            drift_calibrating: false,
            drift_accum: [0.0; 3],
            drift_count: 0,
            prev_timestamp: 0,
            has_prev_timestamp: false,
            initialized_from_accel: false,
            last_accel_g: [0.0, 1.0, 0.0],
            has_accel: false,
            quat: [1.0, 0.0, 0.0, 0.0],
        }
    }

    pub fn set_calibration(&mut self, cal: Option<ImuCalibration>) {
        self.calibration = cal.filter(|c| c.valid);
    }

    /// Snap pitch & roll cleanly to gravity and zero yaw.
    pub fn reset_orientation(&mut self) {
        if self.has_accel {
            if let Some(q) = gravity_aligned_quat(self.last_accel_g) {
                self.quat = q;
                self.initialized_from_accel = true;
                return;
            }
        }
        self.quat = [1.0, 0.0, 0.0, 0.0];
        self.initialized_from_accel = false;
    }

    /// Begin collecting 120 stationary gyro samples to remove residual zero-rate bias.
    pub fn start_drift_calibration(&mut self) {
        self.drift_calibrating = true;
        self.drift_accum = [0.0; 3];
        self.drift_count = 0;
    }

    pub fn quaternion(&self) -> [f32; 4] {
        self.quat
    }

    /// Process one DualSense input packet and emit fused orientation & calibrated sensor vectors.
    pub fn update(&mut self, input: &DualSenseInput) -> ImuOutput {
        let dt = self.compute_dt(input);

        let (raw_dps, accel_g) = self.apply_factory_calibration(input);

        if self.drift_calibrating {
            let speed_sq = raw_dps[0] * raw_dps[0] + raw_dps[1] * raw_dps[1] + raw_dps[2] * raw_dps[2];
            if speed_sq < DRIFT_STILL_THRESHOLD_DPS * DRIFT_STILL_THRESHOLD_DPS {
                self.drift_accum[0] += raw_dps[0];
                self.drift_accum[1] += raw_dps[1];
                self.drift_accum[2] += raw_dps[2];
                self.drift_count += 1;
                if self.drift_count >= DRIFT_CALIBRATION_SAMPLES {
                    let inv = 1.0 / DRIFT_CALIBRATION_SAMPLES as f32;
                    self.drift_offset_dps = [
                        self.drift_accum[0] * inv,
                        self.drift_accum[1] * inv,
                        self.drift_accum[2] * inv,
                    ];
                    self.drift_calibrating = false;
                }
            }
        }

        let gyro_dps = [
            raw_dps[0] - self.drift_offset_dps[0],
            raw_dps[1] - self.drift_offset_dps[1],
            raw_dps[2] - self.drift_offset_dps[2],
        ];

        let accel_mag_sq =
            accel_g[0] * accel_g[0] + accel_g[1] * accel_g[1] + accel_g[2] * accel_g[2];
        if input.is_enhanced && accel_mag_sq > 1e-4 {
            self.last_accel_g = accel_g;
            self.has_accel = true;
            if !self.initialized_from_accel {
                if let Some(q) = gravity_aligned_quat(accel_g) {
                    self.quat = q;
                    self.initialized_from_accel = true;
                }
            }
        }

        if input.is_enhanced {
            self.step_madgwick(gyro_dps, accel_g, dt);
        }

        let (roll_deg, pitch_deg, yaw_deg) = quat_to_euler_deg(self.quat);
        let drift_progress = if self.drift_calibrating {
            (self.drift_count as f32 / DRIFT_CALIBRATION_SAMPLES as f32).clamp(0.0, 1.0)
        } else if self.drift_count >= DRIFT_CALIBRATION_SAMPLES {
            1.0
        } else {
            0.0
        };

        ImuOutput {
            gyro_dps,
            accel_g,
            quat: self.quat,
            roll_deg,
            pitch_deg,
            yaw_deg,
            dt_sec: dt,
            drift_calibrating: self.drift_calibrating,
            drift_progress,
        }
    }

    fn compute_dt(&mut self, input: &DualSenseInput) -> f32 {
        if !self.has_prev_timestamp {
            self.has_prev_timestamp = true;
            self.prev_timestamp = input.sensor_timestamp;
            return DEFAULT_DT_SEC;
        }
        let ticks = input.sensor_timestamp.wrapping_sub(self.prev_timestamp);
        self.prev_timestamp = input.sensor_timestamp;
        (ticks as f32 / SENSOR_CLOCK_HZ).clamp(MIN_DT_SEC, MAX_DT_SEC)
    }

    fn apply_factory_calibration(&self, input: &DualSenseInput) -> ([f32; 3], [f32; 3]) {
        if let Some(cal) = &self.calibration {
            let mut gyro = [0.0f32; 3];
            let mut accel = [0.0f32; 3];
            for i in 0..3 {
                gyro[i] = (input.gyro_raw[i] as f32 - cal.gyro_bias[i] as f32) * cal.gyro_scale[i];
                accel[i] = (input.accel_raw[i] as f32 - cal.accel_bias[i]) * cal.accel_scale[i];
            }
            (gyro, accel)
        } else {
            let gyro = [
                input.gyro_raw[0] as f32 * DEFAULT_GYRO_SCALE,
                input.gyro_raw[1] as f32 * DEFAULT_GYRO_SCALE,
                input.gyro_raw[2] as f32 * DEFAULT_GYRO_SCALE,
            ];
            let accel = [
                input.accel_raw[0] as f32 * DEFAULT_ACCEL_SCALE,
                input.accel_raw[1] as f32 * DEFAULT_ACCEL_SCALE,
                input.accel_raw[2] as f32 * DEFAULT_ACCEL_SCALE,
            ];
            (gyro, accel)
        }
    }

    fn step_madgwick(&mut self, gyro_dps: [f32; 3], accel_g: [f32; 3], dt: f32) {
        let deg_to_rad = core::f32::consts::PI / 180.0;
        let gx = gyro_dps[0] * deg_to_rad;
        let gy = gyro_dps[1] * deg_to_rad;
        let gz = gyro_dps[2] * deg_to_rad;

        let [mut q0, mut q1, mut q2, mut q3] = self.quat;

        // Gyro quaternion derivative: 0.5 * q * [0, gx, gy, gz]
        let mut q_dot0 = 0.5 * (-q1 * gx - q2 * gy - q3 * gz);
        let mut q_dot1 = 0.5 * (q0 * gx + q2 * gz - q3 * gy);
        let mut q_dot2 = 0.5 * (q0 * gy - q1 * gz + q3 * gx);
        let mut q_dot3 = 0.5 * (q0 * gz + q1 * gy - q2 * gx);

        let a_norm_sq = accel_g[0] * accel_g[0] + accel_g[1] * accel_g[1] + accel_g[2] * accel_g[2];
        if a_norm_sq > 1e-6 {
            let a_mag = a_norm_sq.sqrt();
            let inv_a = 1.0 / a_mag;
            let ax = accel_g[0] * inv_a;
            let ay = accel_g[1] * inv_a;
            let az = accel_g[2] * inv_a;

            // Gravity-reaction reference in world frame is +Y = [0, 1, 0].
            // Body-frame predicted up vector = Row 1 of R(q):
            // f0 = 2*(q1*q2 + q0*q3) - ax
            // f1 = 1 - 2*(q1^2 + q3^2) - ay
            // f2 = 2*(q2*q3 - q0*q1) - az
            let fx_est = 2.0 * (q1 * q2 + q0 * q3);
            let fy_est = 1.0 - 2.0 * (q1 * q1 + q3 * q3);
            let fz_est = 2.0 * (q2 * q3 - q0 * q1);

            let f0 = fx_est - ax;
            let f1 = fy_est - ay;
            let f2 = fz_est - az;

            // Gradient s = J^T * f
            let s0 = 2.0 * q3 * f0 - 2.0 * q1 * f2;
            let s1 = 2.0 * q2 * f0 - 4.0 * q1 * f1 - 2.0 * q0 * f2;
            let s2 = 2.0 * q1 * f0 + 2.0 * q3 * f2;
            let s3 = 2.0 * q0 * f0 - 4.0 * q3 * f1 + 2.0 * q2 * f2;

            let s_norm_sq = s0 * s0 + s1 * s1 + s2 * s2 + s3 * s3;
            if s_norm_sq > 1e-12 {
                let inv_s = 1.0 / s_norm_sq.sqrt();

                // Adaptive recovery: trust accel smoothly at 1g, boost when recovering from large
                // tilt mismatch while stationary, and attenuate during heavy linear shakes.
                let dev_from_1g = (a_mag - 1.0).abs();
                let accel_trust = (1.0 - (dev_from_1g - 0.15).max(0.0) * 1.4).clamp(0.15, 1.0);
                let dot_err = (1.0 - (ax * fx_est + ay * fy_est + az * fz_est)).clamp(0.0, 2.0);
                let gyro_norm_dps = (gyro_dps[0] * gyro_dps[0]
                    + gyro_dps[1] * gyro_dps[1]
                    + gyro_dps[2] * gyro_dps[2])
                    .sqrt();
                let recovery_boost = if dev_from_1g < 0.15 && gyro_norm_dps < 45.0 {
                    dot_err * 0.45
                } else {
                    0.0
                };
                let beta_eff = (MADGWICK_BETA + recovery_boost) * accel_trust;

                q_dot0 -= beta_eff * (s0 * inv_s);
                q_dot1 -= beta_eff * (s1 * inv_s);
                q_dot2 -= beta_eff * (s2 * inv_s);
                q_dot3 -= beta_eff * (s3 * inv_s);
            }
        }

        q0 += q_dot0 * dt;
        q1 += q_dot1 * dt;
        q2 += q_dot2 * dt;
        q3 += q_dot3 * dt;

        let q_norm_sq = q0 * q0 + q1 * q1 + q2 * q2 + q3 * q3;
        if q_norm_sq > 1e-12 {
            let inv_q = 1.0 / q_norm_sq.sqrt();
            self.quat = [q0 * inv_q, q1 * inv_q, q2 * inv_q, q3 * inv_q];
        } else {
            self.quat = [1.0, 0.0, 0.0, 0.0];
        }
    }
}

/// Compute a zero-yaw quaternion aligning body-frame accelerometer vector with world `+Y = [0, 1, 0]`.
fn gravity_aligned_quat(accel_g: [f32; 3]) -> Option<[f32; 4]> {
    let mag_sq = accel_g[0] * accel_g[0] + accel_g[1] * accel_g[1] + accel_g[2] * accel_g[2];
    if mag_sq < 1e-6 {
        return None;
    }
    let inv = 1.0 / mag_sq.sqrt();
    let ux = accel_g[0] * inv;
    let uy = accel_g[1] * inv;
    let uz = accel_g[2] * inv;

    // R_y(0) * R_x(pitch) * R_z(roll) maps world +Y to [cos(p)*sin(r), cos(p)*cos(r), -sin(p)]
    let pitch = (-uz).clamp(-1.0, 1.0).asin();
    let roll = if ux * ux + uy * uy > 1e-8 {
        ux.atan2(uy)
    } else {
        0.0
    };

    let hp = pitch * 0.5;
    let hr = roll * 0.5;
    let (sp, cp) = hp.sin_cos();
    let (sr, cr) = hr.sin_cos();

    // q = q_x(pitch) * q_z(roll) -> w*y + x*z == 0 (identically zero yaw)
    let mut q = [cp * cr, sp * cr, -sp * sr, cp * sr];
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n > 1e-6 {
        let inv_n = 1.0 / n;
        for c in &mut q {
            *c *= inv_n;
        }
        Some(q)
    } else {
        None
    }
}

/// Extract right-handed Y-X-Z Euler angles `(roll_deg, pitch_deg, yaw_deg)` from `[w, x, y, z]`.
fn quat_to_euler_deg(q: [f32; 4]) -> (f32, f32, f32) {
    let [w, x, y, z] = q;
    let rad_to_deg = 180.0 / core::f32::consts::PI;

    let sin_pitch = (2.0 * (w * x - y * z)).clamp(-1.0, 1.0);
    let pitch = sin_pitch.asin();

    let roll = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (x * x + z * z));
    let yaw = if sin_pitch.abs() < 0.9995 {
        (2.0 * (w * y + x * z)).atan2(1.0 - 2.0 * (x * x + y * y))
    } else {
        // Near +/-90 deg pitch singularity, smoothly extract combined yaw/roll angle
        (2.0 * (w * y - x * z)).atan2(1.0 - 2.0 * (y * y + z * z))
    };

    (roll * rad_to_deg, pitch * rad_to_deg, yaw * rad_to_deg)
}
