//! Hot/cold configuration split: 64-byte cache-line-aligned `ActiveConfig` for the
//! real-time control loop, and serde-backed `AppConfig` for persistence and UI state.

use core::mem::{align_of, size_of};
use serde::{Deserialize, Serialize};

use crate::cars::Drivetrain;
use crate::constants::{
    BRAKE_RELEASE_DEFAULT, BRAKE_RELEASE_MAX, BRAKE_RELEASE_MIN, C_HYD_MAX, C_HYD_MIN,
    CONTROL_HZ_STEPS, DEFAULT_CONTROL_HZ, DEFAULT_PASSTHROUGH_MASK, DEFAULT_UDP_PORT,
    DRIVER_GRIP_DEFAULT, DRIVER_GRIP_MAX, DRIVER_GRIP_MIN, GAME_DZ_DEFAULT, GAME_DZ_MAX,
    GAME_DZ_MIN, INERTIA_MAX, INERTIA_MIN, K_CASTER_MAX, K_CASTER_MIN, K_HAND_MAX, K_HAND_MIN,
    K_YAW_MAX, K_YAW_MIN, LEAD_TIME_MS_DEFAULT, LEAD_TIME_MS_MAX, LEAD_TIME_MS_MIN, MAX_UDP_PORT,
    MIN_SPEED_DEFAULT, MIN_SPEED_MAX, MIN_SPEED_MIN, MIN_UDP_PORT, RUMBLE_STRENGTH_DEFAULT,
    RUMBLE_STRENGTH_MAX, RUMBLE_STRENGTH_MIN, SELF_ALIGN_DEFAULT, SELF_ALIGN_MAX, SELF_ALIGN_MIN,
    SPEED_SENS_DEFAULT, SPEED_SENS_MAX, SPEED_SENS_MIN, STEER_EXPO_DEFAULT, STEER_EXPO_MAX,
    STEER_EXPO_MIN, UI_SCALE_DEFAULT, WHEEL_WEIGHT_DEFAULT, WHEEL_WEIGHT_MAX, WHEEL_WEIGHT_MIN,
    YAW_DAMPING_DEFAULT, YAW_DAMPING_MAX, YAW_DAMPING_MIN,
};

/// Bit flag in [`ActiveConfig::assist_flags`]: adapt assist strength to the detected drivetrain.
pub const ASSIST_FLAG_AUTO_CAR_ADJUST: u8 = 0x01;
/// Bit flag in [`ActiveConfig::assist_flags`]: in a slide the automatic countersteer takes over.
pub const ASSIST_FLAG_CARX_OVERRIDE: u8 = 0x02;

/// Live-configurable timer pacing precision for the real-time Control thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum PacingMode {
    /// Kernel high-resolution waitable timer only (`0 us` spin tail).
    Eco = 0,
    /// Low CPU usage with sub-200 us jitter (`150 us` spin tail).
    Balanced = 1,
    /// Ultra-low jitter (`500 us` spin tail, default).
    #[default]
    Ultra = 2,
}

impl PacingMode {
    /// Spin-tail duration in nanoseconds.
    pub const fn spin_margin_ns(self) -> u64 {
        match self {
            Self::Eco => 0,
            Self::Balanced => 150_000,
            Self::Ultra => 500_000,
        }
    }

    /// Human-readable short name.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Eco => "Eco",
            Self::Balanced => "Balanced",
            Self::Ultra => "Ultra",
        }
    }
}

/// Button routing policy when `HidHide` is inactive and both physical and virtual pads
/// are simultaneously visible to the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SharedPadPolicy {
    /// Virtual pad outputs steering only; physical pad handles all buttons natively (zero conflict).
    #[default]
    SteerOnly = 0,
    /// Forward buttons in `passthrough_mask`, suppressing them while another physical button is held.
    ForwardSelected = 1,
    /// Always forward buttons in `passthrough_mask` while actively driving.
    ForwardUnconditional = 2,
}

/// Physical controller reading backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum InputBackend {
    /// Native Windows `XInput` API.
    #[default]
    XInput = 0,
    /// Native HID (`hidapi`) reader (Xbox HID, `DualShock` 4, `DualSense`).
    Hid = 1,
}

/// Desktop UI color theme preference (kept for the future white theme; fixed to Dark for now).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ThemeMode {
    #[default]
    Dark = 0,
    Light = 1,
}

/// User-facing Virtual FFB Wheel tuning parameters (cold representation).
///
/// Only five fields are exposed in the minimalist UI (`self_align`, `yaw_damping`,
/// `steer_expo`, `driver_grip`, `min_speed`); the remaining dynamics are fixed internally
/// to their tuned defaults by [`AppConfig::sanitize`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FfbTuning {
    /// Assist strength: self-aligning caster torque strength (`0..=100%`).
    pub self_align: f32,
    /// Self-centering: yaw gyro damping strength (`0..=100%`).
    pub yaw_damping: f32,
    /// Virtual wheel rotational inertia (`0..=100%`, fixed internally).
    pub wheel_weight: f32,
    /// Steering response: driver hand spring stiffness (`0..=100%`).
    pub driver_grip: f32,
    /// Minimum speed below which FFB torques fade to zero (`0..=120 km/h`).
    pub min_speed: f32,
    /// UDP latency lead compensation (`0..=120 ms`, fixed internally).
    pub lead_time_ms: f32,
    /// Caster torque suppression under heavy braking (`0..=100%`, fixed internally).
    pub brake_release: f32,
    /// Steering curve: stick expo curve (`1.0..=2.5`, `1.0` = linear).
    pub steer_expo: f32,
    /// Straight-line speed sensitivity attenuation (`0..=100%`, fixed internally).
    pub speed_sens: f32,
    /// Forza inner steering deadzone compensation (`0..=25%`, fixed internally).
    pub game_dz: f32,
}

impl Default for FfbTuning {
    fn default() -> Self {
        Self {
            self_align: SELF_ALIGN_DEFAULT,
            yaw_damping: YAW_DAMPING_DEFAULT,
            wheel_weight: WHEEL_WEIGHT_DEFAULT,
            driver_grip: DRIVER_GRIP_DEFAULT,
            min_speed: MIN_SPEED_DEFAULT,
            lead_time_ms: LEAD_TIME_MS_DEFAULT,
            brake_release: BRAKE_RELEASE_DEFAULT,
            steer_expo: STEER_EXPO_DEFAULT,
            speed_sens: SPEED_SENS_DEFAULT,
            game_dz: GAME_DZ_DEFAULT,
        }
    }
}

#[inline]
fn clamp_or_default(v: f32, min: f32, max: f32, default: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        default
    }
}

impl FfbTuning {
    /// Clamps every tuning field to its valid range, replacing non-finite values with defaults.
    pub fn sanitize(&mut self) {
        self.self_align = clamp_or_default(
            self.self_align,
            SELF_ALIGN_MIN,
            SELF_ALIGN_MAX,
            SELF_ALIGN_DEFAULT,
        );
        self.yaw_damping = clamp_or_default(
            self.yaw_damping,
            YAW_DAMPING_MIN,
            YAW_DAMPING_MAX,
            YAW_DAMPING_DEFAULT,
        );
        self.wheel_weight = clamp_or_default(
            self.wheel_weight,
            WHEEL_WEIGHT_MIN,
            WHEEL_WEIGHT_MAX,
            WHEEL_WEIGHT_DEFAULT,
        );
        self.driver_grip = clamp_or_default(
            self.driver_grip,
            DRIVER_GRIP_MIN,
            DRIVER_GRIP_MAX,
            DRIVER_GRIP_DEFAULT,
        );
        self.min_speed = clamp_or_default(
            self.min_speed,
            MIN_SPEED_MIN,
            MIN_SPEED_MAX,
            MIN_SPEED_DEFAULT,
        );
        self.lead_time_ms = clamp_or_default(
            self.lead_time_ms,
            LEAD_TIME_MS_MIN,
            LEAD_TIME_MS_MAX,
            LEAD_TIME_MS_DEFAULT,
        );
        self.brake_release = clamp_or_default(
            self.brake_release,
            BRAKE_RELEASE_MIN,
            BRAKE_RELEASE_MAX,
            BRAKE_RELEASE_DEFAULT,
        );
        self.steer_expo = clamp_or_default(
            self.steer_expo,
            STEER_EXPO_MIN,
            STEER_EXPO_MAX,
            STEER_EXPO_DEFAULT,
        );
        self.speed_sens = clamp_or_default(
            self.speed_sens,
            SPEED_SENS_MIN,
            SPEED_SENS_MAX,
            SPEED_SENS_DEFAULT,
        );
        self.game_dz = clamp_or_default(self.game_dz, GAME_DZ_MIN, GAME_DZ_MAX, GAME_DZ_DEFAULT);
    }

    /// Forces the advanced dynamics that are no longer user-configurable to their tuned defaults.
    pub fn lock_hidden_defaults(&mut self) {
        self.wheel_weight = WHEEL_WEIGHT_DEFAULT;
        self.lead_time_ms = LEAD_TIME_MS_DEFAULT;
        self.brake_release = BRAKE_RELEASE_DEFAULT;
        self.speed_sens = SPEED_SENS_DEFAULT;
        self.game_dz = GAME_DZ_DEFAULT;
    }
}

/// Remembered desktop window position and size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowGeometry {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 460.0,
            height: 560.0,
        }
    }
}

impl WindowGeometry {
    /// Clamps window dimensions to sensible on-screen limits.
    pub fn sanitize(&mut self) {
        self.width = clamp_or_default(self.width, 400.0, 3840.0, 460.0);
        self.height = clamp_or_default(self.height, 480.0, 2160.0, 560.0);
        if self.x.is_some_and(|v| !v.is_finite()) {
            self.x = None;
        }
        if self.y.is_some_and(|v| !v.is_finite()) {
            self.y = None;
        }
    }
}

/// Snaps an arbitrary control loop rate to the nearest supported [`CONTROL_HZ_STEPS`] entry.
pub const fn snap_control_hz(hz: u16) -> u16 {
    let mut best = CONTROL_HZ_STEPS[0];
    let mut best_diff = hz.abs_diff(best);
    let mut i = 1;
    while i < CONTROL_HZ_STEPS.len() {
        let candidate = CONTROL_HZ_STEPS[i];
        let diff = hz.abs_diff(candidate);
        if diff < best_diff {
            best = candidate;
            best_diff = diff;
        }
        i += 1;
    }
    best
}

/// Cold application configuration persisted to `%APPDATA%\OppLock\settings.json`.
///
/// The minimalist UI exposes only:
/// - `enabled` (master assist switch)
/// - `tuning` (`self_align`, `yaw_damping`, `steer_expo`, `driver_grip`, `min_speed`)
/// - `auto_car_adjust` (drivetrain-adaptive assist strength)
/// - `carx_override` (countersteer takes over in a slide)
/// - `udp_port` (Settings → Telemetry)
/// - `rumble` / `rumble_strength` (Settings → Vibration)
///
/// Older `settings.json` files remain compatible: unknown keys are ignored and only the
/// recognized fields are migrated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub enabled: bool,
    pub udp_port: u16,
    pub rumble: bool,
    pub rumble_strength: f32,
    pub auto_car_adjust: bool,
    pub carx_override: bool,
    pub tuning: FfbTuning,
    pub odometer_m: f64,
    pub window: WindowGeometry,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            udp_port: DEFAULT_UDP_PORT,
            rumble: true,
            rumble_strength: RUMBLE_STRENGTH_DEFAULT,
            auto_car_adjust: true,
            carx_override: false,
            tuning: FfbTuning::default(),
            odometer_m: 0.0,
            window: WindowGeometry::default(),
        }
    }
}

impl AppConfig {
    /// Clamps and repairs all fields after deserialization or user edits.
    pub fn sanitize(&mut self) {
        self.udp_port = self.udp_port.clamp(MIN_UDP_PORT, MAX_UDP_PORT);
        self.rumble_strength = clamp_or_default(
            self.rumble_strength,
            RUMBLE_STRENGTH_MIN,
            RUMBLE_STRENGTH_MAX,
            RUMBLE_STRENGTH_DEFAULT,
        );
        self.tuning.sanitize();
        self.tuning.lock_hidden_defaults();
        if !self.odometer_m.is_finite() || self.odometer_m < 0.0 {
            self.odometer_m = 0.0;
        }
        self.window.sanitize();
    }

    /// Compiles this cold configuration into a cache-line-aligned [`ActiveConfig`] snapshot.
    ///
    /// Trigger haptics, input backend, auto-hide, loop pacing, and shared-pad policy are
    /// fixed to `OppLock`'s tuned defaults and are not user-configurable.
    pub fn to_active_config(&self, physical_pad_cloaked: bool) -> ActiveConfig {
        ActiveConfig::from_tuning(
            self.tuning,
            self.enabled,
            self.rumble,
            self.rumble_strength,
            SharedPadPolicy::SteerOnly,
            DEFAULT_PASSTHROUGH_MASK,
            physical_pad_cloaked,
        )
        .with_assist_modes(self.auto_car_adjust, self.carx_override)
        .with_trigger_haptics(false, 0.0)
    }
}

/// Hot, precomputed, single-cache-line (`64 B`, `align(64)`) configuration snapshot consumed
/// by the real-time Control thread with zero divisions or conversions per tick.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C, align(64))]
pub struct ActiveConfig {
    /// Drift-regime EPS steering column inertia `J_drift` (`0.0020..=0.0120`).
    pub inertia: f32,
    /// Precomputed reciprocal `1.0 / J_drift`.
    pub inv_inertia: f32,
    /// Firm biomechanical hand impedance `K_firm` (`16.0..=48.0`).
    pub k_hand: f32,
    /// Hydraulic rack orifice viscosity `c_hyd` (`0.015..=0.165`) for passive unwind damping.
    pub c_damp: f32,
    /// Road velocity-alignment caster gain (`0.0..=1.30`).
    pub k_caster: f32,
    /// Yaw-rate stabilization gain (`0.0..=0.55`).
    pub k_yaw: f32,
    /// UDP latency lead time in seconds (`0.0..=0.12`).
    pub lead_time_s: f32,
    /// Caster release factor under heavy braking (`0.0..=1.0`).
    pub brake_release: f32,
    /// Drift-gated stick expo exponent (`1.0..=2.5`).
    pub steer_expo: f32,
    /// Straight-line speed sensitivity fraction (`0.0..=1.0`).
    pub speed_sens_k: f32,
    /// Minimum speed gate threshold in km/h (`0.0..=120.0`).
    pub min_speed_kmh: f32,
    /// Forza inner steering deadzone fraction (`0.0..=0.25`).
    pub game_dz_frac: f32,
    /// Scaled rumble multiplier (`0.0..=1.0`; `0.0` when `rumble_enabled == false`).
    pub rumble_scale: f32,
    /// Scaled trigger haptics multiplier (`0.0..=1.0`; `0.0` when `trigger_haptics_enabled == false`).
    pub trigger_haptics_scale: f32,
    /// Button mask eligible for forwarding when uncloaked (`SharedPadPolicy`).
    pub passthrough_mask: u16,
    /// Button policy when both physical and virtual pads are visible to the game.
    pub shared_pad_policy: SharedPadPolicy,
    /// Master enable switch.
    pub enabled: bool,
    /// Whether rumble passthrough is enabled.
    pub rumble_enabled: bool,
    /// Whether telemetry-driven trigger haptics (Impulse / Adaptive Triggers) are enabled.
    pub trigger_haptics_enabled: bool,
    /// Whether `HidHide` is actively cloaking the physical pad (full controller passthrough).
    pub physical_pad_cloaked: bool,
    /// Bit flags (`ASSIST_FLAG_AUTO_CAR_ADJUST`, `ASSIST_FLAG_CARX_OVERRIDE`).
    pub assist_flags: u8,
}

const _: () = {
    assert!(size_of::<ActiveConfig>() == 64);
    assert!(align_of::<ActiveConfig>() == 64);
};

impl Default for ActiveConfig {
    fn default() -> Self {
        Self::from_tuning(
            FfbTuning::default(),
            true,
            true,
            RUMBLE_STRENGTH_DEFAULT,
            SharedPadPolicy::SteerOnly,
            DEFAULT_PASSTHROUGH_MASK,
            false,
        )
    }
}

impl ActiveConfig {
    /// Precomputes all physical coefficients from user-facing tuning parameters.
    pub fn from_tuning(
        mut tuning: FfbTuning,
        enabled: bool,
        rumble_enabled: bool,
        rumble_strength_pct: f32,
        shared_pad_policy: SharedPadPolicy,
        passthrough_mask: u16,
        physical_pad_cloaked: bool,
    ) -> Self {
        tuning.sanitize();

        let weight_t = tuning.wheel_weight * 0.01;
        let grip_t = tuning.driver_grip * 0.01;
        let align_t = tuning.self_align * 0.01;
        let yaw_t = tuning.yaw_damping * 0.01;

        let inertia = INERTIA_MIN + weight_t * (INERTIA_MAX - INERTIA_MIN);
        let inv_inertia = 1.0 / inertia;
        let k_hand = K_HAND_MIN + grip_t * (K_HAND_MAX - K_HAND_MIN);
        let c_damp = C_HYD_MIN + weight_t * (C_HYD_MAX - C_HYD_MIN);
        let k_caster = K_CASTER_MIN + align_t * (K_CASTER_MAX - K_CASTER_MIN);
        let k_yaw = K_YAW_MIN + yaw_t * (K_YAW_MAX - K_YAW_MIN);

        let rumble_clamped = clamp_or_default(
            rumble_strength_pct,
            RUMBLE_STRENGTH_MIN,
            RUMBLE_STRENGTH_MAX,
            RUMBLE_STRENGTH_DEFAULT,
        );
        let rumble_scale = if rumble_enabled {
            rumble_clamped * 0.01
        } else {
            0.0
        };

        Self {
            inertia,
            inv_inertia,
            k_hand,
            c_damp,
            k_caster,
            k_yaw,
            lead_time_s: tuning.lead_time_ms * 0.001,
            brake_release: tuning.brake_release * 0.01,
            steer_expo: tuning.steer_expo,
            speed_sens_k: tuning.speed_sens * 0.01,
            min_speed_kmh: tuning.min_speed,
            game_dz_frac: tuning.game_dz * 0.01,
            rumble_scale,
            trigger_haptics_scale: 0.0,
            passthrough_mask,
            shared_pad_policy,
            enabled,
            rumble_enabled,
            trigger_haptics_enabled: false,
            physical_pad_cloaked,
            assist_flags: 0,
        }
    }

    /// Configures telemetry-driven trigger haptics on this [`ActiveConfig`] snapshot.
    #[must_use]
    pub fn with_trigger_haptics(mut self, enabled: bool, strength_pct: f32) -> Self {
        let clamped = clamp_or_default(
            strength_pct,
            crate::constants::TRIGGER_HAPTICS_STRENGTH_MIN,
            crate::constants::TRIGGER_HAPTICS_STRENGTH_MAX,
            crate::constants::TRIGGER_HAPTICS_STRENGTH_DEFAULT,
        );
        self.trigger_haptics_enabled = enabled;
        self.trigger_haptics_scale = if enabled { clamped * 0.01 } else { 0.0 };
        self
    }

    /// Enables or disables the minimalist assist modes carried in `assist_flags`.
    #[must_use]
    pub const fn with_assist_modes(mut self, auto_car_adjust: bool, carx_override: bool) -> Self {
        let mut flags =
            self.assist_flags & !(ASSIST_FLAG_AUTO_CAR_ADJUST | ASSIST_FLAG_CARX_OVERRIDE);
        if auto_car_adjust {
            flags |= ASSIST_FLAG_AUTO_CAR_ADJUST;
        }
        if carx_override {
            flags |= ASSIST_FLAG_CARX_OVERRIDE;
        }
        self.assist_flags = flags;
        self
    }

    /// Returns `true` when drivetrain-adaptive assist strength is enabled.
    #[inline]
    pub const fn auto_car_adjust(&self) -> bool {
        (self.assist_flags & ASSIST_FLAG_AUTO_CAR_ADJUST) != 0
    }

    /// Returns `true` when the automatic countersteer takes over during a slide.
    #[inline]
    pub const fn carx_override(&self) -> bool {
        (self.assist_flags & ASSIST_FLAG_CARX_OVERRIDE) != 0
    }
}

/// The default timer pacing mode used internally (not user-configurable).
pub const FIXED_PACING_MODE: PacingMode = PacingMode::Ultra;
/// The default control loop rate used internally (not user-configurable).
pub const FIXED_CONTROL_HZ: u16 = DEFAULT_CONTROL_HZ;
/// The fixed UI scale used by the minimalist desktop interface.
pub const FIXED_UI_SCALE: f32 = UI_SCALE_DEFAULT;

/// Returns the drivetrain label for status displays (kept for compatibility).
pub const fn drivetrain_label(drivetrain: Drivetrain) -> &'static str {
    drivetrain.as_str()
}
