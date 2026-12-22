//! Shared protocol offsets, `XInput` button masks, assist tuning constants, and timing constants.

/// Minimum size in bytes of a Forza Horizon "Dash" UDP telemetry packet.
pub const FORZA_DASH_MIN_BYTES: usize = 324;

/// Default UDP port for Forza Data Out telemetry.
pub const DEFAULT_UDP_PORT: u16 = 20777;
/// Minimum user-configurable UDP port (IANA registered port range start).
pub const MIN_UDP_PORT: u16 = 1024;
/// Maximum user-configurable UDP port (IANA registered port range end).
pub const MAX_UDP_PORT: u16 = 49151;

/// Telemetry staleness timeout in nanoseconds (0.5 s).
pub const TELEMETRY_STALE_NS: u64 = 500_000_000;

// ---- Forza Horizon 324B Dash packet byte offsets (little-endian) ----

/// `i32`: Non-zero when actively driving; zero in menus, pause, or loading.
pub const OFF_IS_RACE_ON: usize = 0;
/// `f32`: Engine redline / maximum RPM.
pub const OFF_ENGINE_MAX_RPM: usize = 8;
/// `f32`: Engine idle RPM.
pub const OFF_ENGINE_IDLE_RPM: usize = 12;
/// `f32`: Current engine RPM.
pub const OFF_CURRENT_ENGINE_RPM: usize = 16;
/// `f32`: Car-local lateral velocity (m/s).
pub const OFF_VELOCITY_X: usize = 32;
/// `f32`: Car-local forward velocity (m/s).
pub const OFF_VELOCITY_Z: usize = 40;
/// `f32`: Yaw angular velocity around vertical axis (rad/s).
pub const OFF_ANGULAR_VELOCITY_Y: usize = 48;

/// `f32`: Longitudinal tire slip ratio (front-left).
pub const OFF_TIRE_SLIP_RATIO_FL: usize = 84;
/// `f32`: Longitudinal tire slip ratio (front-right).
pub const OFF_TIRE_SLIP_RATIO_FR: usize = 88;
/// `f32`: Longitudinal tire slip ratio (rear-left).
pub const OFF_TIRE_SLIP_RATIO_RL: usize = 92;
/// `f32`: Longitudinal tire slip ratio (rear-right).
pub const OFF_TIRE_SLIP_RATIO_RR: usize = 96;

/// `i32`: Wheel on rumble strip flag (front-left).
pub const OFF_WHEEL_ON_RUMBLE_STRIP_FL: usize = 116;
/// `i32`: Wheel on rumble strip flag (front-right).
pub const OFF_WHEEL_ON_RUMBLE_STRIP_FR: usize = 120;
/// `i32`: Wheel on rumble strip flag (rear-left).
pub const OFF_WHEEL_ON_RUMBLE_STRIP_RL: usize = 124;
/// `i32`: Wheel on rumble strip flag (rear-right).
pub const OFF_WHEEL_ON_RUMBLE_STRIP_RR: usize = 128;

/// `f32`: Surface rumble factor (front-left).
pub const OFF_SURFACE_RUMBLE_FL: usize = 148;
/// `f32`: Surface rumble factor (front-right).
pub const OFF_SURFACE_RUMBLE_FR: usize = 152;
/// `f32`: Surface rumble factor (rear-left).
pub const OFF_SURFACE_RUMBLE_RL: usize = 156;
/// `f32`: Surface rumble factor (rear-right).
pub const OFF_SURFACE_RUMBLE_RR: usize = 160;

/// `f32`: Tire slip angle (front-left).
pub const OFF_TIRE_SLIP_ANGLE_FL: usize = 164;
/// `f32`: Tire slip angle (front-right).
pub const OFF_TIRE_SLIP_ANGLE_FR: usize = 168;
/// `f32`: Tire slip angle (rear-left).
pub const OFF_TIRE_SLIP_ANGLE_RL: usize = 172;
/// `f32`: Tire slip angle (rear-right).
pub const OFF_TIRE_SLIP_ANGLE_RR: usize = 176;

/// `i32`: Numeric vehicle ID.
pub const OFF_CAR_ORDINAL: usize = 212;
/// `i32`: Car class (`0..=7` -> D..X).
pub const OFF_CAR_CLASS: usize = 216;
/// `i32`: Performance Index (PI).
pub const OFF_CAR_PI: usize = 220;
/// `i32`: Drivetrain (`0 = FWD`, `1 = RWD`, `2 = AWD`).
pub const OFF_DRIVETRAIN_TYPE: usize = 224;
/// `f32`: Scalar speed in m/s.
pub const OFF_SPEED: usize = 256;
/// `u8`: Throttle pedal (`0..=255`).
pub const OFF_ACCEL: usize = 315;
/// `u8`: Brake pedal (`0..=255`).
pub const OFF_BRAKE: usize = 316;
/// `u8`: Clutch pedal (`0..=255`).
pub const OFF_CLUTCH: usize = 317;
/// `u8`: Handbrake pedal (`0..=255`).
pub const OFF_HANDBRAKE: usize = 318;
/// `u8`: Current gear (`0 = R`, `1..=10 = 1..10`, `11 = N`).
pub const OFF_GEAR: usize = 319;

// ---- XInput / Xbox 360 button masks ----

pub const XINPUT_DPAD_UP: u16 = 0x0001;
pub const XINPUT_DPAD_DOWN: u16 = 0x0002;
pub const XINPUT_DPAD_LEFT: u16 = 0x0004;
pub const XINPUT_DPAD_RIGHT: u16 = 0x0008;
pub const XINPUT_START: u16 = 0x0010;
pub const XINPUT_BACK: u16 = 0x0020;
pub const XINPUT_LEFT_THUMB: u16 = 0x0040;
pub const XINPUT_RIGHT_THUMB: u16 = 0x0080;
pub const XINPUT_LB: u16 = 0x0100;
pub const XINPUT_RB: u16 = 0x0200;
pub const XINPUT_GUIDE: u16 = 0x0400;
pub const XINPUT_A: u16 = 0x1000;
pub const XINPUT_B: u16 = 0x2000;
pub const XINPUT_X: u16 = 0x4000;
pub const XINPUT_Y: u16 = 0x8000;

/// Standard 14 Xbox 360 buttons (excluding Guide).
pub const XINPUT_STANDARD_MASK: u16 = 0xF3FF;
/// Default button passthrough mask in uncloaked shared-pad mode (`0` = steer-only).
pub const DEFAULT_PASSTHROUGH_MASK: u16 = 0;

// ---- Control loop pacing rates ----

/// Supported live-switchable control loop rates (Hz).
pub const CONTROL_HZ_STEPS: [u16; 4] = [60, 125, 250, 500];
/// Default control loop rate (Hz).
pub const DEFAULT_CONTROL_HZ: u16 = 250;

// ---- Drift assist tuning ranges & defaults (FH5-assist-compatible) ----

/// Inner deadzone on physical left stick before normalization.
pub const STICK_DZ: f32 = 0.03;

/// Assist strength raw gain (`counter_gain`) range and default (0% shown = 0 raw).
pub const COUNTER_GAIN_MIN: f32 = 0.0;
pub const COUNTER_GAIN_MAX: f32 = 120.0;
pub const COUNTER_GAIN_DEFAULT: f32 = 0.0;

/// Alignment / yaw gyro damping (`gyro`) range and default (50% shown = 0.75 raw).
pub const GYRO_MIN: f32 = 0.0;
pub const GYRO_MAX: f32 = 1.5;
pub const GYRO_DEFAULT: f32 = 0.75;

/// Steering curve range and default (applied only while sliding).
pub const STEER_CURVE_MIN: f32 = 0.2;
pub const STEER_CURVE_MAX: f32 = 4.0;
pub const STEER_CURVE_DEFAULT: f32 = 2.0;

/// Steering response / input smoothing (`reaction`) range and default (100% shown = 1.0 raw).
pub const REACTION_MIN: f32 = 0.0;
pub const REACTION_MAX: f32 = 1.0;
pub const REACTION_DEFAULT: f32 = 1.0;

/// Minimum activation speed range and default (km/h).
pub const MIN_SPEED_MIN: f32 = 0.0;
pub const MIN_SPEED_MAX: f32 = 100.0;
pub const MIN_SPEED_DEFAULT: f32 = 0.0;

/// Fixed hidden output deadzone matching Forza's default inner steering deadzone.
pub const GAME_DZ_FIXED_PCT: f32 = 25.0;
pub const GAME_DZ_FIXED_FRAC: f32 = 0.25;

// ---- Drift assist fixed dynamics (same values as the FH5 assist) ----

/// Low-pass time constant for speed/telemetry filters (seconds).
pub const TELEMETRY_TAU: f32 = 0.04;
/// Low-pass time constant for yaw rate (seconds).
pub const YAW_TAU: f32 = 0.012;
/// Low-pass time constant for sideslip derivative (seconds).
pub const DSLIP_TAU: f32 = 0.015;
/// Sideslip gain applied before filtering (radians -> internal signal).
pub const BETA_GAIN: f32 = 7.0;
/// Extra look-ahead seconds added to telemetry tau for slip prediction.
pub const PREDICT_EXTRA: f32 = 0.02;

/// Input smoothing maximum time constant during a slide (seconds).
pub const INPUT_TAU_MAX: f32 = 0.9;
/// Input smoothing shaping exponent for `reaction`.
pub const INPUT_TAU_SHAPE: f32 = 3.0;

/// Countersteer gain per unit of excess slip.
pub const STEER_PER_SLIP: f32 = 0.234;
/// Brake pedal suppression of countersteer.
pub const BRAKE_SUPPRESS: f32 = 0.5;

/// Yield (opposing stick softening) strength and time constant.
pub const YIELD_STRENGTH: f32 = 0.85;
pub const YIELD_TAU: f32 = 0.05;

/// How much yaw rate shortens the correction lag during transitions.
pub const TRANSITION_SPEED: f32 = 1.0;
/// Correction lag in seconds.
pub const STEER_LAG: f32 = 0.04;
/// Correction slew rate in normalized units per second.
pub const CORR_SLEW: f32 = 5.0;

/// Slide envelope ramp time constants and shape envelope time constant.
pub const SLIDE_ATTACK: f32 = 0.10;
pub const SLIDE_RELEASE: f32 = 0.25;
pub const SHAPE_TAU: f32 = 0.9;
/// Excess slip value at which slide envelope reaches 1.0.
pub const SLIDE_RAMP: f32 = 1.2;

/// Early slide boost: strength and knee.
pub const EARLY_BOOST: f32 = 1.6;
pub const EARLY_KNEE: f32 = 0.22;
/// Slip noise floor below which nothing is requested.
pub const NOISE_FLOOR: f32 = 0.06;

/// Swing detection window (seconds), crossings required, and cut amount.
pub const SWING_WINDOW: f32 = 1.3;
pub const SWING_TRIP: u8 = 2;
pub const SWING_CUT: f32 = 0.45;
pub const SWING_ATTACK: f32 = 0.12;
pub const SWING_RELEASE: f32 = 0.60;
pub const SWING_DEADBAND: f32 = 0.18;

/// Urgency (fast slip growth) thresholds and slew boost.
pub const SLEW_URGENT: f32 = 1.6;
pub const DSLIP_URGENT: f32 = 12.0;
pub const DSLIP_FLOOR: f32 = 3.0;

/// Speed gate linear ramp width above `min_speed` (km/h).
pub const SPEED_GATE_RAMP_KMH: f32 = 25.0;

// ---- Auto car adjust (per-kind shown strengths and AWD adaptation) ----

/// Base shown strength per car kind (0-100 scale).
pub const AUTO_CAR_RWD_SHOWN: f32 = 45.0;
pub const AUTO_CAR_FWD_SHOWN: f32 = 40.0;
pub const AUTO_CAR_AWD_SHOWN: f32 = 40.0;
pub const AUTO_CAR_FD_SHOWN: f32 = 30.0;
/// How far the driver may move each car kind's strength from its base.
pub const AUTO_CAR_ROOM: f32 = 5.0;
/// AWD strength floor below `AUTO_CAR_AWD_ANGLE_LO_DEG`.
pub const AUTO_CAR_AWD_FLOOR: f32 = 0.75;
/// Drift angle (degrees) below which AWD uses the floor share.
pub const AUTO_CAR_AWD_ANGLE_LO_DEG: f32 = 12.0;
/// Drift angle (degrees) above which AWD uses the full share.
pub const AUTO_CAR_AWD_ANGLE_HI_DEG: f32 = 35.0;
/// Maximum AWD adaptation slew rate (fraction of full strength per second).
pub const AUTO_CAR_AWD_RATE_PER_S: f32 = 1.5;

// ---- Rumble and trigger haptics ----

pub const RUMBLE_STRENGTH_MIN: f32 = 0.0;
pub const RUMBLE_STRENGTH_MAX: f32 = 100.0;
pub const RUMBLE_STRENGTH_DEFAULT: f32 = 100.0;

pub const TRIGGER_HAPTICS_STRENGTH_MIN: f32 = 0.0;
pub const TRIGGER_HAPTICS_STRENGTH_MAX: f32 = 100.0;
pub const TRIGGER_HAPTICS_STRENGTH_DEFAULT: f32 = 85.0;

/// Brake pedal threshold (`0..=1`) above which front brake-lockup haptics activate.
pub const TRIGGER_BRAKE_THRESHOLD: f32 = 0.10;
/// Throttle pedal threshold (`0..=1`) above which driven-wheel spin haptics activate.
pub const TRIGGER_ACCEL_THRESHOLD: f32 = 0.15;
/// Longitudinal tire slip ratio magnitude above which lockup / wheelspin haptics begin.
pub const TRIGGER_SLIP_THRESHOLD: f32 = 0.90;
/// Excess slip ratio span above [`TRIGGER_SLIP_THRESHOLD`] that saturates trigger intensity to 1.0.
pub const TRIGGER_SLIP_SATURATION: f32 = 1.60;
/// Minimum vehicle speed (m/s) for brake-lockup trigger haptics (avoids triggering while parked).
pub const TRIGGER_BRAKE_MIN_SPEED_MPS: f32 = 1.5;
/// Minimum vehicle speed (m/s) for curb/surface trigger texture accents.
pub const TRIGGER_CURB_MIN_SPEED_MPS: f32 = 2.0;
/// Subtle throttle-trigger rumble accent when a tire contacts a curb / rumble strip.
pub const TRIGGER_CURB_ACCENT: f32 = 0.20;
/// Maximum throttle-trigger accent contributed by rough road surface rumble.
pub const TRIGGER_SURFACE_ACCENT_MAX: f32 = 0.18;

pub const UI_SCALE_MIN: f32 = 0.75;
pub const UI_SCALE_MAX: f32 = 2.0;
pub const UI_SCALE_DEFAULT: f32 = 1.0;

// ---- Drift tracker constants ----

pub const DRIFT_ENTER_ANGLE_DEG: f32 = 10.0;
pub const DRIFT_ENTER_SPEED_MPS: f32 = 6.0;
pub const DRIFT_EXIT_ANGLE_DEG: f32 = 5.0;
pub const DRIFT_EXIT_SPEED_MPS: f32 = 4.0;
pub const DRIFT_GRACE_NS: u64 = 500_000_000;

// ---- Input glitch filter & 4-channel integer haptic rate-shaper ----

/// Per-bit mechanical switch bounce suppression window (20 ms; zero-latency initial edge).
pub const BUTTON_GLITCH_FILTER_NS: u64 = 20_000_000;

/// Steady-state interval cap between physical haptic USB/WinRT writes (25 Hz = 40 ms).
pub const HAPTICS_STEADY_INTERVAL_NS: u64 = 40_000_000;
/// Fast-edge guard interval (16 ms = 1 Forza 60 Hz telemetry frame) for sharp onset/release edges.
pub const HAPTICS_FAST_EDGE_INTERVAL_NS: u64 = 16_000_000;
/// Bit shift reducing 8-bit motor values to 32 discrete levels (`u8 >> 3`, ~3.1% resolution).
pub const HAPTICS_QUANT_SHIFT: u8 = 3;
/// Physical motor stiction floor (`0..=255`; values below 8 snap to 0).
pub const HAPTICS_MOTOR_FLOOR_U8: u8 = 8;
/// Minimum per-channel change (`0..=255`) required to emit a steady-state haptic packet (~3.9%).
pub const HAPTICS_CHANGE_DELTA_U8: u8 = 10;
/// Sharp onset impulse threshold (`0..=255`, ~25%) from zero that qualifies for fast-edge dispatch.
pub const HAPTICS_SHARP_ONSET_U8: u8 = 64;
