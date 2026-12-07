//! Marbles-in-DualSense 2D Physics, Spatial Stereo HD Haptics, and Modal Speaker Synthesizer.

use core::f32::consts::TAU;

pub const MAX_MARBLES: usize = 24;
pub const DEFAULT_MARBLE_COUNT: usize = 8;

pub const MAT_STEEL: u8 = 0;
pub const MAT_GLASS: u8 = 1;
pub const MAT_TUNGSTEN: u8 = 2;
pub const MAT_WOOD: u8 = 3;

const SAMPLE_RATE: f32 = 48_000.0;
const VOICE_POOL_SIZE: usize = 16;

// Chamber dimensions matching the DualSense interior silhouette
const CHAMBER_HALF_W: f32 = 1.0;
const CHAMBER_HALF_H: f32 = 0.72;
const CORNER_RADIUS: f32 = 0.22;

const GRAVITY_ACCEL_SCALE: f32 = 7.6;
const MAX_MARBLE_SPEED: f32 = 14.0;
const IMPACT_SPEED_THRESHOLD: f32 = 0.16;

/// FFI-compatible marble state matching `DsMarbleBody` in `dualsense_core.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MarbleBody {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub flash: f32,
    pub spin: f32,
}

/// FFI-compatible physics snapshot matching `DsMarbleSnapshot` in `dualsense_core.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MarbleSnapshot {
    pub count: u32,
    pub material: u8,
    pub gravity_x: f32,
    pub gravity_y: f32,
    pub impact_energy_l: f32,
    pub impact_energy_r: f32,
    pub rolling_energy: f32,
    pub total_collisions: u32,
    pub bodies: [MarbleBody; MAX_MARBLES],
}

impl Default for MarbleSnapshot {
    fn default() -> Self {
        Self {
            count: DEFAULT_MARBLE_COUNT as u32,
            material: MAT_STEEL,
            gravity_x: 0.0,
            gravity_y: 0.0,
            impact_energy_l: 0.0,
            impact_energy_r: 0.0,
            rolling_energy: 0.0,
            total_collisions: 0,
            bodies: [MarbleBody::default(); MAX_MARBLES],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ModalSpec {
    freqs: [f32; 3],
    amps: [f32; 3],
    spk_tau: f32,
    hap_freq: f32,
    hap_tau: f32,
    sub_freq: f32,
    sub_gain: f32,
    click_gain: f32,
    click_tau: f32,
    mass_scale: f32,
    bounce_bias: f32,
}

fn material_spec(material: u8) -> ModalSpec {
    match material {
        MAT_GLASS => ModalSpec {
            freqs: [2480.0, 4890.0, 7200.0],
            amps: [0.58, 0.44, 0.28],
            spk_tau: 0.024,
            hap_freq: 215.0,
            hap_tau: 0.009,
            sub_freq: 115.0,
            sub_gain: 0.12,
            click_gain: 0.45,
            click_tau: 0.0018,
            mass_scale: 0.88,
            bounce_bias: 1.05,
        },
        MAT_TUNGSTEN => ModalSpec {
            freqs: [920.0, 1840.0, 3100.0],
            amps: [0.68, 0.42, 0.22],
            spk_tau: 0.014,
            hap_freq: 145.0,
            hap_tau: 0.015,
            sub_freq: 86.0,
            sub_gain: 0.50,
            click_gain: 0.30,
            click_tau: 0.0022,
            mass_scale: 1.35,
            bounce_bias: 0.90,
        },
        MAT_WOOD => ModalSpec {
            freqs: [640.0, 1280.0, 2150.0],
            amps: [0.74, 0.46, 0.20],
            spk_tau: 0.009,
            hap_freq: 158.0,
            hap_tau: 0.010,
            sub_freq: 98.0,
            sub_gain: 0.28,
            click_gain: 0.26,
            click_tau: 0.0020,
            mass_scale: 0.72,
            bounce_bias: 0.84,
        },
        _ => ModalSpec {
            // MAT_STEEL (default)
            freqs: [1850.0, 3420.0, 5680.0],
            amps: [0.62, 0.45, 0.26],
            spk_tau: 0.018,
            hap_freq: 185.0,
            hap_tau: 0.011,
            sub_freq: 105.0,
            sub_gain: 0.24,
            click_gain: 0.38,
            click_tau: 0.0018,
            mass_scale: 1.0,
            bounce_bias: 1.0,
        },
    }
}

/// Coupled-form damped sinusoidal resonator state (4 muls/sample, zero phase jumps).
#[derive(Debug, Clone, Copy, Default)]
struct DampedResonator {
    re: f32,
    im: f32,
    cos_w_dec: f32,
    sin_w_dec: f32,
}

impl DampedResonator {
    fn trigger(freq_hz: f32, tau_sec: f32, amp: f32) -> Self {
        let w = (TAU * freq_hz / SAMPLE_RATE).clamp(0.001, 2.8);
        let decay = (-1.0 / (tau_sec.max(0.0005) * SAMPLE_RATE)).exp();
        let (s, c) = w.sin_cos();
        Self {
            re: 0.0,
            im: -amp,
            cos_w_dec: c * decay,
            sin_w_dec: s * decay,
        }
    }

    #[inline]
    fn tick(&mut self) -> f32 {
        let next_re = self.re * self.cos_w_dec - self.im * self.sin_w_dec;
        let next_im = self.re * self.sin_w_dec + self.im * self.cos_w_dec;
        self.re = next_re;
        self.im = next_im;
        next_re
    }

    #[inline]
    fn energy(&self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ImpactVoice {
    active: bool,
    age: u32,
    max_age: u32,
    spk_pan_l: f32,
    spk_pan_r: f32,
    hap_pan_l: f32,
    hap_pan_r: f32,
    partials: [DampedResonator; 3],
    haptic_main: DampedResonator,
    haptic_sub: DampedResonator,
    click_env: f32,
    click_decay: f32,
    sub_gain: f32,
}

impl ImpactVoice {
    fn spawn(
        strength: f32,
        pan: f32,
        pitch_jitter: f32,
        is_wall: bool,
        material: u8,
    ) -> Self {
        let spec = material_spec(material);
        let amp = strength.clamp(0.04, 1.0);
        let p = pan.clamp(-1.0, 1.0);
        let t = (p + 1.0) * 0.5;

        // Equal-power panning for speaker
        let angle = t * core::f32::consts::FRAC_PI_2;
        let (spk_r, spk_l) = (angle.sin(), angle.cos());

        // Strong left/right palm separation for dual voice-coil HD haptics
        let hap_pan_l = ((1.0 - t).powf(1.45) * 1.18).min(1.0);
        let hap_pan_r = (t.powf(1.45) * 1.18).min(1.0);

        let wall_pitch = if is_wall { 0.92 } else { 1.0 };
        let pj = pitch_jitter * wall_pitch;
        let tau_scale = if is_wall { 1.15 } else { 1.0 };

        let partials = [
            DampedResonator::trigger(
                spec.freqs[0] * pj,
                spec.spk_tau * tau_scale,
                amp * spec.amps[0],
            ),
            DampedResonator::trigger(
                spec.freqs[1] * pj,
                spec.spk_tau * 0.78 * tau_scale,
                amp * spec.amps[1],
            ),
            DampedResonator::trigger(
                spec.freqs[2] * pj,
                spec.spk_tau * 0.55 * tau_scale,
                amp * spec.amps[2],
            ),
        ];

        let hap_amp = amp * spec.mass_scale.sqrt() * if is_wall { 1.12 } else { 0.96 };
        let hap_freq = (spec.hap_freq * (0.94 + 0.12 * pitch_jitter) * if is_wall { 0.90 } else { 1.05 })
            .clamp(140.0, 240.0);
        let hap_tau = (spec.hap_tau * if is_wall { 1.25 } else { 0.95 }).clamp(0.008, 0.016);

        let haptic_main = DampedResonator::trigger(hap_freq, hap_tau, hap_amp);
        let haptic_sub = DampedResonator::trigger(
            spec.sub_freq,
            hap_tau * 1.2,
            hap_amp * spec.sub_gain * if is_wall { 1.25 } else { 0.8 },
        );

        let click_decay = (-1.0 / (spec.click_tau * SAMPLE_RATE)).exp();
        let max_age = ((spec.spk_tau.max(hap_tau) * 5.5) * SAMPLE_RATE) as u32;

        Self {
            active: true,
            age: 0,
            max_age: max_age.max(512),
            spk_pan_l: spk_l,
            spk_pan_r: spk_r,
            hap_pan_l,
            hap_pan_r,
            partials,
            haptic_main,
            haptic_sub,
            click_env: amp * spec.click_gain,
            click_decay,
            sub_gain: spec.sub_gain,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct PendingImpact {
    strength: f32,
    pan: f32,
    pitch_jitter: f32,
    is_wall: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct RollFilter {
    bp_l: f32,
    lp_l: f32,
    bp_r: f32,
    lp_r: f32,
    spk_hp_l: f32,
    spk_hp_r: f32,
    spk_prev_l: f32,
    spk_prev_r: f32,
    env_l: f32,
    env_r: f32,
}

/// Complete tactile Marbles-in-DualSense physics + audio + HD haptics engine.
pub struct MarbleEngine {
    count: usize,
    material: u8,
    bounciness: f32,
    friction: f32,
    haptic_gain: f32,
    speaker_gain: f32,
    bodies: [MarbleBody; MAX_MARBLES],
    gravity_x: f32,
    gravity_y: f32,
    lp_ax: f32,
    lp_az: f32,
    prev_gyro: [f32; 3],
    has_prev_gyro: bool,
    impact_energy_l: f32,
    impact_energy_r: f32,
    rolling_energy: f32,
    total_collisions: u32,
    voices: [ImpactVoice; VOICE_POOL_SIZE],
    next_voice_slot: usize,
    pending: [PendingImpact; VOICE_POOL_SIZE],
    pending_len: usize,
    rng: u32,
    roll_filter: RollFilter,
    roll_phase_acc: f32,
}

impl MarbleEngine {
    pub fn new(count: u32) -> Self {
        let initial_count = if count == 0 {
            DEFAULT_MARBLE_COUNT
        } else {
            (count as usize).clamp(1, MAX_MARBLES)
        };
        let mut engine = Self {
            count: initial_count,
            material: MAT_STEEL,
            bounciness: 0.72,
            friction: 0.14,
            haptic_gain: 1.0,
            speaker_gain: 1.0,
            bodies: [MarbleBody::default(); MAX_MARBLES],
            gravity_x: 0.0,
            gravity_y: 0.0,
            lp_ax: 0.0,
            lp_az: 0.0,
            prev_gyro: [0.0; 3],
            has_prev_gyro: false,
            impact_energy_l: 0.0,
            impact_energy_r: 0.0,
            rolling_energy: 0.0,
            total_collisions: 0,
            voices: [ImpactVoice::default(); VOICE_POOL_SIZE],
            next_voice_slot: 0,
            pending: [PendingImpact::default(); VOICE_POOL_SIZE],
            pending_len: 0,
            rng: 0x5A17_93E1,
            roll_filter: RollFilter::default(),
            roll_phase_acc: 0.0,
        };
        engine.layout_marbles(0, initial_count);
        engine
    }

    pub fn configure(
        &mut self,
        count: u32,
        material: u8,
        bounciness: f32,
        friction: f32,
        haptic_gain: f32,
        speaker_gain: f32,
    ) {
        let new_count = (count as usize).clamp(1, MAX_MARBLES);
        let old_count = self.count;
        self.count = new_count;
        self.material = if material <= MAT_WOOD { material } else { MAT_STEEL };
        self.bounciness = bounciness.clamp(0.0, 0.96);
        self.friction = friction.clamp(0.0, 1.0);
        self.haptic_gain = haptic_gain.clamp(0.0, 4.0);
        self.speaker_gain = speaker_gain.clamp(0.0, 4.0);

        let base_r = Self::radius_for_count(new_count);
        for i in 0..old_count.min(new_count) {
            let jitter = 0.94 + 0.12 * ((i % 5) as f32 / 4.0);
            self.bodies[i].radius = base_r * jitter;
        }
        if new_count > old_count {
            self.layout_marbles(old_count, new_count);
        }
        self.resolve_all_overlaps();
    }

    pub fn shake_impulse(&mut self, ix: f32, iy: f32) {
        let sx = if ix.is_finite() { ix.clamp(-12.0, 12.0) } else { 0.0 };
        let sy = if iy.is_finite() { iy.clamp(-12.0, 12.0) } else { 0.0 };
        for i in 0..self.count {
            let jx = (self.next_rand_bipolar()) * 0.18 * (sx.abs() + 0.5);
            let jy = (self.next_rand_bipolar()) * 0.18 * (sy.abs() + 0.5);
            let b = &mut self.bodies[i];
            b.vx = (b.vx + sx + jx).clamp(-MAX_MARBLE_SPEED, MAX_MARBLE_SPEED);
            b.vy = (b.vy + sy + jy).clamp(-MAX_MARBLE_SPEED, MAX_MARBLE_SPEED);
        }
    }

    pub fn step(
        &mut self,
        accel_x: f32,
        accel_y: f32,
        accel_z: f32,
        gyro_x: f32,
        gyro_y: f32,
        gyro_z: f32,
        dt: f32,
    ) {
        let dt_safe = if dt.is_finite() { dt.clamp(0.0001, 0.05) } else { 0.004 };
        let ax = if accel_x.is_finite() { accel_x.clamp(-16.0, 16.0) } else { 0.0 };
        let _ay = if accel_y.is_finite() { accel_y.clamp(-16.0, 16.0) } else { 1.0 };
        let az = if accel_z.is_finite() { accel_z.clamp(-16.0, 16.0) } else { 0.0 };
        let gx = if gyro_x.is_finite() { gyro_x.clamp(-2500.0, 2500.0) } else { 0.0 };
        let gy = if gyro_y.is_finite() { gyro_y.clamp(-2500.0, 2500.0) } else { 0.0 };
        let gz = if gyro_z.is_finite() { gyro_z.clamp(-2500.0, 2500.0) } else { 0.0 };

        // High-pass shake extraction on lateral accelerations so gentle tilt & vigorous shakes both pop
        let lp_alpha = (dt_safe / 0.12).clamp(0.01, 0.45);
        self.lp_ax += (ax - self.lp_ax) * lp_alpha;
        self.lp_az += (az - self.lp_az) * lp_alpha;
        let hp_ax = ax - self.lp_ax;
        let hp_az = az - self.lp_az;

        // Angular kick from rapid wrist rotation (deg/s -> rad/s and angular jerk)
        let deg_to_rad = core::f32::consts::PI / 180.0;
        let (dgx, dgy, dgz) = if self.has_prev_gyro {
            (
                ((gx - self.prev_gyro[0]) / dt_safe).clamp(-8000.0, 8000.0) * deg_to_rad,
                ((gy - self.prev_gyro[1]) / dt_safe).clamp(-8000.0, 8000.0) * deg_to_rad,
                ((gz - self.prev_gyro[2]) / dt_safe).clamp(-8000.0, 8000.0) * deg_to_rad,
            )
        } else {
            self.has_prev_gyro = true;
            (0.0, 0.0, 0.0)
        };
        self.prev_gyro = [gx, gy, gz];

        let wy = gy * deg_to_rad;

        // Lateral tilt gravity + amplified high-pass shake + roll/pitch wrist-snap kick
        let eff_gx = (-ax - hp_ax * 1.45) * GRAVITY_ACCEL_SCALE - dgz * 0.42;
        let eff_gy = (az + hp_az * 1.45) * GRAVITY_ACCEL_SCALE + dgx * 0.42;
        self.gravity_x = -ax;
        self.gravity_y = az;

        // Smooth decay on snapshot UI meters
        let meter_decay = (-dt_safe * 10.0).exp();
        self.impact_energy_l *= meter_decay;
        self.impact_energy_r *= meter_decay;

        let spec = material_spec(self.material);
        let restitution = (self.bounciness * spec.bounce_bias).clamp(0.0, 0.96);
        let drag = 0.65 + self.friction * 5.2;

        const SUBSTEPS: usize = 4;
        let sub_dt = dt_safe / SUBSTEPS as f32;
        let damp = (-drag * sub_dt).exp();

        for _ in 0..SUBSTEPS {
            for i in 0..self.count {
                let b = &mut self.bodies[i];
                // Tangential swirl & gentle centrifugal sling during yaw twists
                let swirl_x = dgy * b.y * 0.45 + wy * wy * b.x * 0.15;
                let swirl_y = -dgy * b.x * 0.45 + wy * wy * b.y * 0.15;

                b.vx = (b.vx + (eff_gx + swirl_x) * sub_dt) * damp;
                b.vy = (b.vy + (eff_gy + swirl_y) * sub_dt) * damp;

                // Tiny Coulomb threshold damping when nearly resting so piles settle calmly
                let speed_sq = b.vx * b.vx + b.vy * b.vy;
                if speed_sq < 0.0025 {
                    b.vx *= 0.85;
                    b.vy *= 0.85;
                } else {
                    let speed = speed_sq.sqrt();
                    if speed > MAX_MARBLE_SPEED {
                        let s = MAX_MARBLE_SPEED / speed;
                        b.vx *= s;
                        b.vy *= s;
                    }
                }

                b.x += b.vx * sub_dt;
                b.y += b.vy * sub_dt;
                b.spin = (b.spin + (b.vx - b.vy * 0.4) * sub_dt / b.radius.max(0.02))
                    .rem_euclid(TAU);
                b.flash = (b.flash - sub_dt * 5.2).max(0.0);
            }

            self.collide_marbles(restitution);
            self.collide_walls(restitution);
        }

        // Flush queued impacts into the 16-voice modal/haptic synth pool
        for idx in 0..self.pending_len {
            let ev = self.pending[idx];
            self.spawn_voice(ev.strength, ev.pan, ev.pitch_jitter, ev.is_wall);
        }
        self.pending_len = 0;

        // Compute aggregate rolling energy for snapshot
        let mut speed_sum = 0.0f32;
        for i in 0..self.count {
            let b = &self.bodies[i];
            speed_sum += (b.vx * b.vx + b.vy * b.vy).sqrt();
        }
        let avg_speed = speed_sum / (self.count as f32).max(1.0);
        self.rolling_energy = (avg_speed / 3.8).clamp(0.0, 1.0);
    }

    pub fn render_block(
        &mut self,
        speaker_stereo_512: &mut [f32; 1024],
        haptic_stereo_512: &mut [f32; 1024],
        bt_haptic_64: &mut [i8; 64],
    ) {
        let mut rolling_l = 0.0f32;
        let mut rolling_r = 0.0f32;
        let mut avg_speed = 0.0f32;
        for i in 0..self.count {
            let b = &self.bodies[i];
            let spd = (b.vx * b.vx + b.vy * b.vy).sqrt();
            if spd > 0.06 {
                let norm = ((spd - 0.06) / 3.8).clamp(0.0, 1.0);
                let t = ((b.x + 1.0) * 0.5).clamp(0.0, 1.0);
                rolling_l += norm * (1.0 - t).powf(1.2);
                rolling_r += norm * t.powf(1.2);
                avg_speed += norm;
            }
        }
        let norm_scale = 1.0 / (self.count as f32).sqrt().max(1.0);
        rolling_l = (rolling_l * norm_scale).clamp(0.0, 1.0);
        rolling_r = (rolling_r * norm_scale).clamp(0.0, 1.0);
        avg_speed = (avg_speed / (self.count as f32).max(1.0)).clamp(0.0, 1.0);

        // Rolling resonance frequency & well-damped band-pass coefficients (~85-130 Hz crisp micro-grain)
        let roll_hz = 75.0 + avg_speed * 60.0;
        let f_cut = 2.0 * (core::f32::consts::PI * roll_hz / SAMPLE_RATE).sin();
        let q_damp = 0.72; // Well-damped tactile grain without resonant booming
        let roll_trigger_prob = 0.018 + avg_speed * 0.085;

        for frame in 0..512 {
            let mut spk_l = 0.0f32;
            let mut spk_r = 0.0f32;
            let mut hap_l = 0.0f32;
            let mut hap_r = 0.0f32;

            // Render active modal/haptic impact voices
            let noise = self.next_rand_bipolar();
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                let p0 = v.partials[0].tick();
                let p1 = v.partials[1].tick();
                let p2 = v.partials[2].tick();
                let click = noise * v.click_env;
                v.click_env *= v.click_decay;

                let spk_mono = p0 + p1 + p2 + click;
                spk_l += spk_mono * v.spk_pan_l;
                spk_r += spk_mono * v.spk_pan_r;

                let hap_mono = v.haptic_main.tick() + v.haptic_sub.tick() * v.sub_gain;
                hap_l += hap_mono * v.hap_pan_l;
                hap_r += hap_mono * v.hap_pan_r;

                v.age += 1;
                if v.age >= v.max_age {
                    let rem_e = v.partials[0].energy() + v.haptic_main.energy();
                    if rem_e < 1e-8 {
                        v.active = false;
                    }
                }
            }

            // Smooth per-sample rolling energy envelope (~5 ms time constant) so block-boundary
            // updates never create step modulation or start/stop pops in haptics or speaker audio.
            self.roll_filter.env_l += (rolling_l - self.roll_filter.env_l) * 0.004;
            self.roll_filter.env_r += (rolling_r - self.roll_filter.env_r) * 0.004;
            let env_l = self.roll_filter.env_l;
            let env_r = self.roll_filter.env_r;

            // Continuous rolling grain texture (75-135 Hz micro-bumps panned by marble X)
            let filter_active = env_l > 1e-4
                || env_r > 1e-4
                || self.roll_filter.bp_l.abs() > 1e-5
                || self.roll_filter.bp_r.abs() > 1e-5
                || self.roll_filter.spk_hp_l.abs() > 1e-5
                || self.roll_filter.spk_hp_r.abs() > 1e-5;
            if filter_active {
                self.roll_phase_acc += roll_hz / SAMPLE_RATE;
                if self.roll_phase_acc >= 1.0 {
                    self.roll_phase_acc -= 1.0;
                }
                let trig_l = if env_l > 1e-4 && self.next_rand_u01() < roll_trigger_prob {
                    self.next_rand_bipolar() * env_l * 1.15
                } else {
                    0.0
                };
                let trig_r = if env_r > 1e-4 && self.next_rand_u01() < roll_trigger_prob {
                    self.next_rand_bipolar() * env_r * 1.15
                } else {
                    0.0
                };
                let hum = (self.roll_phase_acc * TAU).sin() * 0.04;

                let in_l = trig_l + hum * env_l;
                let in_r = trig_r + hum * env_r;

                // State-variable bandpass around 75..135 Hz for tactile haptic grain
                let hp_l = in_l - self.roll_filter.lp_l - q_damp * self.roll_filter.bp_l;
                self.roll_filter.bp_l += f_cut * hp_l;
                self.roll_filter.lp_l += f_cut * self.roll_filter.bp_l;

                let hp_r = in_r - self.roll_filter.lp_r - q_damp * self.roll_filter.bp_r;
                self.roll_filter.bp_r += f_cut * hp_r;
                self.roll_filter.lp_r += f_cut * self.roll_filter.bp_r;

                hap_l += self.roll_filter.bp_l * 0.55;
                hap_r += self.roll_filter.bp_r * 0.55;

                // High-passed rattle texture for speaker
                let raw_rattle_l = (trig_l * 0.45 + self.roll_filter.bp_l * 0.18) * 0.30;
                let raw_rattle_r = (trig_r * 0.45 + self.roll_filter.bp_r * 0.18) * 0.30;
                self.roll_filter.spk_hp_l =
                    0.92 * (self.roll_filter.spk_hp_l + raw_rattle_l - self.roll_filter.spk_prev_l);
                self.roll_filter.spk_prev_l = raw_rattle_l;
                self.roll_filter.spk_hp_r =
                    0.92 * (self.roll_filter.spk_hp_r + raw_rattle_r - self.roll_filter.spk_prev_r);
                self.roll_filter.spk_prev_r = raw_rattle_r;

                spk_l += self.roll_filter.spk_hp_l;
                spk_r += self.roll_filter.spk_hp_r;
            } else {
                self.roll_filter.bp_l = 0.0;
                self.roll_filter.lp_l = 0.0;
                self.roll_filter.bp_r = 0.0;
                self.roll_filter.lp_r = 0.0;
                self.roll_filter.spk_hp_l = 0.0;
                self.roll_filter.spk_hp_r = 0.0;
                self.roll_filter.spk_prev_l = 0.0;
                self.roll_filter.spk_prev_r = 0.0;
            }

            let idx = frame * 2;
            speaker_stereo_512[idx] = (spk_l * self.speaker_gain).tanh();
            speaker_stereo_512[idx + 1] = (spk_r * self.speaker_gain).tanh();
            haptic_stereo_512[idx] = (hap_l * self.haptic_gain).tanh();
            haptic_stereo_512[idx + 1] = (hap_r * self.haptic_gain).tanh();
        }

        // Decimate 512 stereo frames @ 48 kHz -> 32 stereo int8 frames @ 3,000 Hz (16:1 box average)
        decimate_512_to_bt_64(haptic_stereo_512, bt_haptic_64);
    }

    pub fn snapshot(&self) -> MarbleSnapshot {
        MarbleSnapshot {
            count: self.count as u32,
            material: self.material,
            gravity_x: self.gravity_x,
            gravity_y: self.gravity_y,
            impact_energy_l: self.impact_energy_l.clamp(0.0, 1.0),
            impact_energy_r: self.impact_energy_r.clamp(0.0, 1.0),
            rolling_energy: self.rolling_energy,
            total_collisions: self.total_collisions,
            bodies: self.bodies,
        }
    }

    fn radius_for_count(count: usize) -> f32 {
        if count <= 8 {
            0.082
        } else if count <= 14 {
            0.072
        } else {
            0.062
        }
    }

    fn layout_marbles(&mut self, start_idx: usize, end_idx: usize) {
        let base_r = Self::radius_for_count(self.count);
        let cols = 6usize;
        for i in start_idx..end_idx.min(MAX_MARBLES) {
            let row = i / cols;
            let col = i % cols;
            let x = -0.68 + col as f32 * 0.27;
            let y = 0.44 - row as f32 * 0.27;
            let jitter = 0.94 + 0.12 * ((i % 5) as f32 / 4.0);
            self.bodies[i] = MarbleBody {
                x: x.clamp(-0.82, 0.82),
                y: y.clamp(-0.54, 0.54),
                vx: 0.0,
                vy: 0.0,
                radius: base_r * jitter,
                flash: 0.0,
                spin: (i as f32) * 0.7,
            };
        }
    }

    fn resolve_all_overlaps(&mut self) {
        for _ in 0..4 {
            for i in 0..self.count {
                for j in (i + 1)..self.count {
                    let dx = self.bodies[j].x - self.bodies[i].x;
                    let dy = self.bodies[j].y - self.bodies[i].y;
                    let min_d = self.bodies[i].radius + self.bodies[j].radius;
                    let d_sq = dx * dx + dy * dy;
                    if d_sq < min_d * min_d {
                        let d = d_sq.sqrt().max(1e-5);
                        let nx = if d_sq > 1e-10 { dx / d } else { 1.0 };
                        let ny = if d_sq > 1e-10 { dy / d } else { 0.0 };
                        let corr = 0.51 * (min_d - d);
                        self.bodies[i].x -= nx * corr;
                        self.bodies[i].y -= ny * corr;
                        self.bodies[j].x += nx * corr;
                        self.bodies[j].y += ny * corr;
                    }
                }
            }
            self.collide_walls(0.0);
        }
    }

    fn collide_marbles(&mut self, restitution: f32) {
        for i in 0..self.count {
            for j in (i + 1)..self.count {
                let (bi_x, bi_y, bi_vx, bi_vy, bi_r) = {
                    let b = &self.bodies[i];
                    (b.x, b.y, b.vx, b.vy, b.radius)
                };
                let (bj_x, bj_y, bj_vx, bj_vy, bj_r) = {
                    let b = &self.bodies[j];
                    (b.x, b.y, b.vx, b.vy, b.radius)
                };

                let dx = bj_x - bi_x;
                let dy = bj_y - bi_y;
                let min_dist = bi_r + bj_r;
                let dist_sq = dx * dx + dy * dy;
                if dist_sq >= min_dist * min_dist {
                    continue;
                }

                let dist = dist_sq.sqrt();
                let (nx, ny) = if dist > 1e-5 {
                    (dx / dist, dy / dist)
                } else {
                    (1.0, 0.0)
                };

                // Mass proportional to radius^2
                let mi = bi_r * bi_r;
                let mj = bj_r * bj_r;
                let inv_m_sum = 1.0 / (mi + mj);

                let overlap = min_dist - dist;
                self.bodies[i].x -= nx * overlap * (mj * inv_m_sum);
                self.bodies[i].y -= ny * overlap * (mj * inv_m_sum);
                self.bodies[j].x += nx * overlap * (mi * inv_m_sum);
                self.bodies[j].y += ny * overlap * (mi * inv_m_sum);

                let rvx = bj_vx - bi_vx;
                let rvy = bj_vy - bi_vy;
                let vn = rvx * nx + rvy * ny;
                if vn >= 0.0 {
                    continue;
                }

                let impact_speed = -vn;
                let e = if impact_speed < 0.14 { 0.0 } else { restitution };
                let j_imp = -(1.0 + e) * vn * (mi * mj * inv_m_sum);

                self.bodies[i].vx -= (j_imp / mi) * nx;
                self.bodies[i].vy -= (j_imp / mi) * ny;
                self.bodies[j].vx += (j_imp / mj) * nx;
                self.bodies[j].vy += (j_imp / mj) * ny;

                // Subtle tangential rolling coupling
                let tx = -ny;
                let ty = nx;
                let vt = rvx * tx + rvy * ty;
                let tang_imp = -vt * 0.04 * (mi * mj * inv_m_sum);
                self.bodies[i].vx -= (tang_imp / mi) * tx;
                self.bodies[i].vy -= (tang_imp / mi) * ty;
                self.bodies[j].vx += (tang_imp / mj) * tx;
                self.bodies[j].vy += (tang_imp / mj) * ty;

                if impact_speed > IMPACT_SPEED_THRESHOLD {
                    let glow = (impact_speed * 0.30).clamp(0.18, 1.0);
                    self.bodies[i].flash = self.bodies[i].flash.max(glow);
                    self.bodies[j].flash = self.bodies[j].flash.max(glow);
                    let pan = ((bi_x + bj_x) * 0.5).clamp(-1.0, 1.0);
                    let strength = (impact_speed * 0.24).clamp(0.05, 1.0);
                    self.record_impact(strength, pan, false);
                }
            }
        }
    }

    fn collide_walls(&mut self, restitution: f32) {
        let inner_x = CHAMBER_HALF_W - CORNER_RADIUS;
        let inner_y = CHAMBER_HALF_H - CORNER_RADIUS;

        for i in 0..self.count {
            let r = self.bodies[i].radius;
            let mut x = self.bodies[i].x;
            let mut y = self.bodies[i].y;
            let mut vx = self.bodies[i].vx;
            let mut vy = self.bodies[i].vy;

            let mut hit_nx = 0.0f32;
            let mut hit_ny = 0.0f32;
            let mut hit = false;

            if x.abs() > inner_x && y.abs() > inner_y {
                // Curved corner pocket arc
                let cx = inner_x.copysign(x);
                let cy = inner_y.copysign(y);
                let dx = x - cx;
                let dy = y - cy;
                let max_d = (CORNER_RADIUS - r).max(0.01);
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > max_d && dist > 1e-6 {
                    let nx = -dx / dist;
                    let ny = -dy / dist;
                    x = cx + (dx / dist) * max_d;
                    y = cy + (dy / dist) * max_d;
                    hit_nx = nx;
                    hit_ny = ny;
                    hit = true;
                }
            } else {
                let lim_x = CHAMBER_HALF_W - r;
                let lim_y = CHAMBER_HALF_H - r;
                if x < -lim_x {
                    x = -lim_x;
                    hit_nx = 1.0;
                    hit_ny = 0.0;
                    hit = true;
                } else if x > lim_x {
                    x = lim_x;
                    hit_nx = -1.0;
                    hit_ny = 0.0;
                    hit = true;
                }
                if y < -lim_y {
                    y = -lim_y;
                    hit_nx = 0.0;
                    hit_ny = 1.0;
                    hit = true;
                } else if y > lim_y {
                    y = lim_y;
                    hit_nx = 0.0;
                    hit_ny = -1.0;
                    hit = true;
                }
            }

            if hit {
                let vn = vx * hit_nx + vy * hit_ny;
                if vn < 0.0 {
                    let impact_speed = -vn;
                    let e = if impact_speed < 0.14 { 0.0 } else { restitution };
                    vx -= (1.0 + e) * vn * hit_nx;
                    vy -= (1.0 + e) * vn * hit_ny;

                    // Slight wall tangential drag
                    let tx = -hit_ny;
                    let ty = hit_nx;
                    let vt = vx * tx + vy * ty;
                    vx -= vt * 0.03 * tx;
                    vy -= vt * 0.03 * ty;

                    if impact_speed > IMPACT_SPEED_THRESHOLD {
                        let glow = (impact_speed * 0.28).clamp(0.16, 1.0);
                        self.bodies[i].flash = self.bodies[i].flash.max(glow);
                        let pan = x.clamp(-1.0, 1.0);
                        let strength = (impact_speed * 0.22).clamp(0.05, 1.0);
                        self.bodies[i].x = x;
                        self.bodies[i].y = y;
                        self.bodies[i].vx = vx;
                        self.bodies[i].vy = vy;
                        self.record_impact(strength, pan, true);
                        continue;
                    }
                }
            }

            self.bodies[i].x = x;
            self.bodies[i].y = y;
            self.bodies[i].vx = vx;
            self.bodies[i].vy = vy;
        }
    }

    fn record_impact(&mut self, strength: f32, pan: f32, is_wall: bool) {
        self.total_collisions = self.total_collisions.wrapping_add(1);
        let t = ((pan + 1.0) * 0.5).clamp(0.0, 1.0);
        self.impact_energy_l = (self.impact_energy_l + strength * (1.0 - t) * 1.2).min(1.0);
        self.impact_energy_r = (self.impact_energy_r + strength * t * 1.2).min(1.0);

        let jitter = 0.93 + self.next_rand_u01() * 0.14;
        if self.pending_len < VOICE_POOL_SIZE {
            self.pending[self.pending_len] = PendingImpact {
                strength,
                pan,
                pitch_jitter: jitter,
                is_wall,
            };
            self.pending_len += 1;
        } else {
            // Replace weakest pending impact if pool is saturated
            let mut min_idx = 0;
            let mut min_str = self.pending[0].strength;
            for idx in 1..VOICE_POOL_SIZE {
                if self.pending[idx].strength < min_str {
                    min_str = self.pending[idx].strength;
                    min_idx = idx;
                }
            }
            if strength > min_str {
                self.pending[min_idx] = PendingImpact {
                    strength,
                    pan,
                    pitch_jitter: jitter,
                    is_wall,
                };
            }
        }
    }

    fn spawn_voice(&mut self, strength: f32, pan: f32, pitch_jitter: f32, is_wall: bool) {
        // Prefer an inactive slot before round-robin stealing
        let mut slot = None;
        for i in 0..VOICE_POOL_SIZE {
            if !self.voices[i].active {
                slot = Some(i);
                break;
            }
        }
        let idx = slot.unwrap_or_else(|| {
            let s = self.next_voice_slot;
            self.next_voice_slot = (self.next_voice_slot + 1) % VOICE_POOL_SIZE;
            s
        });
        self.voices[idx] = ImpactVoice::spawn(strength, pan, pitch_jitter, is_wall, self.material);
    }

    #[inline]
    fn next_rand_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    #[inline]
    fn next_rand_u01(&mut self) -> f32 {
        (self.next_rand_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    #[inline]
    fn next_rand_bipolar(&mut self) -> f32 {
        self.next_rand_u01() * 2.0 - 1.0
    }
}

/// Decimate 512 stereo f32 frames @ 48 kHz into 32 stereo i8 frames @ 3,000 Hz (64 bytes).
#[inline]
pub(crate) fn decimate_512_to_bt_64(haptic_stereo_512: &[f32; 1024], bt_haptic_64: &mut [i8; 64]) {
    for f in 0..32 {
        let base = f * 16;
        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        for s in 0..16 {
            let idx = (base + s) * 2;
            sum_l += haptic_stereo_512[idx];
            sum_r += haptic_stereo_512[idx + 1];
        }
        let avg_l = (sum_l * (1.0 / 16.0)).clamp(-1.0, 1.0);
        let avg_r = (sum_r * (1.0 / 16.0)).clamp(-1.0, 1.0);
        bt_haptic_64[f * 2] = (avg_l * 127.0).round().clamp(-127.0, 127.0) as i8;
        bt_haptic_64[f * 2 + 1] = (avg_r * 127.0).round().clamp(-127.0, 127.0) as i8;
    }
}
