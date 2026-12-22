//! Hot/cold configuration split: 64-byte cache-line-aligned `ActiveConfig` for the
//! real-time control loop, and serde-backed `AppConfig` for persistence and UI state.

use core::mem::{align_of, size_of};
use serde::{Deserialize, Serialize};

use crate::cars::{CarKind, Drivetrain};
use crate::constants::{
    AUTO_CAR_AWD_SHOWN, AUTO_CAR_FD_SHOWN, AUTO_CAR_FWD_SHOWN, AUTO_CAR_ROOM, AUTO_CAR_RWD_SHOWN,
    CONTROL_HZ_STEPS, COUNTER_GAIN_DEFAULT, COUNTER_GAIN_MAX, COUNTER_GAIN_MIN, DEFAULT_CONTROL_HZ,
    DEFAULT_PASSTHROUGH_MASK, DEFAULT_UDP_PORT, GAME_DZ_FIXED_FRAC, GYRO_DEFAULT, GYRO_MAX,
    GYRO_MIN, MAX_UDP_PORT, MIN_SPEED_DEFAULT, MIN_SPEED_MAX, MIN_SPEED_MIN, MIN_UDP_PORT,
    REACTION_DEFAULT, REACTION_MAX, REACTION_MIN, RUMBLE_STRENGTH_DEFAULT, RUMBLE_STRENGTH_MAX,
    RUMBLE_STRENGTH_MIN, STEER_CURVE_DEFAULT, STEER_CURVE_MAX, STEER_CURVE_MIN,
    TRIGGER_HAPTICS_STRENGTH_DEFAULT, TRIGGER_HAPTICS_STRENGTH_MAX, TRIGGER_HAPTICS_STRENGTH_MIN,
    UI_SCALE_DEFAULT,
};

/// Bit flag in [`ActiveConfig::assist_flags`]: adapt assist strength to the detected car kind.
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

/// User-facing drift assist tuning parameters (same ranges/defaults as the FH5 assist).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FfbTuning {
    /// Assist strength raw gain (`0..=120`, displayed as `0..=100%`).
    pub counter_gain: f32,
    /// Alignment / yaw gyro damping (`0..=1.5`, displayed as `0..=100%`).
    pub gyro: f32,
    /// Steering curve applied only while sliding (`0.2..=4.0`, `1.0` = linear).
    pub steer_curve: f32,
    /// Steering response / input smoothing (`0..=1.0`, displayed as `0..=100%`).
    pub reaction: f32,
    /// Minimum speed below which the assist fades to zero (`0..=100 km/h`).
    pub min_speed: f32,
}

impl Default for FfbTuning {
    fn default() -> Self {
        Self {
            counter_gain: COUNTER_GAIN_DEFAULT,
            gyro: GYRO_DEFAULT,
            steer_curve: STEER_CURVE_DEFAULT,
            reaction: REACTION_DEFAULT,
            min_speed: MIN_SPEED_DEFAULT,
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
        self.counter_gain = clamp_or_default(
            self.counter_gain,
            COUNTER_GAIN_MIN,
            COUNTER_GAIN_MAX,
            COUNTER_GAIN_DEFAULT,
        );
        self.gyro = clamp_or_default(self.gyro, GYRO_MIN, GYRO_MAX, GYRO_DEFAULT);
        self.steer_curve = clamp_or_default(
            self.steer_curve,
            STEER_CURVE_MIN,
            STEER_CURVE_MAX,
            STEER_CURVE_DEFAULT,
        );
        self.reaction =
            clamp_or_default(self.reaction, REACTION_MIN, REACTION_MAX, REACTION_DEFAULT);
        self.min_speed = clamp_or_default(
            self.min_speed,
            MIN_SPEED_MIN,
            MIN_SPEED_MAX,
            MIN_SPEED_DEFAULT,
        );
    }
}

/// Converts a displayed strength percentage (`0..=100`) into the raw counter gain (`0..=120`).
pub const fn gain_from_shown(shown_percent: f32) -> f32 {
    COUNTER_GAIN_MIN + (COUNTER_GAIN_MAX - COUNTER_GAIN_MIN) * shown_percent / 100.0
}

/// Converts raw counter gain (`0..=120`) into the displayed percentage (`0..=100`).
pub const fn shown_from_gain(gain: f32) -> f32 {
    (gain - COUNTER_GAIN_MIN) * 100.0 / (COUNTER_GAIN_MAX - COUNTER_GAIN_MIN)
}

/// Per-car-kind strength memory used while Auto car adjust is enabled (hidden internal state).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarStrength {
    pub fwd: f32,
    pub rwd: f32,
    pub awd: f32,
    pub fd: f32,
}

impl Default for CarStrength {
    fn default() -> Self {
        Self {
            fwd: AUTO_CAR_FWD_SHOWN,
            rwd: AUTO_CAR_RWD_SHOWN,
            awd: AUTO_CAR_AWD_SHOWN,
            fd: AUTO_CAR_FD_SHOWN,
        }
    }
}

impl CarStrength {
    fn base_for(kind: CarKind) -> f32 {
        kind.base_shown_strength()
    }

    fn clamp_for(v: f32, kind: CarKind) -> f32 {
        let base = Self::base_for(kind);
        clamp_or_default(v, base - AUTO_CAR_ROOM, base + AUTO_CAR_ROOM, base)
    }

    /// Clamps every per-kind strength to its base ±5 window.
    pub fn sanitize(&mut self) {
        self.fwd = Self::clamp_for(self.fwd, CarKind::Fwd);
        self.rwd = Self::clamp_for(self.rwd, CarKind::Rwd);
        self.awd = Self::clamp_for(self.awd, CarKind::Awd);
        self.fd = Self::clamp_for(self.fd, CarKind::FormulaDrift);
    }

    /// Returns the shown strength (0-100) for `kind`.
    pub fn get(&self, kind: CarKind) -> f32 {
        match kind {
            CarKind::Fwd => self.fwd,
            CarKind::Rwd | CarKind::Unknown => self.rwd,
            CarKind::Awd => self.awd,
            CarKind::FormulaDrift => self.fd,
        }
    }

    /// Sets the shown strength (0-100) for `kind`, clamped to its base ±5 window.
    pub fn set(&mut self, kind: CarKind, shown: f32) {
        let clamped = Self::clamp_for(shown, kind);
        match kind {
            CarKind::Fwd => self.fwd = clamped,
            CarKind::Rwd => self.rwd = clamped,
            CarKind::Awd => self.awd = clamped,
            CarKind::FormulaDrift => self.fd = clamped,
            CarKind::Unknown => {}
        }
    }

    /// Returns the allowed shown range `(min, max)` for `kind`.
    pub fn range_for(kind: CarKind) -> (f32, f32) {
        let base = Self::base_for(kind);
        (base - AUTO_CAR_ROOM, base + AUTO_CAR_ROOM)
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
/// - `tuning` (`counter_gain`, `gyro`, `steer_curve`, `reaction`, `min_speed`)
/// - `auto_car_adjust` (per-car-kind adaptive assist strength)
/// - `carx_override` (countersteer takes over in a slide)
/// - `udp_port` (Settings → Telemetry)
/// - `rumble` / `rumble_strength` (Settings → Vibration)
///
/// Older `settings.json` files remain compatible: unknown/removed keys are ignored and
/// tuning fields that changed name fall back to the FH5-assist defaults.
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
    pub car_strength: CarStrength,
    pub car_last_kind: CarKind,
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
            auto_car_adjust: false,
            carx_override: true,
            tuning: FfbTuning::default(),
            car_strength: CarStrength::default(),
            car_last_kind: CarKind::Rwd,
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
        self.car_strength.sanitize();
        if !self.car_last_kind.is_known() {
            self.car_last_kind = CarKind::Rwd;
        }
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
        .with_car_strengths(self.car_strength)
        .with_car_last_kind(self.car_last_kind)
        .with_trigger_haptics(false, 0.0)
    }
}

/// Version of the preset file format written by the minimalist UI.
pub const PRESET_VERSION: u32 = 1;

/// Save/load preset payload containing every setting visible on the main screen.
///
/// Includes the master assist switch, the five tuning sliders, Auto car adjust,
/// Countersteer override, and the hidden per-kind strength memory used by Auto car adjust.
/// It intentionally excludes infrastructure settings (UDP port, vibration, window geometry).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetConfig {
    pub version: u32,
    pub enabled: bool,
    pub auto_car_adjust: bool,
    pub carx_override: bool,
    pub tuning: FfbTuning,
    pub car_strength: CarStrength,
    pub car_last_kind: CarKind,
}

impl Default for PresetConfig {
    fn default() -> Self {
        Self {
            version: PRESET_VERSION,
            enabled: true,
            auto_car_adjust: false,
            carx_override: true,
            tuning: FfbTuning::default(),
            car_strength: CarStrength::default(),
            car_last_kind: CarKind::Rwd,
        }
    }
}

impl PresetConfig {
    /// Captures all main-screen settings from the current application config.
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            version: PRESET_VERSION,
            enabled: cfg.enabled,
            auto_car_adjust: cfg.auto_car_adjust,
            carx_override: cfg.carx_override,
            tuning: cfg.tuning,
            car_strength: cfg.car_strength,
            car_last_kind: cfg.car_last_kind,
        }
    }

    /// Applies this preset to `cfg`, preserving infrastructure settings (UDP port, vibration,
    /// window geometry and odometer).
    pub fn apply_to(&self, cfg: &mut AppConfig) {
        cfg.enabled = self.enabled;
        cfg.auto_car_adjust = self.auto_car_adjust;
        cfg.carx_override = self.carx_override;
        cfg.tuning = self.tuning;
        cfg.car_strength = self.car_strength;
        cfg.car_last_kind = self.car_last_kind;
        cfg.sanitize();
    }

    /// Clamps and repairs all preset fields after loading from disk.
    pub fn sanitize(&mut self) {
        self.version = PRESET_VERSION;
        self.tuning.sanitize();
        self.car_strength.sanitize();
        if !self.car_last_kind.is_known() {
            self.car_last_kind = CarKind::Rwd;
        }
    }

    /// Serializes this preset as pretty JSON after sanitizing its fields.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut clean = *self;
        clean.sanitize();
        serde_json::to_string_pretty(&clean)
    }

    /// Parses and sanitizes a preset from JSON text.
    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        let mut preset: Self = serde_json::from_str(raw)?;
        preset.sanitize();
        Ok(preset)
    }
}

/// Hot, precomputed, single-cache-line (`64 B`, `align(64)`) configuration snapshot consumed
/// by the real-time Control thread with zero divisions or conversions per tick.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C, align(64))]
pub struct ActiveConfig {
    /// Assist strength raw gain (`0.0..=120.0`).
    pub counter_gain: f32,
    /// Alignment / yaw gyro damping (`0.0..=1.5`).
    pub gyro: f32,
    /// Steering curve (`0.2..=4.0`).
    pub steer_curve: f32,
    /// Steering response (`0.0..=1.0`).
    pub reaction: f32,
    /// Minimum speed gate threshold in km/h (`0.0..=100.0`).
    pub min_speed_kmh: f32,
    /// Per-kind shown strength: RWD (`base ± 5`).
    pub car_rwd: f32,
    /// Per-kind shown strength: FWD (`base ± 5`).
    pub car_fwd: f32,
    /// Per-kind shown strength: AWD (`base ± 5`).
    pub car_awd: f32,
    /// Per-kind shown strength: Formula Drift (`base ± 5`).
    pub car_fd: f32,
    /// Scaled rumble multiplier (`0.0..=1.0`; `0.0` when `rumble_enabled == false`).
    pub rumble_scale: f32,
    /// Scaled trigger haptics multiplier (fixed `0.0` in normal operation).
    pub trigger_haptics_scale: f32,
    /// Fixed Forza inner steering deadzone fraction (`0.25`).
    pub game_dz_frac: f32,
    /// Button mask eligible for forwarding when uncloaked (`SharedPadPolicy`).
    pub passthrough_mask: u16,
    /// Button policy when both physical and virtual pads are visible to the game.
    pub shared_pad_policy: SharedPadPolicy,
    /// Master enable switch.
    pub enabled: bool,
    /// Whether rumble passthrough is enabled.
    pub rumble_enabled: bool,
    /// Whether telemetry-driven trigger haptics are enabled (fixed off in normal operation).
    pub trigger_haptics_enabled: bool,
    /// Whether `HidHide` is actively cloaking the physical pad (full controller passthrough).
    pub physical_pad_cloaked: bool,
    /// Bit flags (`ASSIST_FLAG_AUTO_CAR_ADJUST`, `ASSIST_FLAG_CARX_OVERRIDE`).
    pub assist_flags: u8,
    /// Last known car kind used as fallback while telemetry does not report a car kind.
    pub car_last_kind: CarKind,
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
    /// Precomputes the hot configuration from user-facing tuning parameters.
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
        let strengths = CarStrength::default();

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
            counter_gain: tuning.counter_gain,
            gyro: tuning.gyro,
            steer_curve: tuning.steer_curve,
            reaction: tuning.reaction,
            min_speed_kmh: tuning.min_speed,
            car_rwd: strengths.rwd,
            car_fwd: strengths.fwd,
            car_awd: strengths.awd,
            car_fd: strengths.fd,
            rumble_scale,
            trigger_haptics_scale: 0.0,
            game_dz_frac: GAME_DZ_FIXED_FRAC,
            passthrough_mask,
            shared_pad_policy,
            enabled,
            rumble_enabled,
            trigger_haptics_enabled: false,
            physical_pad_cloaked,
            assist_flags: 0,
            car_last_kind: CarKind::Rwd,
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

    /// Copies per-kind shown strengths (already clamped) into this snapshot.
    #[must_use]
    pub fn with_car_strengths(mut self, mut strengths: CarStrength) -> Self {
        strengths.sanitize();
        self.car_rwd = strengths.rwd;
        self.car_fwd = strengths.fwd;
        self.car_awd = strengths.awd;
        self.car_fd = strengths.fd;
        self
    }

    /// Sets the fallback car kind used when telemetry reports `CarKind::Unknown`.
    #[must_use]
    pub const fn with_car_last_kind(mut self, kind: CarKind) -> Self {
        self.car_last_kind = kind;
        self
    }

    /// Returns `true` when per-car-kind adaptive assist strength is enabled.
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

/// Returns the drivetrain label for status displays.
pub const fn drivetrain_label(drivetrain: Drivetrain) -> &'static str {
    drivetrain.as_str()
}
