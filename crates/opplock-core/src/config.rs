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
    STEER_EXPO_MIN, TRIGGER_HAPTICS_STRENGTH_DEFAULT, TRIGGER_HAPTICS_STRENGTH_MAX,
    TRIGGER_HAPTICS_STRENGTH_MIN, UI_SCALE_DEFAULT, UI_SCALE_MAX, UI_SCALE_MIN,
    WHEEL_WEIGHT_DEFAULT, WHEEL_WEIGHT_MAX, WHEEL_WEIGHT_MIN, YAW_DAMPING_DEFAULT, YAW_DAMPING_MAX,
    YAW_DAMPING_MIN,
};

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

/// Desktop UI color theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ThemeMode {
    #[default]
    Dark = 0,
    Light = 1,
}

/// User-facing Virtual FFB Wheel tuning parameters (cold representation).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FfbTuning {
    /// Self-aligning caster torque strength (`0..=100%`).
    pub self_align: f32,
    /// Yaw gyro damping strength (`0..=100%`).
    pub yaw_damping: f32,
    /// Virtual wheel rotational inertia (`0..=100%`).
    pub wheel_weight: f32,
    /// Driver hand spring stiffness (`0..=100%`).
    pub driver_grip: f32,
    /// Minimum speed below which FFB torques fade to zero (`0..=120 km/h`).
    pub min_speed: f32,
    /// UDP latency lead compensation (`0..=120 ms`).
    pub lead_time_ms: f32,
    /// Caster torque suppression under heavy braking (`0..=100%`).
    pub brake_release: f32,
    /// Stick expo curve (`1.0..=2.5`, `1.0` = linear).
    pub steer_expo: f32,
    /// Straight-line speed sensitivity attenuation (`0..=100%`).
    pub speed_sens: f32,
    /// Forza inner steering deadzone compensation (`0..=25%`).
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
}

/// Named Virtual FFB preset saved in `AppConfig`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub tuning: FfbTuning,
}

/// Built-in default presets for common Horizon driving styles.
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "Balanced".to_string(),
            tuning: FfbTuning::default(),
        },
        Preset {
            name: "Drift Smooth".to_string(),
            tuning: FfbTuning {
                self_align: 76.0,
                yaw_damping: 74.0,
                wheel_weight: 55.0,
                driver_grip: 78.0,
                min_speed: 10.0,
                lead_time_ms: 60.0,
                brake_release: 45.0,
                steer_expo: 1.40,
                speed_sens: 0.0,
                game_dz: 24.0,
            },
        },
        Preset {
            name: "Drift Snappy".to_string(),
            tuning: FfbTuning {
                self_align: 82.0,
                yaw_damping: 60.0,
                wheel_weight: 22.0,
                driver_grip: 88.0,
                min_speed: 10.0,
                lead_time_ms: 60.0,
                brake_release: 50.0,
                steer_expo: 1.20,
                speed_sens: 0.0,
                game_dz: 24.0,
            },
        },
        Preset {
            name: "Grip / Touge".to_string(),
            tuning: FfbTuning {
                self_align: 48.0,
                yaw_damping: 72.0,
                wheel_weight: 30.0,
                driver_grip: 92.0,
                min_speed: 20.0,
                lead_time_ms: 45.0,
                brake_release: 60.0,
                steer_expo: 1.25,
                speed_sens: 20.0,
                game_dz: 24.0,
            },
        },
    ]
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
            width: 540.0,
            height: 760.0,
        }
    }
}

impl WindowGeometry {
    /// Clamps window dimensions to sensible on-screen limits.
    pub fn sanitize(&mut self) {
        self.width = clamp_or_default(self.width, 400.0, 3840.0, 540.0);
        self.height = clamp_or_default(self.height, 480.0, 2160.0, 760.0);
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub enabled: bool,
    pub udp_port: u16,
    pub control_hz: u16,
    pub pacing_mode: PacingMode,
    pub rumble: bool,
    pub rumble_strength: f32,
    pub trigger_haptics: bool,
    pub trigger_haptics_strength: f32,
    pub auto_hide: bool,
    pub input_backend: InputBackend,
    pub shared_pad_policy: SharedPadPolicy,
    pub passthrough_mask: u16,
    pub tuning: FfbTuning,
    pub drivetrain_overrides_enabled: bool,
    pub rwd_override: Option<FfbTuning>,
    pub awd_override: Option<FfbTuning>,
    pub fwd_override: Option<FfbTuning>,
    pub presets: Vec<Preset>,
    pub active_preset: String,
    pub hidhide_allowlist: Vec<String>,
    pub theme: ThemeMode,
    pub ui_scale: f32,
    pub language: String,
    pub debug_csv: bool,
    pub odometer_m: f64,
    pub window: WindowGeometry,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            udp_port: DEFAULT_UDP_PORT,
            control_hz: DEFAULT_CONTROL_HZ,
            pacing_mode: PacingMode::Ultra,
            rumble: true,
            rumble_strength: RUMBLE_STRENGTH_DEFAULT,
            trigger_haptics: true,
            trigger_haptics_strength: TRIGGER_HAPTICS_STRENGTH_DEFAULT,
            auto_hide: true,
            input_backend: InputBackend::XInput,
            shared_pad_policy: SharedPadPolicy::SteerOnly,
            passthrough_mask: DEFAULT_PASSTHROUGH_MASK,
            tuning: FfbTuning::default(),
            drivetrain_overrides_enabled: false,
            rwd_override: None,
            awd_override: None,
            fwd_override: None,
            presets: builtin_presets(),
            active_preset: "Balanced".to_string(),
            hidhide_allowlist: Vec::new(),
            theme: ThemeMode::Dark,
            ui_scale: UI_SCALE_DEFAULT,
            language: "en".to_string(),
            debug_csv: false,
            odometer_m: 0.0,
            window: WindowGeometry::default(),
        }
    }
}

impl AppConfig {
    /// Clamps and repairs all fields after deserialization or user edits.
    pub fn sanitize(&mut self) {
        self.udp_port = self.udp_port.clamp(MIN_UDP_PORT, MAX_UDP_PORT);
        self.control_hz = snap_control_hz(self.control_hz);
        self.rumble_strength = clamp_or_default(
            self.rumble_strength,
            RUMBLE_STRENGTH_MIN,
            RUMBLE_STRENGTH_MAX,
            RUMBLE_STRENGTH_DEFAULT,
        );
        self.trigger_haptics_strength = clamp_or_default(
            self.trigger_haptics_strength,
            TRIGGER_HAPTICS_STRENGTH_MIN,
            TRIGGER_HAPTICS_STRENGTH_MAX,
            TRIGGER_HAPTICS_STRENGTH_DEFAULT,
        );
        self.ui_scale =
            clamp_or_default(self.ui_scale, UI_SCALE_MIN, UI_SCALE_MAX, UI_SCALE_DEFAULT);
        self.tuning.sanitize();
        if let Some(t) = &mut self.rwd_override {
            t.sanitize();
        }
        if let Some(t) = &mut self.awd_override {
            t.sanitize();
        }
        if let Some(t) = &mut self.fwd_override {
            t.sanitize();
        }
        for preset in &mut self.presets {
            preset.tuning.sanitize();
        }
        if self.presets.is_empty() {
            self.presets = builtin_presets();
        }
        if !self.odometer_m.is_finite() || self.odometer_m < 0.0 {
            self.odometer_m = 0.0;
        }
        if self.language.is_empty() {
            self.language = "en".to_string();
        }
        self.window.sanitize();
    }

    /// Resolves the active [`FfbTuning`] for the given drivetrain (applying overrides if enabled).
    pub fn effective_tuning(&self, drivetrain: Drivetrain) -> FfbTuning {
        if self.drivetrain_overrides_enabled {
            let override_tuning = match drivetrain {
                Drivetrain::Rwd => self.rwd_override,
                Drivetrain::Awd => self.awd_override,
                Drivetrain::Fwd => self.fwd_override,
                Drivetrain::Unknown => None,
            };
            if let Some(t) = override_tuning {
                return t;
            }
        }
        self.tuning
    }

    /// Applies a named preset into `self.tuning` if found. Returns `true` when applied.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        if let Some(preset) = self.presets.iter().find(|p| p.name == name) {
            self.tuning = preset.tuning;
            self.tuning.sanitize();
            self.active_preset = preset.name.clone();
            true
        } else {
            false
        }
    }

    /// Saves the current `self.tuning` under `name`, updating an existing preset or adding a new one.
    pub fn save_preset(&mut self, name: impl Into<String>) {
        let name = name.into();
        let mut tuning = self.tuning;
        tuning.sanitize();
        if let Some(existing) = self.presets.iter_mut().find(|p| p.name == name) {
            existing.tuning = tuning;
        } else {
            self.presets.push(Preset {
                name: name.clone(),
                tuning,
            });
        }
        self.active_preset = name;
    }

    /// Compiles this cold configuration into a cache-line-aligned [`ActiveConfig`] snapshot.
    pub fn to_active_config(
        &self,
        drivetrain: Drivetrain,
        physical_pad_cloaked: bool,
    ) -> ActiveConfig {
        let tuning = self.effective_tuning(drivetrain);
        ActiveConfig::from_tuning(
            tuning,
            self.enabled,
            self.rumble,
            self.rumble_strength,
            self.shared_pad_policy,
            self.passthrough_mask,
            physical_pad_cloaked,
        )
        .with_trigger_haptics(self.trigger_haptics, self.trigger_haptics_strength)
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
            trigger_haptics_scale: TRIGGER_HAPTICS_STRENGTH_DEFAULT * 0.01,
            passthrough_mask,
            shared_pad_policy,
            enabled,
            rumble_enabled,
            trigger_haptics_enabled: true,
            physical_pad_cloaked,
        }
    }

    /// Configures telemetry-driven trigger haptics on this [`ActiveConfig`] snapshot.
    #[must_use]
    pub fn with_trigger_haptics(mut self, enabled: bool, strength_pct: f32) -> Self {
        let clamped = clamp_or_default(
            strength_pct,
            TRIGGER_HAPTICS_STRENGTH_MIN,
            TRIGGER_HAPTICS_STRENGTH_MAX,
            TRIGGER_HAPTICS_STRENGTH_DEFAULT,
        );
        self.trigger_haptics_enabled = enabled;
        self.trigger_haptics_scale = if enabled { clamped * 0.01 } else { 0.0 };
        self
    }
}
