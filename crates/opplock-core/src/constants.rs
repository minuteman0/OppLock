//! Shared protocol offsets, `XInput` button masks, Virtual FFB defaults, and timing constants.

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

// ── Forza Horizon 324B Dash packet byte offsets (little-endian) ──────────────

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
/// `u8`: Handbrake (`0..=255`).
pub const OFF_HANDBRAKE: usize = 318;
/// `u8`: Current gear (`0 = R`, `1..=10 = 1..10`, `11 = N`).
pub const OFF_GEAR: usize = 319;

// ── XInput / Xbox 360 button masks ───────────────────────────────────────────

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

// ── Control loop pacing rates ────────────────────────────────────────────────

/// Supported live-switchable control loop rates (Hz).
pub const CONTROL_HZ_STEPS: [u16; 4] = [60, 125, 250, 500];
/// Default control loop rate (Hz).
pub const DEFAULT_CONTROL_HZ: u16 = 250;

// ── Virtual FFB Wheel (EPS Steering Rack + Tire SAT) physics constants ──────

/// Inner deadzone on physical left stick before normalization.
pub const STICK_DZ: f32 = 0.03;

/// Low-pass time constant for body sideslip angle `beta` (seconds).
pub const TAU_BETA: f32 = 0.032;
/// Low-pass time constant for sideslip derivative `dbeta/dt` (seconds).
pub const TAU_DBETA: f32 = 0.016;
/// Low-pass time constant for yaw rate `yaw_rate` (seconds).
pub const TAU_YAW: f32 = 0.012;
/// Attack time constant for the continuous tire-slip slide envelope (seconds).
pub const TAU_SLIDE_ATTACK: f32 = 0.090;
/// Release time constant for the continuous tire-slip slide envelope (seconds).
pub const TAU_SLIDE_RELEASE: f32 = 0.250;
/// Low-pass time constant for the oversteer/understeer tire-slip balance gate (seconds).
pub const TAU_UNDERSTEER: f32 = 0.045;

/// Small straight-line sideslip deadband (radians, ~0.7 deg).
pub const BETA_DEADBAND: f32 = 0.012;
/// Effective front-wheel full-lock angle mapping road sideslip to `[-1, 1]` (~52 deg).
pub const LOCK_ANGLE_RAD: f32 = 0.9076;
/// Sideslip threshold where continuous slide envelope begins (radians).
pub const SLIDE_ENV_START_RAD: f32 = 0.020;
/// Sideslip span over which continuous slide envelope ramps to 1.0 (radians).
pub const SLIDE_ENV_SPAN_RAD: f32 = 0.160;
/// Sideslip span over which road velocity-alignment engages immediately (radians).
pub const ROAD_ACTIVE_SPAN_RAD: f32 = 0.080;
/// Speed gate linear ramp width above `min_speed` (km/h).
pub const SPEED_GATE_RAMP_KMH: f32 = 20.0;
/// Sideslip angle at which straight-line speed sensitivity releases fully (radians).
pub const DRIFT_BLEND_RAD: f32 = 0.25;
/// Reference speed for straight-line speed sensitivity scaling (km/h).
pub const SPEED_SENS_REF_KMH: f32 = 300.0;
/// Minimum steering scale floor under straight-line speed sensitivity.
pub const SPEED_SENS_FLOOR: f32 = 0.20;
/// Critical damping ratio coupling virtual column inertia and stiffness.
pub const ZETA_CRITICAL: f32 = 0.94;
/// Steering column tracking stiffness `K_col` for 2nd-order EPS rack dynamics.
pub const K_COLUMN: f32 = 18.0;
/// Ultra-light straight-line column inertia `J_straight` (ensures crisp ~24 ms response).
pub const INERTIA_STRAIGHT: f32 = 0.0008;
/// Relaxed palm hand stiffness when `stick == 0` during a slide (`K_palm`).
pub const K_HAND_PALM: f32 = 0.40;
/// Nominal road self-aligning stiffness in the variable-impedance torque balance (`K_road`).
pub const K_ROAD_BASE: f32 = 16.0;
/// Tick duration threshold above which symplectic Euler uses 2 sub-steps (seconds).
pub const SUBSTEP_2_DT_THRESHOLD: f32 = 0.0045;
/// Tick duration threshold above which symplectic Euler uses 4 sub-steps (seconds).
pub const SUBSTEP_4_DT_THRESHOLD: f32 = 0.0090;

/// Minimum front tire slip magnitude required before understeer attenuation engages.
pub const UNDERSTEER_FRONT_MIN: f32 = 0.45;
/// Excess `(front_slip - rear_slip)` margin before understeer attenuation begins.
pub const UNDERSTEER_SLIP_MARGIN: f32 = 0.25;
/// Excess slip span over which understeer attenuation ramps to maximum.
pub const UNDERSTEER_SLIP_SPAN: f32 = 0.85;
/// Maximum attenuation of self-aligning pull during heavy front-axle understeer (`0.65` -> floor `0.35`).
pub const UNDERSTEER_MAX_ATTEN: f32 = 0.65;

// ── Auto car adjust (drivetrain-adaptive assist strength) ───────────────────────────────

/// Strength multiplier for rear-wheel drive when Auto car adjust is enabled (baseline `1.0`).
pub const AUTO_CAR_RWD_FACTOR: f32 = 1.0;
/// Strength multiplier for front-wheel drive when Auto car adjust is enabled.
pub const AUTO_CAR_FWD_FACTOR: f32 = 0.75;
/// Strength multiplier floor for all-wheel drive at shallow drift angles.
pub const AUTO_CAR_AWD_FLOOR: f32 = 0.85;
/// Drift angle (degrees) below which AWD uses [`AUTO_CAR_AWD_FLOOR`].
pub const AUTO_CAR_AWD_ANGLE_LO_DEG: f32 = 12.0;
/// Drift angle (degrees) above which AWD uses full (`1.0`) strength.
pub const AUTO_CAR_AWD_ANGLE_HI_DEG: f32 = 35.0;
/// Maximum AWD adaptation slew rate (fraction of full strength per second).
pub const AUTO_CAR_AWD_RATE_PER_S: f32 = 1.5;

/// Minimum drift-regime column inertia `J_drift` (`wheel_weight = 0%`).
pub const INERTIA_MIN: f32 = 0.0020;
/// Maximum drift-regime column inertia `J_drift` (`wheel_weight = 100%`).
pub const INERTIA_MAX: f32 = 0.0120;
/// Minimum hydraulic rack viscosity `c_hyd` (`wheel_weight = 0%`).
pub const C_HYD_MIN: f32 = 0.015;
/// Maximum hydraulic rack viscosity `c_hyd` (`wheel_weight = 100%`).
pub const C_HYD_MAX: f32 = 0.165;
/// Minimum firm hand impedance `K_firm` (`driver_grip = 0%`).
pub const K_HAND_MIN: f32 = 16.0;
/// Maximum firm hand impedance `K_firm` (`driver_grip = 100%`).
pub const K_HAND_MAX: f32 = 48.0;
/// Minimum velocity-alignment caster gain (`self_align = 0%`).
pub const K_CASTER_MIN: f32 = 0.0;
/// Maximum velocity-alignment caster gain (`self_align = 100%`).
pub const K_CASTER_MAX: f32 = 1.30;
/// Minimum yaw-rate stabilization gain (`yaw_damping = 0%`).
pub const K_YAW_MIN: f32 = 0.0;
/// Maximum yaw-rate stabilization gain (`yaw_damping = 100%`).
pub const K_YAW_MAX: f32 = 0.55;

// ── Virtual FFB slider ranges & defaults ─────────────────────────────────────

pub const SELF_ALIGN_MIN: f32 = 0.0;
pub const SELF_ALIGN_MAX: f32 = 100.0;
pub const SELF_ALIGN_DEFAULT: f32 = 72.0;

pub const YAW_DAMPING_MIN: f32 = 0.0;
pub const YAW_DAMPING_MAX: f32 = 100.0;
pub const YAW_DAMPING_DEFAULT: f32 = 68.0;

pub const WHEEL_WEIGHT_MIN: f32 = 0.0;
pub const WHEEL_WEIGHT_MAX: f32 = 100.0;
pub const WHEEL_WEIGHT_DEFAULT: f32 = 40.0;

pub const DRIVER_GRIP_MIN: f32 = 0.0;
pub const DRIVER_GRIP_MAX: f32 = 100.0;
pub const DRIVER_GRIP_DEFAULT: f32 = 80.0;

pub const MIN_SPEED_MIN: f32 = 0.0;
pub const MIN_SPEED_MAX: f32 = 120.0;
pub const MIN_SPEED_DEFAULT: f32 = 10.0;

pub const LEAD_TIME_MS_MIN: f32 = 0.0;
pub const LEAD_TIME_MS_MAX: f32 = 120.0;
pub const LEAD_TIME_MS_DEFAULT: f32 = 55.0;

pub const BRAKE_RELEASE_MIN: f32 = 0.0;
pub const BRAKE_RELEASE_MAX: f32 = 100.0;
pub const BRAKE_RELEASE_DEFAULT: f32 = 50.0;

pub const STEER_EXPO_MIN: f32 = 1.0;
pub const STEER_EXPO_MAX: f32 = 2.5;
pub const STEER_EXPO_DEFAULT: f32 = 1.30;

pub const SPEED_SENS_MIN: f32 = 0.0;
pub const SPEED_SENS_MAX: f32 = 100.0;
pub const SPEED_SENS_DEFAULT: f32 = 0.0;

pub const GAME_DZ_MIN: f32 = 0.0;
pub const GAME_DZ_MAX: f32 = 25.0;
pub const GAME_DZ_DEFAULT: f32 = 24.0;

pub const RUMBLE_STRENGTH_MIN: f32 = 0.0;
pub const RUMBLE_STRENGTH_MAX: f32 = 100.0;
pub const RUMBLE_STRENGTH_DEFAULT: f32 = 100.0;

pub const TRIGGER_HAPTICS_STRENGTH_MIN: f32 = 0.0;
pub const TRIGGER_HAPTICS_STRENGTH_MAX: f32 = 100.0;
pub const TRIGGER_HAPTICS_STRENGTH_DEFAULT: f32 = 85.0;

// ── Telemetry-driven trigger haptics thresholds ──────────────────────────────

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

// ── Drift tracker constants ──────────────────────────────────────────────────

pub const DRIFT_ENTER_ANGLE_DEG: f32 = 10.0;
pub const DRIFT_ENTER_SPEED_MPS: f32 = 6.0;
pub const DRIFT_EXIT_ANGLE_DEG: f32 = 5.0;
pub const DRIFT_EXIT_SPEED_MPS: f32 = 4.0;
pub const DRIFT_GRACE_NS: u64 = 500_000_000;

// ── Input glitch filter & 4-channel integer haptic rate-shaper ───────────────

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
