//! Stateful drift assist reimplemented in Rust with the same control logic and tuned
//! values as the FH5 assist: slip prediction, early slide boost, swing cut, gyro
//! damping, countersteer, yield, input response, slew/lag and CarX-style override.

use crate::cars::CarKind;
use crate::config::{ActiveConfig, gain_from_shown};
use crate::constants::{
    AUTO_CAR_AWD_ANGLE_HI_DEG, AUTO_CAR_AWD_ANGLE_LO_DEG, AUTO_CAR_AWD_FLOOR,
    AUTO_CAR_AWD_RATE_PER_S, BETA_GAIN, BRAKE_SUPPRESS, CORR_SLEW, DSLIP_FLOOR, DSLIP_TAU,
    DSLIP_URGENT, EARLY_BOOST, EARLY_KNEE, INPUT_TAU_MAX, INPUT_TAU_SHAPE, NOISE_FLOOR,
    PREDICT_EXTRA, SHAPE_TAU, SLEW_URGENT, SLIDE_ATTACK, SLIDE_RAMP, SLIDE_RELEASE,
    SPEED_GATE_RAMP_KMH, STEER_LAG, STEER_PER_SLIP, SWING_ATTACK, SWING_CUT, SWING_DEADBAND,
    SWING_RELEASE, SWING_TRIP, SWING_WINDOW, TELEMETRY_TAU, TRANSITION_SPEED, YAW_TAU,
    YIELD_STRENGTH, YIELD_TAU,
};
use crate::telemetry::Telemetry;

const SWING_NONE: f32 = -1.0e9;
const SWING_SENTINEL_MIN: f32 = -1.0e8;

/// Diagnostic snapshot emitted on every [`VirtualFfbWheel::update`] tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct FfbTelemetry {
    /// Final virtual steering output `[-1.0, 1.0]`.
    pub theta: f32,
    /// Kept for snapshot compatibility (assist is direct, not an integrated wheel).
    pub omega: f32,
    /// Driver stick contribution after curve/response/override shaping.
    pub tau_driver: f32,
    /// Automatic countersteer contribution.
    pub tau_caster: f32,
    /// Gyro damping contribution.
    pub tau_yaw: f32,
    /// Predicted sideslip signal used by the assist.
    pub beta_pred: f32,
    /// Smooth speed activation gate (`0.0..=1.0`).
    pub speed_gate: f32,
}

/// Stateful FH5-assist-compatible drift assist.
#[derive(Debug, Clone, Copy)]
pub struct VirtualFfbWheel {
    angle: f32,
    beta_f: f32,
    dbeta_f: f32,
    yaw_f: f32,
    stick_f: f32,
    oppose_f: f32,
    corr: f32,
    corr_lag: f32,
    slide: f32,
    shape: f32,
    swing: f32,
    swing_sign: i8,
    clock: f32,
    swing_t1: f32,
    swing_t2: f32,
    adapt: f32,
    last_car_kind: CarKind,
}

impl Default for VirtualFfbWheel {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualFfbWheel {
    /// Creates a new assist state centered and idle.
    pub const fn new() -> Self {
        Self {
            angle: 0.0,
            beta_f: 0.0,
            dbeta_f: 0.0,
            yaw_f: 0.0,
            stick_f: 0.0,
            oppose_f: 0.0,
            corr: 0.0,
            corr_lag: 0.0,
            slide: 0.0,
            shape: 0.0,
            swing: 0.0,
            swing_sign: 0,
            clock: 0.0,
            swing_t1: SWING_NONE,
            swing_t2: SWING_NONE,
            adapt: 1.0,
            last_car_kind: CarKind::Unknown,
        }
    }

    /// Resets all assist state to neutral.
    #[inline]
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Current virtual steering output in `[-1.0, 1.0]`.
    #[inline]
    pub const fn theta(&self) -> f32 {
        self.angle
    }

    /// Kept for API compatibility; direct assist does not integrate angular velocity.
    #[inline]
    pub const fn omega(&self) -> f32 {
        0.0
    }

    #[cold]
    #[inline(never)]
    fn recover_non_finite(&mut self) {
        self.reset();
    }

    /// Advances the assist by `dt` seconds.
    ///
    /// - `stick_x`: normalized physical left stick in `[-1.0, 1.0]` (after inner deadzone).
    /// - `tm`: current vehicle telemetry snapshot.
    /// - `car_kind`: live car kind (drivetrain + Formula Drift detection) for Auto car adjust.
    /// - `brake`: normalized physical left trigger (`0.0..=1.0`), used for brake suppression.
    /// - `telemetry_alive`: `true` when Forza is actively driving (`IsRaceOn != 0` and fresh).
    /// - `cfg`: precomputed 64-byte [`ActiveConfig`].
    /// - `dt`: elapsed step duration in seconds.
    ///
    /// Returns `(out_x, FfbTelemetry)` where `out_x` is the assisted steering angle in `[-1.0, 1.0]`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn update(
        &mut self,
        stick_x: f32,
        tm: &Telemetry,
        car_kind: CarKind,
        brake: f32,
        telemetry_alive: bool,
        cfg: &ActiveConfig,
        dt: f32,
    ) -> (f32, FfbTelemetry) {
        let stick = if stick_x.is_finite() {
            stick_x.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let brake = if brake.is_finite() {
            brake.clamp(0.0, 1.0)
        } else {
            0.0
        };

        // Bypass when disabled or telemetry is inactive/stale.
        if !cfg.enabled || !telemetry_alive {
            self.angle = stick;
            self.slide = 0.0;
            self.shape = 0.0;
            self.stick_f = stick;
            self.oppose_f = 0.0;
            self.corr = 0.0;
            self.corr_lag = 0.0;
            return (
                stick,
                FfbTelemetry {
                    theta: stick,
                    ..FfbTelemetry::default()
                },
            );
        }

        // Guard against caller-injected non-finite inputs.
        if !tm.beta.is_finite()
            || !tm.yaw_rate.is_finite()
            || !tm.speed_mps.is_finite()
            || !dt.is_finite()
        {
            self.recover_non_finite();
            return (
                stick,
                FfbTelemetry {
                    theta: stick,
                    ..FfbTelemetry::default()
                },
            );
        }

        let dt = dt.clamp(1e-4, 0.05);

        // Car kind memory and Auto car adjust effective strength.
        let reported_kind = car_kind;
        if reported_kind.is_known() {
            self.last_car_kind = reported_kind;
        } else if !self.last_car_kind.is_known() {
            self.last_car_kind = if cfg.car_last_kind.is_known() {
                cfg.car_last_kind
            } else {
                CarKind::Rwd
            };
        }
        let effective_kind = if reported_kind.is_known() {
            reported_kind
        } else {
            self.last_car_kind
        };

        let (base_gain, _) = if cfg.auto_car_adjust() {
            let shown = match effective_kind {
                CarKind::Fwd => cfg.car_fwd,
                CarKind::Rwd | CarKind::Unknown => cfg.car_rwd,
                CarKind::Awd => cfg.car_awd,
                CarKind::FormulaDrift => cfg.car_fd,
            };
            (gain_from_shown(shown), true)
        } else {
            (cfg.counter_gain, false)
        };
        // Matches the FH5 assist: AWD angle adaptation only while telemetry reports AWD.
        let angle_adaptive = cfg.auto_car_adjust() && reported_kind == CarKind::Awd;

        let mut stick = stick;
        let spd_kmh = tm.speed_mps.max(0.0) * 3.6;
        let speed_gate = ((spd_kmh - cfg.min_speed_kmh) / SPEED_GATE_RAMP_KMH).clamp(0.0, 1.0);

        // 1. Steering curve only while sliding (shape envelope is slow to build).
        let curve = cfg.steer_curve;
        if (curve - 1.0).abs() > 0.001 && self.shape > 0.001 && stick != 0.0 {
            let k = 1.0 + (curve - 1.0) * self.shape;
            stick = stick.signum() * stick.abs().powf(k);
        }

        // 2. Steering response / input smoothing during a slide.
        let resp = cfg.reaction.clamp(0.0, 1.0) * 0.5;
        let tau_in = INPUT_TAU_MAX * (1.0 - resp).powf(INPUT_TAU_SHAPE) * self.slide;
        if tau_in > 1e-4 {
            let a_in = 1.0 - (-dt / tau_in).exp();
            self.stick_f += a_in * (stick - self.stick_f);
            stick = self.stick_f;
        } else {
            self.stick_f = stick;
        }

        // 3. Telemetry filters.
        let alpha = 1.0 - (-dt / TELEMETRY_TAU).exp();
        let a_yaw = 1.0 - (-dt / YAW_TAU).exp();
        self.yaw_f += a_yaw * (tm.yaw_rate - self.yaw_f);

        let prev_sig = self.beta_f;
        self.beta_f += alpha * (tm.beta * BETA_GAIN - self.beta_f);
        let sig = self.beta_f;

        let d_alpha = 1.0 - (-dt / DSLIP_TAU).exp();
        let raw_d = (sig - prev_sig) / dt;
        self.dbeta_f += d_alpha * (raw_d - self.dbeta_f);

        // 4. Slip prediction, early boost and swing detection.
        let urgency = ((self.dbeta_f.abs() - DSLIP_FLOOR) / DSLIP_URGENT).clamp(0.0, 1.0);
        let look = self.slide.max(urgency);
        let slip_pred = sig + self.dbeta_f * (TELEMETRY_TAU + PREDICT_EXTRA) * look;
        let slip_abs = slip_pred.abs();

        let usable = (slip_abs - NOISE_FLOOR).max(0.0);
        let excess = usable * (1.0 + EARLY_BOOST / (1.0 + usable / EARLY_KNEE));

        self.clock += dt;
        if slip_pred.abs() > SWING_DEADBAND {
            let sign = if slip_pred > 0.0 { 1i8 } else { -1i8 };
            if self.swing_sign != 0 && sign != self.swing_sign {
                self.swing_t2 = self.swing_t1;
                self.swing_t1 = self.clock;
            }
            self.swing_sign = sign;
        }
        let in1 =
            self.swing_t1 > SWING_SENTINEL_MIN && (self.clock - self.swing_t1) <= SWING_WINDOW;
        let in2 =
            self.swing_t2 > SWING_SENTINEL_MIN && (self.clock - self.swing_t2) <= SWING_WINDOW;
        let crossings = u8::from(in1) + u8::from(in2);
        let swinging = if crossings >= SWING_TRIP { 1.0 } else { 0.0 };
        let tau_sw = if swinging > self.swing {
            SWING_ATTACK
        } else {
            SWING_RELEASE
        };
        self.swing += (1.0 - (-dt / tau_sw).exp()) * (swinging - self.swing);

        // 5. Slide and shape envelopes.
        let raw_slide = (excess / SLIDE_RAMP).clamp(0.0, 1.0) * speed_gate;
        self.shape += (1.0 - (-dt / SHAPE_TAU).exp()) * (raw_slide - self.shape);
        if raw_slide > self.slide {
            self.slide += (1.0 - (-dt / SLIDE_ATTACK).exp()) * (raw_slide - self.slide);
        } else {
            self.slide = raw_slide.max(self.slide * (-dt / SLIDE_RELEASE).exp());
        }

        // 6. Countersteer, gyro damping, authority and AWD adaptation.
        let ov = if cfg.carx_override() { 1.0 } else { 0.0 };
        let want = if slip_pred == 0.0 {
            0.0
        } else {
            -slip_pred.signum()
        };
        let against = (-stick * want).clamp(0.0, 1.0);
        let authority = (1.0 - against * against * (1.0 - ov)).max(0.0);
        let gyro_force = -self.yaw_f * cfg.gyro * self.slide;

        let mut gain = base_gain;
        if angle_adaptive {
            let deg = sig.abs() / BETA_GAIN * 57.295_78;
            let t = ((deg - AUTO_CAR_AWD_ANGLE_LO_DEG)
                / (AUTO_CAR_AWD_ANGLE_HI_DEG - AUTO_CAR_AWD_ANGLE_LO_DEG))
                .clamp(0.0, 1.0);
            let share = AUTO_CAR_AWD_FLOOR + (1.0 - AUTO_CAR_AWD_FLOOR) * t * t * (3.0 - 2.0 * t);
            let step = AUTO_CAR_AWD_RATE_PER_S * dt;
            self.adapt += (share - self.adapt).clamp(-step, step);
            gain *= self.adapt;
        } else {
            self.adapt = 1.0;
        }

        let magnitude = ((gain / 100.0) * excess * STEER_PER_SLIP).min(1.0);
        let mut counter = magnitude * want;
        counter *= (1.0 - brake * BRAKE_SUPPRESS) * speed_gate * authority;
        counter *= 1.0 - SWING_CUT * self.swing;

        // 7. Yield, correction lag and slew limit.
        let mut corr = gyro_force + counter;
        let oppose = if corr.abs() > 1e-6 {
            (-stick * corr.signum()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a_y = 1.0 - (-dt / YIELD_TAU).exp();
        self.oppose_f += a_y * (oppose - self.oppose_f);
        corr *= 1.0 - YIELD_STRENGTH * self.oppose_f * (1.0 - ov);
        corr = corr.clamp(-1.0, 1.0);

        let lag = STEER_LAG;
        if lag > 0.001 {
            let lag_eff = lag / (1.0 + self.yaw_f.abs() * TRANSITION_SPEED);
            self.corr_lag += (1.0 - (-dt / lag_eff).exp()) * (corr - self.corr_lag);
        } else {
            self.corr_lag = corr;
        }

        let slew = CORR_SLEW.max(0.01) * (1.0 + SLEW_URGENT * urgency) * dt;
        self.corr = self.corr_lag.clamp(self.corr - slew, self.corr + slew);

        // 8. Combine driver stick and assist correction.
        let stick_out = stick * (1.0 - ov * self.slide * against);
        let angle = (stick_out + self.corr).clamp(-1.0, 1.0);
        self.angle = if angle.is_finite() { angle } else { 0.0 };

        let diag = FfbTelemetry {
            theta: self.angle,
            omega: 0.0,
            tau_driver: stick_out,
            tau_caster: counter,
            tau_yaw: gyro_force,
            beta_pred: slip_pred,
            speed_gate,
        };
        (self.angle, diag)
    }
}
