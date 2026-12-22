//! Zero-copy, zero-allocation Forza Horizon 324-byte Dash UDP telemetry parser and state.

use crate::cars::Drivetrain;
use crate::constants::{
    FORZA_DASH_MIN_BYTES, OFF_ACCEL, OFF_ANGULAR_VELOCITY_Y, OFF_BRAKE, OFF_CAR_CLASS,
    OFF_CAR_ORDINAL, OFF_CAR_PI, OFF_CLUTCH, OFF_CURRENT_ENGINE_RPM, OFF_DRIVETRAIN_TYPE,
    OFF_ENGINE_IDLE_RPM, OFF_ENGINE_MAX_RPM, OFF_GEAR, OFF_HANDBRAKE, OFF_IS_RACE_ON, OFF_SPEED,
    OFF_SURFACE_RUMBLE_FL, OFF_SURFACE_RUMBLE_FR, OFF_SURFACE_RUMBLE_RL, OFF_SURFACE_RUMBLE_RR,
    OFF_TIRE_SLIP_ANGLE_FL, OFF_TIRE_SLIP_ANGLE_FR, OFF_TIRE_SLIP_ANGLE_RL, OFF_TIRE_SLIP_ANGLE_RR,
    OFF_TIRE_SLIP_RATIO_FL, OFF_TIRE_SLIP_RATIO_FR, OFF_TIRE_SLIP_RATIO_RL, OFF_TIRE_SLIP_RATIO_RR,
    OFF_VELOCITY_X, OFF_VELOCITY_Z, OFF_WHEEL_ON_RUMBLE_STRIP_FL, OFF_WHEEL_ON_RUMBLE_STRIP_FR,
    OFF_WHEEL_ON_RUMBLE_STRIP_RL, OFF_WHEEL_ON_RUMBLE_STRIP_RR, TELEMETRY_STALE_NS,
};

/// Kinematic vehicle telemetry consumed by the Virtual FFB Wheel and Trigger Haptics on every tick.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct Telemetry {
    /// Scalar vehicle speed in m/s (`>= 0.0`).
    pub speed_mps: f32,
    /// Car-local lateral velocity (m/s).
    pub vx: f32,
    /// Car-local forward velocity (m/s).
    pub vz: f32,
    /// Forward body sideslip angle `beta` in radians (`atan2(-vx, vz)` when `vz > 1.0`).
    pub beta: f32,
    /// Yaw rate around vertical axis (rad/s).
    pub yaw_rate: f32,
    /// Mean front tire slip angle `(fl + fr) * 0.5`.
    pub front_slip: f32,
    /// Mean rear tire slip angle `(rl + rr) * 0.5`.
    pub rear_slip: f32,
    /// Longitudinal tire slip ratios `[FL, FR, RL, RR]` (`0` = full grip, `|r| > 1.0` = lockup/spin).
    pub slip_ratio: [f32; 4],
    /// Road surface roughness rumble factors `[FL, FR, RL, RR]` (`>= 0.0`).
    pub surface_rumble: [f32; 4],
    /// Normalized throttle pedal (`0.0..=1.0`).
    pub accel: f32,
    /// Normalized brake pedal (`0.0..=1.0`).
    pub brake: f32,
    /// Normalized clutch pedal (`0.0..=1.0`).
    pub clutch: f32,
    /// Normalized handbrake (`0.0..=1.0`).
    pub handbrake: f32,
    /// Bitmask of wheels currently on a curb / rumble strip (`0x01=FL, 0x02=FR, 0x04=RL, 0x08=RR`).
    pub rumble_strip_mask: u8,
}

/// Engine, pedal, and vehicle metadata decoded from Forza Dash packets.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct EngineState {
    /// Current engine RPM.
    pub rpm: f32,
    /// Reported maximum engine RPM.
    pub max_rpm: f32,
    /// Reported idle engine RPM.
    pub idle_rpm: f32,
    /// Numeric Forza car ordinal.
    pub car_ordinal: i32,
    /// Forza car class (`0..=7`).
    pub car_class: i32,
    /// Forza performance index (PI).
    pub car_pi: i32,
    /// Vehicle drivetrain (`FWD` / `RWD` / `AWD` / `Unknown`).
    pub drivetrain: Drivetrain,
    /// Gear (`0 = R`, `1..=10 = 1..10`, `11 = N`).
    pub gear: u8,
    /// Raw throttle byte (`0..=255`).
    pub accel_raw: u8,
    /// Raw brake byte (`0..=255`).
    pub brake_raw: u8,
    /// Raw clutch byte (`0..=255`).
    pub clutch_raw: u8,
    /// Raw handbrake byte (`0..=255`).
    pub handbrake_raw: u8,
}

/// Kinematics fed into [`crate::drift::DriftTracker`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct DriftInput {
    /// Full 360-degree drift angle in degrees (`atan2(-vx, vz)` when `hypot(vx, vz) > 2.0`).
    pub angle_deg: f32,
    /// Scalar vehicle speed in m/s.
    pub speed_mps: f32,
}

/// Complete decoded Forza Dash packet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct ParsedDash {
    pub telemetry: Telemetry,
    pub engine: EngineState,
    pub drift: DriftInput,
    pub is_race_on: bool,
}

/// Timestamped telemetry snapshot published across threads via `TripleBuffer`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct TelemetryFrame {
    /// Monotonic timestamp (ns) of the most recent valid packet.
    pub rx_time_ns: u64,
    /// Monotonic timestamp (ns) of the most recent packet with `is_race_on == true`.
    pub race_time_ns: u64,
    /// Monotonic packet sequence counter (`0` means no packet ever received).
    pub seq: u64,
    pub telemetry: Telemetry,
    pub engine: EngineState,
    pub drift: DriftInput,
    pub is_race_on: bool,
    pub has_received: bool,
    pub has_raced: bool,
}

impl TelemetryFrame {
    /// Returns `true` if any telemetry packet arrived within the last `0.5 s`.
    #[inline]
    pub const fn is_receiving(&self, now_ns: u64) -> bool {
        self.has_received && now_ns.saturating_sub(self.rx_time_ns) < TELEMETRY_STALE_NS
    }

    /// Returns `true` if active driving (`IsRaceOn != 0`) was seen within the last `0.5 s`.
    #[inline]
    pub const fn is_alive(&self, now_ns: u64) -> bool {
        self.has_raced && now_ns.saturating_sub(self.race_time_ns) < TELEMETRY_STALE_NS
    }

    /// Returns `true` when telemetry is flowing from Forza, but `IsRaceOn == 0` (menus/pause).
    #[inline]
    pub const fn is_in_menu(&self, now_ns: u64) -> bool {
        self.is_receiving(now_ns) && !self.is_alive(now_ns)
    }
}

/// Stateful liveness tracker owned by the UDP telemetry thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct GameTelemetryState {
    latest: TelemetryFrame,
}

impl GameTelemetryState {
    /// Creates an empty telemetry state (not receiving, not alive).
    pub const fn new() -> Self {
        Self {
            latest: TelemetryFrame {
                rx_time_ns: 0,
                race_time_ns: 0,
                seq: 0,
                telemetry: Telemetry {
                    speed_mps: 0.0,
                    vx: 0.0,
                    vz: 0.0,
                    beta: 0.0,
                    yaw_rate: 0.0,
                    front_slip: 0.0,
                    rear_slip: 0.0,
                    slip_ratio: [0.0; 4],
                    surface_rumble: [0.0; 4],
                    accel: 0.0,
                    brake: 0.0,
                    clutch: 0.0,
                    handbrake: 0.0,
                    rumble_strip_mask: 0,
                },
                engine: EngineState {
                    rpm: 0.0,
                    max_rpm: 0.0,
                    idle_rpm: 0.0,
                    car_ordinal: 0,
                    car_class: 0,
                    car_pi: 0,
                    drivetrain: Drivetrain::Unknown,
                    gear: 0,
                    accel_raw: 0,
                    brake_raw: 0,
                    clutch_raw: 0,
                    handbrake_raw: 0,
                },
                drift: DriftInput {
                    angle_deg: 0.0,
                    speed_mps: 0.0,
                },
                is_race_on: false,
                has_received: false,
                has_raced: false,
            },
        }
    }

    /// Updates liveness timestamps and returns the new [`TelemetryFrame`] to publish.
    #[inline]
    pub fn on_packet(&mut self, parsed: ParsedDash, now_ns: u64) -> TelemetryFrame {
        self.latest.rx_time_ns = now_ns;
        self.latest.has_received = true;
        if parsed.is_race_on {
            self.latest.race_time_ns = now_ns;
            self.latest.has_raced = true;
        }
        self.latest.seq = self.latest.seq.wrapping_add(1);
        self.latest.telemetry = parsed.telemetry;
        self.latest.engine = parsed.engine;
        self.latest.drift = parsed.drift;
        self.latest.is_race_on = parsed.is_race_on;
        self.latest
    }

    /// Returns the most recent [`TelemetryFrame`].
    #[inline]
    pub const fn latest(&self) -> TelemetryFrame {
        self.latest
    }

    /// Returns `true` if any packet was received within `TELEMETRY_STALE_NS`.
    #[inline]
    pub const fn is_receiving(&self, now_ns: u64) -> bool {
        self.latest.is_receiving(now_ns)
    }

    /// Returns `true` if an `IsRaceOn != 0` packet was received within `TELEMETRY_STALE_NS`.
    #[inline]
    pub const fn is_alive(&self, now_ns: u64) -> bool {
        self.latest.is_alive(now_ns)
    }

    /// Returns `true` if Forza is sending packets with `IsRaceOn == 0`.
    #[inline]
    pub const fn is_in_menu(&self, now_ns: u64) -> bool {
        self.latest.is_in_menu(now_ns)
    }
}

#[inline]
const fn read_i32_le<const OFF: usize>(pkt: &[u8; FORZA_DASH_MIN_BYTES]) -> i32 {
    i32::from_le_bytes([pkt[OFF], pkt[OFF + 1], pkt[OFF + 2], pkt[OFF + 3]])
}

#[inline]
const fn read_f32_le<const OFF: usize>(pkt: &[u8; FORZA_DASH_MIN_BYTES]) -> f32 {
    f32::from_le_bytes([pkt[OFF], pkt[OFF + 1], pkt[OFF + 2], pkt[OFF + 3]])
}

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_finite_non_neg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Parses a Forza Horizon 324-byte Dash UDP payload with zero allocations and zero `unsafe`.
///
/// Upfront fixed-array slicing (`&[u8; 324]`) allows LLVM to elide all subsequent bounds checks.
/// Returns `None` if `buf.len() < 324`.
#[inline]
pub fn parse_forza_dash(buf: &[u8]) -> Option<ParsedDash> {
    let pkt: &[u8; FORZA_DASH_MIN_BYTES] = buf.get(..FORZA_DASH_MIN_BYTES)?.try_into().ok()?;

    let is_race_on = read_i32_le::<OFF_IS_RACE_ON>(pkt) != 0;

    let max_rpm = sanitize_finite_non_neg(read_f32_le::<OFF_ENGINE_MAX_RPM>(pkt));
    let idle_rpm = sanitize_finite_non_neg(read_f32_le::<OFF_ENGINE_IDLE_RPM>(pkt));
    let rpm = sanitize_finite_non_neg(read_f32_le::<OFF_CURRENT_ENGINE_RPM>(pkt));

    let lat_vel = read_f32_le::<OFF_VELOCITY_X>(pkt);
    let fwd_vel = read_f32_le::<OFF_VELOCITY_Z>(pkt);
    let yaw_raw = read_f32_le::<OFF_ANGULAR_VELOCITY_Y>(pkt);
    let speed_raw = read_f32_le::<OFF_SPEED>(pkt);
    let slip = [
        read_f32_le::<OFF_TIRE_SLIP_ANGLE_FL>(pkt),
        read_f32_le::<OFF_TIRE_SLIP_ANGLE_FR>(pkt),
        read_f32_le::<OFF_TIRE_SLIP_ANGLE_RL>(pkt),
        read_f32_le::<OFF_TIRE_SLIP_ANGLE_RR>(pkt),
    ];
    let slip_ratio = [
        sanitize_finite(read_f32_le::<OFF_TIRE_SLIP_RATIO_FL>(pkt)),
        sanitize_finite(read_f32_le::<OFF_TIRE_SLIP_RATIO_FR>(pkt)),
        sanitize_finite(read_f32_le::<OFF_TIRE_SLIP_RATIO_RL>(pkt)),
        sanitize_finite(read_f32_le::<OFF_TIRE_SLIP_RATIO_RR>(pkt)),
    ];
    let surface_rumble = [
        sanitize_finite_non_neg(read_f32_le::<OFF_SURFACE_RUMBLE_FL>(pkt)),
        sanitize_finite_non_neg(read_f32_le::<OFF_SURFACE_RUMBLE_FR>(pkt)),
        sanitize_finite_non_neg(read_f32_le::<OFF_SURFACE_RUMBLE_RL>(pkt)),
        sanitize_finite_non_neg(read_f32_le::<OFF_SURFACE_RUMBLE_RR>(pkt)),
    ];
    let mut rumble_strip_mask = 0u8;
    if read_i32_le::<OFF_WHEEL_ON_RUMBLE_STRIP_FL>(pkt) != 0 {
        rumble_strip_mask |= 0x01;
    }
    if read_i32_le::<OFF_WHEEL_ON_RUMBLE_STRIP_FR>(pkt) != 0 {
        rumble_strip_mask |= 0x02;
    }
    if read_i32_le::<OFF_WHEEL_ON_RUMBLE_STRIP_RL>(pkt) != 0 {
        rumble_strip_mask |= 0x04;
    }
    if read_i32_le::<OFF_WHEEL_ON_RUMBLE_STRIP_RR>(pkt) != 0 {
        rumble_strip_mask |= 0x08;
    }

    let accel_raw = pkt[OFF_ACCEL];
    let brake_raw = pkt[OFF_BRAKE];
    let clutch_raw = pkt[OFF_CLUTCH];
    let handbrake_raw = pkt[OFF_HANDBRAKE];
    let gear = pkt[OFF_GEAR];

    let inv_255 = 1.0 / 255.0;
    let accel = f32::from(accel_raw) * inv_255;
    let brake = f32::from(brake_raw) * inv_255;
    let clutch = f32::from(clutch_raw) * inv_255;
    let handbrake = f32::from(handbrake_raw) * inv_255;

    let all_kinematics_finite = lat_vel.is_finite()
        && fwd_vel.is_finite()
        && yaw_raw.is_finite()
        && speed_raw.is_finite()
        && slip[0].is_finite()
        && slip[1].is_finite()
        && slip[2].is_finite()
        && slip[3].is_finite();

    let (telemetry, drift) = if all_kinematics_finite {
        let speed_mps = speed_raw.max(0.0);
        let beta = if fwd_vel > 1.0 {
            (-lat_vel).atan2(fwd_vel)
        } else {
            0.0
        };
        let angle_deg = if lat_vel.hypot(fwd_vel) > 2.0 {
            (-lat_vel).atan2(fwd_vel).to_degrees()
        } else {
            0.0
        };
        let front_slip = f32::midpoint(slip[0], slip[1]);
        let rear_slip = f32::midpoint(slip[2], slip[3]);

        (
            Telemetry {
                speed_mps,
                vx: lat_vel,
                vz: fwd_vel,
                beta,
                yaw_rate: yaw_raw,
                front_slip,
                rear_slip,
                slip_ratio,
                surface_rumble,
                accel,
                brake,
                clutch,
                handbrake,
                rumble_strip_mask,
            },
            DriftInput {
                angle_deg,
                speed_mps,
            },
        )
    } else {
        (
            Telemetry {
                slip_ratio,
                surface_rumble,
                accel,
                brake,
                clutch,
                handbrake,
                rumble_strip_mask,
                ..Telemetry::default()
            },
            DriftInput::default(),
        )
    };

    let engine = EngineState {
        rpm,
        max_rpm,
        idle_rpm,
        car_ordinal: read_i32_le::<OFF_CAR_ORDINAL>(pkt),
        car_class: read_i32_le::<OFF_CAR_CLASS>(pkt),
        car_pi: read_i32_le::<OFF_CAR_PI>(pkt),
        drivetrain: Drivetrain::from_forza_code(read_i32_le::<OFF_DRIVETRAIN_TYPE>(pkt)),
        gear,
        accel_raw,
        brake_raw,
        clutch_raw,
        handbrake_raw,
    };

    Some(ParsedDash {
        telemetry,
        engine,
        drift,
        is_race_on,
    })
}
