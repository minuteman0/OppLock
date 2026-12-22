//! Pure, zero-allocation telemetry-driven trigger haptics synthesizer, 4-channel
//! integer-native haptic rate-shaper (25 Hz steady-state, 32-level resolution, fast onset
//! & zero-latency release), and lock-free `u64` packet packing for Xbox Impulse Triggers
//! and Sony `DualSense` Adaptive Triggers.

use crate::cars::Drivetrain;
use crate::config::ActiveConfig;
use crate::constants::{
    HAPTICS_CHANGE_DELTA_U8, HAPTICS_FAST_EDGE_INTERVAL_NS, HAPTICS_MOTOR_FLOOR_U8,
    HAPTICS_QUANT_SHIFT, HAPTICS_SHARP_ONSET_U8, HAPTICS_STEADY_INTERVAL_NS,
    TRIGGER_ACCEL_THRESHOLD, TRIGGER_BRAKE_MIN_SPEED_MPS, TRIGGER_BRAKE_THRESHOLD,
    TRIGGER_CURB_ACCENT, TRIGGER_CURB_MIN_SPEED_MPS, TRIGGER_SLIP_SATURATION,
    TRIGGER_SLIP_THRESHOLD, TRIGGER_SURFACE_ACCENT_MAX,
};
use crate::telemetry::Telemetry;

/// Flag bit: main rumble motors enabled.
pub const HAPTICS_FLAG_RUMBLE_ENABLED: u8 = 0x01;
/// Flag bit: telemetry trigger haptics enabled.
pub const HAPTICS_FLAG_TRIGGERS_ENABLED: u8 = 0x02;
/// Flag bit: physical controller is connected and healthy.
pub const HAPTICS_FLAG_PAD_CONNECTED: u8 = 0x04;
/// Sentinel slot value when no `XInput` user slot is attached (e.g., Native HID or None).
pub const HAPTICS_SLOT_NONE: u8 = 0xFF;

/// Active physical haptic output backend reported by the Rumble thread to Diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum HapticBackend {
    /// No physical controller attached.
    #[default]
    None = 0,
    /// Standard `XInputSetState` (2 main rumble motors).
    XInputMainMotors = 1,
    /// `WinRT` `Windows.Gaming.Input` (`GamepadVibration`: 2 main + 2 Xbox Impulse Triggers).
    WgiImpulseTriggers = 2,
    /// Native Sony `DualSense` HID output report (2 main + `L2`/`R2` Adaptive Triggers).
    DualSenseAdaptiveTriggers = 3,
    /// Native Xbox HID output report `0x03` (2 main + 2 Impulse Triggers).
    XboxHidImpulseTriggers = 4,
    /// Native HID controller with main rumble motors only (e.g., `DualShock` 4).
    HidMainMotors = 5,
}

impl HapticBackend {
    /// Decodes a raw atomic `u8` tag into [`HapticBackend`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::XInputMainMotors,
            2 => Self::WgiImpulseTriggers,
            3 => Self::DualSenseAdaptiveTriggers,
            4 => Self::XboxHidImpulseTriggers,
            5 => Self::HidMainMotors,
            _ => Self::None,
        }
    }

    /// Human-readable backend name for Diagnostics UI.
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::XInputMainMotors => "XInput Main Motors",
            Self::WgiImpulseTriggers => "WGI Impulse Triggers",
            Self::DualSenseAdaptiveTriggers => "DualSense Adaptive Triggers",
            Self::XboxHidImpulseTriggers => "Xbox HID Impulse Triggers",
            Self::HidMainMotors => "HID Main Motors",
        }
    }

    /// Returns `true` when this backend drives independent left/right trigger actuators.
    #[inline]
    pub const fn supports_triggers(self) -> bool {
        matches!(
            self,
            Self::WgiImpulseTriggers
                | Self::DualSenseAdaptiveTriggers
                | Self::XboxHidImpulseTriggers
        )
    }
}

/// Lock-free 4-channel haptic payload packed into a single `AtomicU64` between Control and Rumble.
///
/// Bit layout:
/// - `0..8`: `small` (right high-frequency main motor, `0..=255`)
/// - `8..16`: `large` (left low-frequency main motor, `0..=255`)
/// - `16..24`: `left_trigger` (`LT`/`L2` haptic intensity, `0..=255`)
/// - `24..32`: `right_trigger` (`RT`/`R2` haptic intensity, `0..=255`)
/// - `32..40`: `slot` (`XInput` slot `0..=3`, or [`HAPTICS_SLOT_NONE`])
/// - `40..48`: `flags` (`HAPTICS_FLAG_*`)
/// - `48..64`: reserved (`0`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct HapticsCommand {
    pub large: u8,
    pub small: u8,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub slot: u8,
    pub flags: u8,
}

impl HapticsCommand {
    /// All-zero silent command.
    pub const ZERO: Self = Self {
        large: 0,
        small: 0,
        left_trigger: 0,
        right_trigger: 0,
        slot: HAPTICS_SLOT_NONE,
        flags: 0,
    };

    /// Returns `true` if trigger haptics are enabled in `flags`.
    #[inline]
    pub const fn triggers_enabled(self) -> bool {
        (self.flags & HAPTICS_FLAG_TRIGGERS_ENABLED) != 0
    }
}

/// Packs a [`HapticsCommand`] into a single `u64` for lock-free `AtomicU64` transfer.
#[inline]
pub const fn pack_haptics(cmd: HapticsCommand) -> u64 {
    (cmd.small as u64)
        | ((cmd.large as u64) << 8)
        | ((cmd.left_trigger as u64) << 16)
        | ((cmd.right_trigger as u64) << 24)
        | ((cmd.slot as u64) << 32)
        | ((cmd.flags as u64) << 40)
}

/// Unpacks a `u64` word back into a [`HapticsCommand`].
#[inline]
pub const fn unpack_haptics(word: u64) -> HapticsCommand {
    HapticsCommand {
        small: (word & 0xFF) as u8,
        large: ((word >> 8) & 0xFF) as u8,
        left_trigger: ((word >> 16) & 0xFF) as u8,
        right_trigger: ((word >> 24) & 0xFF) as u8,
        slot: ((word >> 32) & 0xFF) as u8,
        flags: ((word >> 40) & 0xFF) as u8,
    }
}

/// Pure, zero-allocation telemetry-driven trigger haptics synthesizer.
///
/// Computes independent `(left_trigger, right_trigger)` intensities in `0.0..=1.0` directly from
/// Forza Horizon's 60 Hz per-wheel slip and surface telemetry:
/// - **Left Trigger (`LT` / `L2`)**: front brake lockup / ABS feedback when braking hard.
/// - **Right Trigger (`RT` / `R2`)**: driven-wheel wheelspin under throttle, lightly textured by
///   curb/rumble-strip and rough surface contact.
pub struct TriggerHaptics;

impl TriggerHaptics {
    /// Synthesizes `(left_trigger, right_trigger)` intensities (`0.0..=1.0`) with zero allocations.
    #[inline]
    pub fn compute_triggers(
        tm: &Telemetry,
        brake: f32,
        accel: f32,
        drivetrain: Drivetrain,
        cfg: &ActiveConfig,
    ) -> (f32, f32) {
        if !cfg.trigger_haptics_enabled
            || !cfg.trigger_haptics_scale.is_finite()
            || cfg.trigger_haptics_scale <= 0.0
        {
            return (0.0, 0.0);
        }

        let scale = cfg.trigger_haptics_scale.clamp(0.0, 1.0);
        let speed = if tm.speed_mps.is_finite() {
            tm.speed_mps.max(0.0)
        } else {
            0.0
        };
        let brake_n = if brake.is_finite() {
            brake.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let accel_n = if accel.is_finite() {
            accel.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let front_left = finite_abs(tm.slip_ratio[0]);
        let front_right = finite_abs(tm.slip_ratio[1]);
        let rear_left = finite_abs(tm.slip_ratio[2]);
        let rear_right = finite_abs(tm.slip_ratio[3]);
        let front_max = front_left.max(front_right);
        let rear_max = rear_left.max(rear_right);

        // 1. Left Trigger (LT / L2): Front brake lockup / ABS pulse when braking while moving.
        let left_trigger = if brake_n > TRIGGER_BRAKE_THRESHOLD
            && speed >= TRIGGER_BRAKE_MIN_SPEED_MPS
        {
            if front_max > TRIGGER_SLIP_THRESHOLD {
                let excess = ((front_max - TRIGGER_SLIP_THRESHOLD) / TRIGGER_SLIP_SATURATION)
                    .clamp(0.0, 1.0);
                let pedal_weight = 0.35
                    + 0.65
                        * ((brake_n - TRIGGER_BRAKE_THRESHOLD) / (1.0 - TRIGGER_BRAKE_THRESHOLD))
                            .clamp(0.0, 1.0);
                (excess * pedal_weight * scale).clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        // 2. Right Trigger (RT / R2): Driven-wheel spin under throttle + subtle curb/surface accent.
        let right_trigger = if accel_n > TRIGGER_ACCEL_THRESHOLD {
            let driven_slip = match drivetrain {
                Drivetrain::Fwd => front_max,
                Drivetrain::Rwd | Drivetrain::Unknown => rear_max,
                Drivetrain::Awd => front_max.max(rear_max),
            };
            let spin = if driven_slip > TRIGGER_SLIP_THRESHOLD {
                let excess = ((driven_slip - TRIGGER_SLIP_THRESHOLD) / TRIGGER_SLIP_SATURATION)
                    .clamp(0.0, 1.0);
                let pedal_weight = 0.35
                    + 0.65
                        * ((accel_n - TRIGGER_ACCEL_THRESHOLD) / (1.0 - TRIGGER_ACCEL_THRESHOLD))
                            .clamp(0.0, 1.0);
                excess * pedal_weight
            } else {
                0.0
            };

            let texture = if speed >= TRIGGER_CURB_MIN_SPEED_MPS {
                let curb = if tm.rumble_strip_mask != 0 {
                    TRIGGER_CURB_ACCENT
                } else {
                    0.0
                };
                let surface_max = finite_non_neg(tm.surface_rumble[0])
                    .max(finite_non_neg(tm.surface_rumble[1]))
                    .max(finite_non_neg(tm.surface_rumble[2]))
                    .max(finite_non_neg(tm.surface_rumble[3]))
                    .min(1.0);
                let surface = surface_max * TRIGGER_SURFACE_ACCENT_MAX;
                curb.max(surface)
            } else {
                0.0
            };

            ((spin + texture) * scale).clamp(0.0, 1.0)
        } else {
            0.0
        };

        (left_trigger, right_trigger)
    }

    /// Convenience helper gated by live driving telemetry (`telemetry_alive && !in_menu`).
    #[inline]
    pub fn compute_live(
        tm: &Telemetry,
        drivetrain: Drivetrain,
        telemetry_alive: bool,
        cfg: &ActiveConfig,
    ) -> (f32, f32) {
        if !telemetry_alive {
            return (0.0, 0.0);
        }
        Self::compute_triggers(tm, tm.brake, tm.accel, drivetrain, cfg)
    }
}

#[inline]
fn finite_abs(v: f32) -> f32 {
    if v.is_finite() { v.abs() } else { 0.0 }
}

#[inline]
fn finite_non_neg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Quantizes an 8-bit motor intensity (`0..=255`) in integer arithmetic to 32 levels
/// (`HAPTICS_QUANT_SHIFT = 3`) with physical stiction floor (`HAPTICS_MOTOR_FLOOR_U8 = 8`).
///
/// Maps `0..8 -> 0`, `255 -> 255`, and intermediate values evenly across 31 active steps
/// with zero floating-point operations.
#[inline]
pub const fn quantize_motor_u8(raw: u8) -> u8 {
    if raw < HAPTICS_MOTOR_FLOOR_U8 {
        return 0;
    }
    if raw >= 248 {
        return 255;
    }
    let step = 1u16 << HAPTICS_QUANT_SHIFT;
    let rounded = ((raw as u16) + (step >> 1)) & !(step - 1);
    if rounded >= 248 { 255 } else { rounded as u8 }
}

/// 4-channel integer-native haptic output payload ready for hardware dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShapedHaptics {
    pub left: u8,
    pub right: u8,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl ShapedHaptics {
    /// Converts all 4 quantized integer channels to normalized `0.0..=1.0` floats.
    #[inline]
    pub fn as_normalized(self) -> (f32, f32, f32, f32) {
        const INV_255: f32 = 1.0 / 255.0;
        (
            f32::from(self.left) * INV_255,
            f32::from(self.right) * INV_255,
            f32::from(self.left_trigger) * INV_255,
            f32::from(self.right_trigger) * INV_255,
        )
    }

    /// Returns `true` when all four channels are zero.
    #[inline]
    pub const fn is_silent(self) -> bool {
        self.left == 0 && self.right == 0 && self.left_trigger == 0 && self.right_trigger == 0
    }
}

/// Integer-native 4-channel haptic rate-shaper with 25 Hz steady-state cap, 32-level
/// quantization, 16 ms fast-edge onset/release path, and zero-latency all-zero silence.
///
/// Compared to fixed low-rate floating-point gating, this shaper:
/// - Delivers 2x finer resolution (32 levels) and 2x faster steady cadence (25 Hz / 40 ms),
/// - Dispatches sharp onset impulses (e.g., sudden ABS lockup or curb hit >= 25% from zero)
///   after just 1 Forza frame (16 ms) for crisp tactile transient response,
/// - Immediately dispatches all-zero silence with zero delay so motors and adaptive triggers
///   never stay latched,
/// - Emits zero USB/WinRT traffic when channels change by less than `HAPTICS_CHANGE_DELTA_U8`.
#[derive(Debug, Clone, Copy, Default)]
pub struct HapticsShaper {
    last_sent_ns: u64,
    last: ShapedHaptics,
    has_sent: bool,
}

impl HapticsShaper {
    /// Creates a new shaper in the silent state.
    pub const fn new() -> Self {
        Self {
            last_sent_ns: 0,
            last: ShapedHaptics {
                left: 0,
                right: 0,
                left_trigger: 0,
                right_trigger: 0,
            },
            has_sent: false,
        }
    }

    /// Resets internal shaper state (e.g., after controller swap or explicit silence).
    pub fn reset(&mut self) {
        self.last_sent_ns = 0;
        self.last = ShapedHaptics::default();
        self.has_sent = false;
    }

    /// Evaluates raw `u8` channels `(left, right, left_trigger, right_trigger)` at monotonic
    /// timestamp `now_ns` and returns `Some(ShapedHaptics)` only when hardware should be updated.
    #[inline]
    pub fn update(
        &mut self,
        left: u8,
        right: u8,
        left_trigger: u8,
        right_trigger: u8,
        now_ns: u64,
    ) -> Option<ShapedHaptics> {
        let next = ShapedHaptics {
            left: quantize_motor_u8(left),
            right: quantize_motor_u8(right),
            left_trigger: quantize_motor_u8(left_trigger),
            right_trigger: quantize_motor_u8(right_trigger),
        };

        // 1. All-zero silence always bypasses rate limiting immediately so hardware never sticks.
        if next.is_silent() {
            if !self.last.is_silent() {
                self.last = next;
                self.last_sent_ns = now_ns;
                self.has_sent = true;
                return Some(next);
            }
            return None;
        }

        // 2. First active report always dispatches immediately.
        if !self.has_sent {
            self.last = next;
            self.last_sent_ns = now_ns;
            self.has_sent = true;
            return Some(next);
        }

        let elapsed = now_ns.saturating_sub(self.last_sent_ns);
        let sharp_onset = (self.last.left == 0 && next.left >= HAPTICS_SHARP_ONSET_U8)
            || (self.last.right == 0 && next.right >= HAPTICS_SHARP_ONSET_U8)
            || (self.last.left_trigger == 0 && next.left_trigger >= HAPTICS_SHARP_ONSET_U8)
            || (self.last.right_trigger == 0 && next.right_trigger >= HAPTICS_SHARP_ONSET_U8);
        let channel_released = (self.last.left_trigger != 0 && next.left_trigger == 0)
            || (self.last.right_trigger != 0 && next.right_trigger == 0);

        // 3. Fast-edge path: sharp onset or trigger release passes after 16 ms guard.
        if (sharp_onset || channel_released) && elapsed >= HAPTICS_FAST_EDGE_INTERVAL_NS {
            self.last = next;
            self.last_sent_ns = now_ns;
            return Some(next);
        }

        // 4. Steady-state 25 Hz rate cap + integer change deadband.
        if elapsed < HAPTICS_STEADY_INTERVAL_NS {
            return None;
        }

        let delta = next
            .left
            .abs_diff(self.last.left)
            .max(next.right.abs_diff(self.last.right))
            .max(next.left_trigger.abs_diff(self.last.left_trigger))
            .max(next.right_trigger.abs_diff(self.last.right_trigger));

        if delta >= HAPTICS_CHANGE_DELTA_U8 || channel_released {
            self.last = next;
            self.last_sent_ns = now_ns;
            return Some(next);
        }

        None
    }
}
