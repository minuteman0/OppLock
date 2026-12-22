//! Native Windows `XInput` gamepad reader, rumble writer, and slot enumerator.

#![allow(unsafe_code)]

use opplock_core::RawGamepadInput;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState, XInputSetState,
};

use crate::error::{WinError, WinResult};

/// Maximum number of `XInput` user slots (`0..4`).
pub const MAX_XINPUT_SLOTS: u32 = 4;

/// Converts a Win32 [`XINPUT_GAMEPAD`] struct into a [`RawGamepadInput`].
#[inline]
pub const fn xinput_gamepad_to_raw(gp: &XINPUT_GAMEPAD) -> RawGamepadInput {
    RawGamepadInput {
        buttons: gp.wButtons.0,
        thumb_lx: gp.sThumbLX,
        thumb_ly: gp.sThumbLY,
        thumb_rx: gp.sThumbRX,
        thumb_ry: gp.sThumbRY,
        left_trigger: gp.bLeftTrigger,
        right_trigger: gp.bRightTrigger,
    }
}

/// Polls an `XInput` slot (`0..=3`) with zero heap allocations.
///
/// Returns `None` if `slot >= 4` or the controller is disconnected.
#[inline]
pub fn poll_slot(slot: u32) -> Option<RawGamepadInput> {
    if slot >= MAX_XINPUT_SLOTS {
        return None;
    }
    let mut state = XINPUT_STATE::default();
    // SAFETY: `state` is a valid aligned stack struct; `XInputGetState` validates `slot`.
    let rc = unsafe { XInputGetState(slot, &raw mut state) };
    if rc == ERROR_SUCCESS.0 {
        Some(xinput_gamepad_to_raw(&state.Gamepad))
    } else {
        None
    }
}

/// Scales normalized `(left, right)` motor speeds (`0.0..=1.0`) into `XInput` `u16` motor values.
#[inline]
pub fn scale_xinput_motor(norm: f32) -> u16 {
    if !norm.is_finite() {
        return 0;
    }
    (norm.clamp(0.0, 1.0) * 65535.0).round() as u16
}

/// Writes rumble motor speeds (`0.0..=1.0`) to an `XInput` slot (`0..=3`). Zero heap allocations.
#[inline]
pub fn set_rumble_slot(slot: u32, left: f32, right: f32) -> WinResult<()> {
    if slot >= MAX_XINPUT_SLOTS {
        return Err(WinError::Invalid(format!("invalid XInput slot {slot}")));
    }
    let vibration = XINPUT_VIBRATION {
        wLeftMotorSpeed: scale_xinput_motor(left),
        wRightMotorSpeed: scale_xinput_motor(right),
    };
    // SAFETY: `vibration` is a valid stack struct.
    let rc = unsafe { XInputSetState(slot, &raw const vibration) };
    if rc == ERROR_SUCCESS.0 {
        Ok(())
    } else {
        Err(WinError::from_win32_code("XInputSetState", rc))
    }
}

/// Returns `true` if the given `XInput` slot currently responds to `XInputGetState`.
#[inline]
pub fn is_slot_connected(slot: u32) -> bool {
    poll_slot(slot).is_some()
}

/// Probes all 4 `XInput` slots and returns a fixed `[bool; 4]` connectivity mask (zero allocs).
pub fn enumerate_xinput_slots() -> [bool; 4] {
    [
        is_slot_connected(0),
        is_slot_connected(1),
        is_slot_connected(2),
        is_slot_connected(3),
    ]
}

/// Returns the connected `XInput` slot indices (`0..=3`), optionally skipping an excluded slot
/// (such as `OppLock`'s own `ViGEmBus` virtual controller).
pub fn connected_slots(exclude_slot: Option<u32>) -> Vec<u32> {
    let mask = enumerate_xinput_slots();
    let mut slots = Vec::with_capacity(4);
    for (idx, connected) in mask.into_iter().enumerate() {
        let slot = idx as u32;
        if connected && exclude_slot != Some(slot) {
            slots.push(slot);
        }
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_xinput_motor_clamps_and_handles_nan() {
        assert_eq!(scale_xinput_motor(0.0), 0);
        assert_eq!(scale_xinput_motor(1.0), 65535);
        assert_eq!(scale_xinput_motor(0.5), 32768);
        assert_eq!(scale_xinput_motor(-1.0), 0);
        assert_eq!(scale_xinput_motor(2.5), 65535);
        assert_eq!(scale_xinput_motor(f32::NAN), 0);
    }

    #[test]
    fn invalid_slot_returns_none_or_err() {
        assert_eq!(poll_slot(4), None);
        assert_eq!(poll_slot(99), None);
        assert!(set_rumble_slot(4, 0.0, 0.0).is_err());
    }

    #[test]
    fn enumerate_xinput_slots_never_panics() {
        let _slots = enumerate_xinput_slots();
    }
}
