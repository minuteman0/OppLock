#![forbid(unsafe_code)]
//! Pure, zero-OS, zero-allocation Virtual FFB Wheel physics and Forza telemetry core (`opplock-core`).

pub mod buttons;
pub mod cars;
pub mod config;
pub mod constants;
pub mod drift;
pub mod ffb;
pub mod haptics;
pub mod telemetry;

pub use buttons::{
    ButtonRouter, GamepadReport, RawGamepadInput, apply_game_deadzone, normalize_stick_i16,
    steer_to_i16,
};
pub use cars::{
    CarCatalog, CarKind, Drivetrain, class_name, drivetrain_name, is_formula_drift_ordinal,
    name_contains_formula_drift,
};
pub use config::{
    ActiveConfig, AppConfig, CarStrength, FfbTuning, InputBackend, PRESET_VERSION, PacingMode,
    PresetConfig, SharedPadPolicy, ThemeMode, WindowGeometry, gain_from_shown, shown_from_gain,
    snap_control_hz,
};
pub use drift::{DriftSnapshot, DriftTracker};
pub use ffb::{FfbTelemetry, VirtualFfbWheel};
pub use haptics::{
    HAPTICS_FLAG_PAD_CONNECTED, HAPTICS_FLAG_RUMBLE_ENABLED, HAPTICS_FLAG_TRIGGERS_ENABLED,
    HAPTICS_SLOT_NONE, HapticBackend, HapticsCommand, HapticsShaper, ShapedHaptics, TriggerHaptics,
    pack_haptics, quantize_motor_u8, unpack_haptics,
};
pub use telemetry::{
    DriftInput, EngineState, GameTelemetryState, ParsedDash, Telemetry, TelemetryFrame,
    parse_forza_dash,
};
