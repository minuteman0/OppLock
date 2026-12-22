//! Zero-latency edge glitch filtering, stick normalization, C1-smooth game deadzone
//! compensation, and virtual gamepad report assembly.

use crate::config::{ActiveConfig, SharedPadPolicy};
use crate::constants::{BUTTON_GLITCH_FILTER_NS, STICK_DZ};

/// Raw controller sample captured from a physical `XInput` or HID gamepad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct RawGamepadInput {
    pub buttons: u16,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

/// Virtual Xbox 360 gamepad output report dispatched to `ViGEmBus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct GamepadReport {
    pub buttons: u16,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl GamepadReport {
    /// Returns a completely zeroed / neutral virtual Xbox 360 report.
    #[inline]
    pub const fn neutral() -> Self {
        Self {
            buttons: 0,
            thumb_lx: 0,
            thumb_ly: 0,
            thumb_rx: 0,
            thumb_ry: 0,
            left_trigger: 0,
            right_trigger: 0,
        }
    }
}

/// Normalizes a raw `i16` stick axis into `[-1.0, 1.0]` with a rescaled inner deadzone (`STICK_DZ`).
#[inline]
pub fn normalize_stick_i16(raw: i16) -> f32 {
    let x = (f32::from(raw) / 32767.0).clamp(-1.0, 1.0);
    let ax = x.abs();
    if ax <= STICK_DZ {
        0.0
    } else {
        x.signum() * ((ax - STICK_DZ) / (1.0 - STICK_DZ))
    }
}

/// Applies Forza inner steering deadzone compensation (`game_dz_frac in 0.0..=0.25`) using a
/// C1-continuous Hermite smoothstep ramp across `|out_x| in [0.0, 0.03]`.
///
/// This guarantees zero discontinuous jumps around center while mapping active steering inputs
/// (`|out_x| >= 0.03`) cleanly into `[dz, 1.0]`.
#[inline]
pub fn apply_game_deadzone(out_x: f32, game_dz_frac: f32) -> f32 {
    if !out_x.is_finite() {
        return 0.0;
    }
    let clamped = out_x.clamp(-1.0, 1.0);
    let ax = clamped.abs();
    if ax <= 1e-4 {
        return 0.0;
    }
    let dz = if game_dz_frac.is_finite() {
        game_dz_frac.clamp(0.0, 0.25)
    } else {
        0.0
    };
    if dz <= 0.0 {
        return clamped;
    }
    let t = (ax / 0.03).min(1.0);
    let smooth = t * t * (3.0 - 2.0 * t);
    let dz_eff = dz * smooth;
    (dz_eff + (1.0 - dz_eff) * ax)
        .copysign(clamped)
        .clamp(-1.0, 1.0)
}

/// Converts a normalized steering output in `[-1.0, 1.0]` with `game_dz` compensation into `i16`.
#[inline]
pub fn steer_to_i16(out_x: f32, game_dz_frac: f32) -> i16 {
    let compensated = apply_game_deadzone(out_x, game_dz_frac);
    (compensated * 32767.0).round().clamp(-32767.0, 32767.0) as i16
}

/// Stateful per-bit switch bounce filter and virtual controller report assembler.
///
/// Uses a zero-latency leading-edge glitch filter (20 ms per-bit lockout after a state change)
/// so genuine button presses register on the very first control tick while contact bounce is
/// rejected without polling overhead (`0` iterations when buttons are steady).
#[derive(Debug, Clone, Copy, Default)]
pub struct ButtonRouter {
    lockout_until_ns: [u64; 16],
    filtered_buttons: u16,
}

impl ButtonRouter {
    /// Creates a new router with all buttons released.
    pub const fn new() -> Self {
        Self {
            lockout_until_ns: [0; 16],
            filtered_buttons: 0,
        }
    }

    /// Resets per-bit switch bounce timers and latched button state.
    pub fn reset(&mut self) {
        self.lockout_until_ns = [0; 16];
        self.filtered_buttons = 0;
    }

    /// Current glitch-filtered button bitmask.
    #[inline]
    pub const fn filtered_buttons(&self) -> u16 {
        self.filtered_buttons
    }

    /// Updates per-bit 20 ms switch bounce lockout (`0` loop iterations when unchanged).
    #[inline]
    fn filter_buttons(&mut self, raw_buttons: u16, now_ns: u64) -> u16 {
        let mut changed = raw_buttons ^ self.filtered_buttons;
        while changed != 0 {
            let bit = changed.trailing_zeros() as usize;
            changed &= changed - 1;
            if now_ns >= self.lockout_until_ns[bit] {
                self.filtered_buttons ^= 1u16 << bit;
                self.lockout_until_ns[bit] = now_ns.saturating_add(BUTTON_GLITCH_FILTER_NS);
            }
        }
        self.filtered_buttons
    }

    /// Assembles the virtual Xbox 360 [`GamepadReport`] for the current tick.
    ///
    /// - When `cfg.physical_pad_cloaked` is `true` (`HidHide` active), forwards all axes,
    ///   triggers, and filtered buttons while substituting Virtual FFB steering on `thumb_lx`.
    /// - When `cfg.physical_pad_cloaked` is `false` (both physical and virtual pads visible to
    ///   the game), keeps the virtual pad neutral in game menus and applies [`SharedPadPolicy`]
    ///   while actively driving so physical button presses never conflict with the virtual pad.
    #[inline]
    pub fn build_report(
        &mut self,
        raw: RawGamepadInput,
        steer_x: f32,
        in_menu: bool,
        cfg: &ActiveConfig,
        now_ns: u64,
    ) -> GamepadReport {
        let buttons = self.filter_buttons(raw.buttons, now_ns);

        if cfg.physical_pad_cloaked {
            return GamepadReport {
                buttons,
                thumb_lx: steer_to_i16(steer_x, cfg.game_dz_frac),
                thumb_ly: raw.thumb_ly,
                thumb_rx: raw.thumb_rx,
                thumb_ry: raw.thumb_ry,
                left_trigger: raw.left_trigger,
                right_trigger: raw.right_trigger,
            };
        }

        // Uncloaked co-existence: keep virtual pad completely neutral inside game menus so
        // physical navigation inputs are never duplicated or contested.
        if in_menu {
            return GamepadReport::neutral();
        }

        let thumb_lx = steer_to_i16(steer_x, cfg.game_dz_frac);
        let selected = buttons & cfg.passthrough_mask;
        let unselected = buttons & !cfg.passthrough_mask;

        let out_buttons = match cfg.shared_pad_policy {
            SharedPadPolicy::SteerOnly => 0,
            SharedPadPolicy::ForwardSelected => {
                if unselected != 0 {
                    0
                } else {
                    selected
                }
            }
            SharedPadPolicy::ForwardUnconditional => selected,
        };

        GamepadReport {
            buttons: out_buttons,
            thumb_lx,
            thumb_ly: 0,
            thumb_rx: 0,
            thumb_ry: 0,
            left_trigger: 0,
            right_trigger: 0,
        }
    }
}
