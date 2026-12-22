//! 2nd-Order EPS Steering Rack + Front-Tire Velocity Alignment (SAT) +
//! Biomechanical Variable Hand Impedance physics model.
//!
//! Models a physical electric/hydraulic power-steering column with angular position
//! `theta in [-1, 1]` and angular velocity `omega = d(theta)/dt` (lock/s):
//!
//! `J_eff * alpha = K_col * (theta_eq - theta) - c_lin * omega - c_hyd * |omega| * omega`
//!
//! Key classical vehicle-dynamics mechanisms:
//! - **Road Velocity-Aligned Caster (`theta_vel`):** Front wheels align directly with the
//!   vehicle's lead-compensated velocity vector instead of applying blind open-loop torque.
//! - **Biomechanical Variable Hand Impedance (`K_hand`):** Relaxed palm compliance when hands
//!   are off (`stick == 0`) during a slide lets the wheel self-align freely; firm grip when
//!   actively steering or driving straight delivers instant initiation & transition authority.
//! - **Pneumatic Trail Collapse:** Opposing driver input naturally softens front-tire aligning
//!   resistance so turn-in and flick initiations never fight the driver.
//! - **Oversteer / Understeer Tire-Slip Balance:** Compares `front_slip` vs `rear_slip` from
//!   Forza telemetry so heavy front-axle understeer attenuates false countersteer while true
//!   oversteer (and four-wheel drifts) retain 100% alignment strength.
//! - **EPS Straight-Line Crispness & Hydraulic Rack Viscosity:** Minimal inertia and linear
//!   1:1 stick mapping in straight/grip driving; critically damped column plus turbulent
//!   hydraulic orifice damping during passive drift unwind.

use crate::cars::Drivetrain;
use crate::config::ActiveConfig;
use crate::constants::{
    AUTO_CAR_AWD_ANGLE_HI_DEG, AUTO_CAR_AWD_ANGLE_LO_DEG, AUTO_CAR_AWD_FLOOR,
    AUTO_CAR_AWD_RATE_PER_S, AUTO_CAR_FWD_FACTOR, AUTO_CAR_RWD_FACTOR, BETA_DEADBAND,
    DRIFT_BLEND_RAD, INERTIA_STRAIGHT, K_COLUMN, K_HAND_MAX, K_HAND_MIN, K_HAND_PALM, K_ROAD_BASE,
    LOCK_ANGLE_RAD, ROAD_ACTIVE_SPAN_RAD, SLIDE_ENV_SPAN_RAD, SLIDE_ENV_START_RAD,
    SPEED_GATE_RAMP_KMH, SPEED_SENS_FLOOR, SPEED_SENS_REF_KMH, SUBSTEP_2_DT_THRESHOLD,
    SUBSTEP_4_DT_THRESHOLD, TAU_BETA, TAU_DBETA, TAU_SLIDE_ATTACK, TAU_SLIDE_RELEASE,
    TAU_UNDERSTEER, TAU_YAW, UNDERSTEER_FRONT_MIN, UNDERSTEER_MAX_ATTEN, UNDERSTEER_SLIP_MARGIN,
    UNDERSTEER_SLIP_SPAN, ZETA_CRITICAL,
};
use crate::telemetry::Telemetry;

/// Diagnostic snapshot emitted on every [`VirtualFfbWheel::update`] tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct FfbTelemetry {
    /// Virtual wheel angular position `theta in [-1.0, 1.0]`.
    pub theta: f32,
    /// Virtual wheel angular velocity `omega` (lock/s).
    pub omega: f32,
    /// Driver hand torque contribution `tau_driver`.
    pub tau_driver: f32,
    /// Road self-aligning caster torque contribution `tau_caster`.
    pub tau_caster: f32,
    /// Yaw-rate stabilizer torque contribution `tau_yaw`.
    pub tau_yaw: f32,
    /// Lead-compensated predicted sideslip angle (rad).
    pub beta_pred: f32,
    /// Smooth speed activation gate (`0.0..=1.0`).
    pub speed_gate: f32,
}

/// Stateful 2nd-order EPS Virtual FFB Wheel integrator.
#[derive(Debug, Clone, Copy)]
pub struct VirtualFfbWheel {
    theta: f32,
    omega: f32,
    beta_f: f32,
    dbeta_f: f32,
    yaw_f: f32,
    slide_env: f32,
    understeer_f: f32,
    last_drivetrain: Drivetrain,
    awd_adapt: f32,
}

impl Default for VirtualFfbWheel {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualFfbWheel {
    /// Creates a new wheel centered at `theta = 0.0, omega = 0.0`.
    pub const fn new() -> Self {
        Self {
            theta: 0.0,
            omega: 0.0,
            beta_f: 0.0,
            dbeta_f: 0.0,
            yaw_f: 0.0,
            slide_env: 0.0,
            understeer_f: 1.0,
            last_drivetrain: Drivetrain::Unknown,
            awd_adapt: 1.0,
        }
    }

    /// Resets the wheel position, velocity, and telemetry filters to neutral.
    #[inline]
    pub fn reset(&mut self) {
        self.theta = 0.0;
        self.omega = 0.0;
        self.beta_f = 0.0;
        self.dbeta_f = 0.0;
        self.yaw_f = 0.0;
        self.slide_env = 0.0;
        self.understeer_f = 1.0;
        self.last_drivetrain = Drivetrain::Unknown;
        self.awd_adapt = 1.0;
    }

    /// Current virtual wheel angular position `theta in [-1.0, 1.0]`.
    #[inline]
    pub const fn theta(&self) -> f32 {
        self.theta
    }

    /// Current virtual wheel angular velocity `omega` (lock/s).
    #[inline]
    pub const fn omega(&self) -> f32 {
        self.omega
    }

    #[cold]
    #[inline(never)]
    fn recover_non_finite(&mut self) {
        self.reset();
    }

    /// Advances the 2nd-order EPS Virtual FFB Wheel by `dt` seconds.
    ///
    /// - `stick_x`: normalized physical left stick in `[-1.0, 1.0]` (after inner deadzone).
    /// - `tm`: current vehicle telemetry snapshot.
    /// - `drivetrain`: live Forza `DrivetrainType` (used by Auto car adjust).
    /// - `telemetry_alive`: `true` when Forza is actively driving (`IsRaceOn != 0` and fresh).
    /// - `cfg`: precomputed 64-byte [`ActiveConfig`].
    /// - `dt`: elapsed step duration in seconds.
    ///
    /// Returns `(out_x, FfbTelemetry)` where `out_x` is the virtual wheel angle in `[-1.0, 1.0]`.
    #[inline]
    pub fn update(
        &mut self,
        stick_x: f32,
        tm: &Telemetry,
        drivetrain: Drivetrain,
        telemetry_alive: bool,
        cfg: &ActiveConfig,
        dt: f32,
    ) -> (f32, FfbTelemetry) {
        let stick = if stick_x.is_finite() {
            stick_x.clamp(-1.0, 1.0)
        } else {
            0.0
        };

        // Bypass when disabled or telemetry is inactive/stale.
        if !cfg.enabled || !telemetry_alive {
            self.theta = stick;
            self.omega = 0.0;
            self.beta_f = 0.0;
            self.dbeta_f = 0.0;
            self.yaw_f = 0.0;
            self.slide_env = 0.0;
            self.understeer_f = 1.0;
            self.awd_adapt = 1.0;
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
            || !tm.brake.is_finite()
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

        // 1. Telemetry low-pass filters & UDP latency lead compensation.
        let alpha_beta = 1.0 - (-dt / TAU_BETA).exp();
        let alpha_deriv = 1.0 - (-dt / TAU_DBETA).exp();
        let alpha_yaw = 1.0 - (-dt / TAU_YAW).exp();

        let prev_beta_f = self.beta_f;
        self.beta_f += alpha_beta * (tm.beta - self.beta_f);
        let raw_dbeta = (self.beta_f - prev_beta_f) / dt;
        self.dbeta_f += alpha_deriv * (raw_dbeta - self.dbeta_f);
        self.yaw_f += alpha_yaw * (tm.yaw_rate - self.yaw_f);

        let spd_kmh = tm.speed_mps.max(0.0) * 3.6;
        let speed_gate = ((spd_kmh - cfg.min_speed_kmh) / SPEED_GATE_RAMP_KMH).clamp(0.0, 1.0);

        // 2. Continuous physical tire-slip envelope (0 = grip/straight, 1 = active slide).
        let raw_slide = ((self.beta_f.abs() - SLIDE_ENV_START_RAD) / SLIDE_ENV_SPAN_RAD)
            .clamp(0.0, 1.0)
            * speed_gate;
        let tau_slide = if raw_slide > self.slide_env {
            TAU_SLIDE_ATTACK
        } else {
            TAU_SLIDE_RELEASE
        };
        self.slide_env += (1.0 - (-dt / tau_slide).exp()) * (raw_slide - self.slide_env);

        // 3. Oversteer vs Understeer tire-slip balance (from Forza front/rear TireSlipAngle).
        // Transparent (1.0) when slip telemetry is zero or during oversteer/four-wheel drift;
        // attenuates false self-aligning pull when the front axle washes out in heavy understeer.
        let f_slip = if tm.front_slip.is_finite() {
            tm.front_slip.abs()
        } else {
            0.0
        };
        let r_slip = if tm.rear_slip.is_finite() {
            tm.rear_slip.abs()
        } else {
            0.0
        };
        let target_understeer_gate = if f_slip > UNDERSTEER_FRONT_MIN {
            let excess = (f_slip - r_slip - UNDERSTEER_SLIP_MARGIN).max(0.0);
            1.0 - (excess / UNDERSTEER_SLIP_SPAN).clamp(0.0, 1.0) * UNDERSTEER_MAX_ATTEN
        } else {
            1.0
        };
        let alpha_us = 1.0 - (-dt / TAU_UNDERSTEER).exp();
        self.understeer_f += alpha_us * (target_understeer_gate - self.understeer_f);

        // 3b. Drivetrain memory & Auto car adjust strength factor.
        // When Forza reports a known drivetrain, remember it so menus/brief gaps keep the
        // last car's adaptation. AWD strength follows the drift angle smoothly (slew-limited)
        // so the driven front axle never gets RWD-tuned countersteer at shallow angles.
        if drivetrain != Drivetrain::Unknown && drivetrain != self.last_drivetrain {
            self.last_drivetrain = drivetrain;
            self.awd_adapt = if drivetrain == Drivetrain::Awd {
                AUTO_CAR_AWD_FLOOR
            } else {
                1.0
            };
        }
        let effective_drivetrain = if drivetrain == Drivetrain::Unknown {
            self.last_drivetrain
        } else {
            drivetrain
        };
        let auto_factor = if cfg.auto_car_adjust() {
            match effective_drivetrain {
                Drivetrain::Fwd => AUTO_CAR_FWD_FACTOR,
                Drivetrain::Rwd | Drivetrain::Unknown => AUTO_CAR_RWD_FACTOR,
                Drivetrain::Awd => {
                    let angle_deg = self.beta_f.abs().to_degrees();
                    let t = ((angle_deg - AUTO_CAR_AWD_ANGLE_LO_DEG)
                        / (AUTO_CAR_AWD_ANGLE_HI_DEG - AUTO_CAR_AWD_ANGLE_LO_DEG))
                        .clamp(0.0, 1.0);
                    let share =
                        AUTO_CAR_AWD_FLOOR + (1.0 - AUTO_CAR_AWD_FLOOR) * t * t * (3.0 - 2.0 * t);
                    let step = AUTO_CAR_AWD_RATE_PER_S * dt;
                    self.awd_adapt += (share - self.awd_adapt).clamp(-step, step);
                    self.awd_adapt
                }
            }
        } else {
            self.awd_adapt = 1.0;
            1.0
        };
        let k_caster_eff = cfg.k_caster * auto_factor;

        // 4. Drift-gated stick shaping (1:1 linear straight-line; progressive expo mid-drift).
        let expo_eff = 1.0 + (cfg.steer_expo - 1.0) * self.slide_env;
        let stick_shaped = if stick == 0.0 || (expo_eff - 1.0).abs() < 1e-4 {
            stick
        } else {
            stick.signum() * stick.abs().powf(expo_eff)
        };

        let drift_blend = (self.beta_f.abs() / DRIFT_BLEND_RAD).clamp(0.0, 1.0);
        let straight_scale = (1.0 - cfg.speed_sens_k * (spd_kmh / SPEED_SENS_REF_KMH).min(1.0))
            .max(SPEED_SENS_FLOOR);
        let speed_scale = straight_scale + (1.0 - straight_scale) * drift_blend;
        let u_target_raw = stick_shaped * speed_scale;

        // 5. Road velocity-aligned caster target + yaw-rate stabilizer.
        let beta_pred = self.beta_f + cfg.lead_time_s * self.dbeta_f;
        let abs_beta_pred = beta_pred.abs();
        let beta_eff = if abs_beta_pred > BETA_DEADBAND {
            beta_pred.signum() * (abs_beta_pred - BETA_DEADBAND)
        } else {
            0.0
        };

        let brake_factor = (1.0 - cfg.brake_release * tm.brake.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let theta_caster = -k_caster_eff
            * speed_gate
            * brake_factor
            * self.understeer_f
            * (beta_eff / LOCK_ANGLE_RAD);
        let theta_yaw = -cfg.k_yaw * speed_gate * self.yaw_f * self.slide_env * self.understeer_f;
        let theta_road = (theta_caster + theta_yaw).clamp(-1.0, 1.0);

        // 6. Biomechanical variable hand impedance + pneumatic trail yield.
        // Zero road centering fight in straight/grip driving or when both FFB gains are 0.
        let ffb_presence = (k_caster_eff / 0.50)
            .clamp(0.0, 1.0)
            .max((cfg.k_yaw / 0.15).clamp(0.0, 1.0));
        let road_active = self
            .slide_env
            .max((beta_eff.abs() / ROAD_ACTIVE_SPAN_RAD).min(1.0))
            * speed_gate
            * self.understeer_f
            * ffb_presence;

        let oppose = if theta_road.abs() > 1e-4 {
            (-stick * theta_road.signum()).clamp(0.0, 1.0)
        } else {
            0.0
        };

        // CarX-style override ("Contra-esterço soberano"): as the slide builds, stick held
        // into the slide is released and the automatic countersteer no longer yields, so the
        // virtual wheel takes over. Outside a slide (slide_env == 0) nothing changes.
        let override_blend = if cfg.carx_override() {
            self.slide_env
        } else {
            0.0
        };
        let u_target = u_target_raw * (1.0 - override_blend * oppose);

        let grip_t = ((cfg.k_hand - K_HAND_MIN) / (K_HAND_MAX - K_HAND_MIN)).clamp(0.0, 1.0);
        // Hardware-fast x^1.5 curve (oppose * sqrt(oppose)) avoids libm powf on hot path.
        let oppose_curve = oppose * oppose.sqrt();
        let trail_yield_raw = (1.0 - (0.65 + 0.35 * grip_t) * oppose_curve).clamp(0.0, 1.0);
        let trail_yield = 1.0 - (1.0 - trail_yield_raw) * (1.0 - override_blend);

        let theta_eq = if u_target * theta_road > 0.0 {
            // Driver steering WITH countersteer assists additively against the lock stop.
            (u_target + theta_road * road_active).clamp(-1.5, 1.5)
        } else {
            // Hands off (u = 0): relaxed palm lets front wheels align to theta_road.
            // Actively opposing: firm hand impedance + pneumatic trail softening yield cleanly.
            let k_road = K_ROAD_BASE * road_active * trail_yield;
            let u_abs = u_target.abs();
            let u_curve = u_abs * (0.85 + 0.15 * u_abs);
            let hand_engage = (1.0 - road_active).max(u_curve);
            let k_hand_eff = K_HAND_PALM + (cfg.k_hand - K_HAND_PALM) * hand_engage;
            ((k_hand_eff * u_target + k_road * theta_road) / (k_hand_eff + k_road)).clamp(-1.0, 1.0)
        };

        // 7. 2nd-order EPS steering rack integration (multi-rate consistent symplectic Euler).
        let j_eff = INERTIA_STRAIGHT + (cfg.inertia - INERTIA_STRAIGHT) * self.slide_env;
        let inv_j = 1.0 / j_eff;
        let c_lin = 2.0 * ZETA_CRITICAL * (j_eff * K_COLUMN).sqrt();
        // Turbulent hydraulic orifice damping acts on passive unwind when driver relaxes grip.
        let c_hyd_eff = cfg.c_damp * self.slide_env * (1.0 - 0.92 * stick.abs());

        let steps: u32 = if dt > SUBSTEP_4_DT_THRESHOLD {
            4
        } else if dt > SUBSTEP_2_DT_THRESHOLD {
            2
        } else {
            1
        };
        let sub_dt = dt / (steps as f32);

        for _ in 0..steps {
            let tau_hyd = c_hyd_eff * self.omega.abs() * self.omega;
            let alpha = (K_COLUMN * (theta_eq - self.theta) - c_lin * self.omega - tau_hyd) * inv_j;
            self.omega += alpha * sub_dt;
            self.theta += self.omega * sub_dt;

            // Physical end-stop with zero velocity wind-up.
            if self.theta > 1.0 {
                self.theta = 1.0;
                if self.omega > 0.0 {
                    self.omega = 0.0;
                }
            } else if self.theta < -1.0 {
                self.theta = -1.0;
                if self.omega < 0.0 {
                    self.omega = 0.0;
                }
            }
        }

        // Cold NaN/Inf recovery guard.
        if !self.theta.is_finite() || !self.omega.is_finite() {
            self.recover_non_finite();
            return (0.0, FfbTelemetry::default());
        }

        // Diagnostic torques scaled cleanly for UI force meters & CSV traces.
        let tau_caster = K_COLUMN * theta_caster * road_active * trail_yield;
        let tau_yaw = K_COLUMN * theta_yaw * trail_yield;
        let tau_driver = K_COLUMN * (u_target - self.theta);

        let diag = FfbTelemetry {
            theta: self.theta,
            omega: self.omega,
            tau_driver,
            tau_caster,
            tau_yaw,
            beta_pred,
            speed_gate,
        };
        (self.theta, diag)
    }
}
