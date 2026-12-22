//! Static-dispatch physical gamepad input abstraction (`XInput`, `WinRT` `WGI`, and native `hidapi`).

pub mod hid;
pub mod wgi;
pub mod xinput;

use opplock_core::{InputBackend, RawGamepadInput};

use crate::error::WinResult;
use crate::input::hid::NativeHidPad;

/// Static enum representing the active physical controller source (no `dyn Trait` vtable).
pub enum PadSource {
    /// No physical controller attached.
    None,
    /// Native Windows `XInput` user slot (`0..=3`).
    XInput { slot: u32 },
    /// Native `hidapi` controller (Xbox HID, `DualShock` 4, `DualSense`).
    Hid(Box<NativeHidPad>),
}

impl PadSource {
    /// Returns `true` if a physical controller backend is currently attached.
    #[inline]
    pub const fn is_attached(&self) -> bool {
        !matches!(self, Self::None)
    }

    /// Active [`InputBackend`] if a controller is attached.
    #[inline]
    pub const fn backend(&self) -> Option<InputBackend> {
        match self {
            Self::None => None,
            Self::XInput { .. } => Some(InputBackend::XInput),
            Self::Hid(_) => Some(InputBackend::Hid),
        }
    }

    /// Active `XInput` slot index when using the `XInput` backend.
    #[inline]
    pub const fn xinput_slot(&self) -> Option<u32> {
        match self {
            Self::XInput { slot } => Some(*slot),
            Self::None | Self::Hid(_) => None,
        }
    }

    /// Returns `true` if a native HID pad has reported a transport disconnect error.
    #[inline]
    pub const fn is_hid_disconnected(&self) -> bool {
        match self {
            Self::Hid(pad) => pad.is_disconnected(),
            Self::None | Self::XInput { .. } => false,
        }
    }

    /// Polls the latest raw gamepad sample. Strictly zero heap allocations.
    #[inline]
    pub fn poll(&mut self) -> Option<RawGamepadInput> {
        match self {
            Self::None => None,
            Self::XInput { slot } => xinput::poll_slot(*slot),
            Self::Hid(pad) => pad.poll(),
        }
    }

    /// Dispatches normalized `(left, right)` rumble motor speeds (`0.0..=1.0`). Zero allocations.
    #[inline]
    pub fn set_rumble(&mut self, left: f32, right: f32) -> WinResult<()> {
        match self {
            Self::None => Ok(()),
            Self::XInput { slot } => xinput::set_rumble_slot(*slot, left, right),
            Self::Hid(pad) => pad.set_rumble(left, right),
        }
    }

    /// Dispatches 4-channel normalized haptics `(left, right, left_trigger, right_trigger)`.
    #[inline]
    pub fn set_haptics(
        &mut self,
        left: f32,
        right: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> WinResult<()> {
        match self {
            Self::None => Ok(()),
            Self::XInput { slot } => xinput::set_rumble_slot(*slot, left, right),
            Self::Hid(pad) => pad.set_haptics(left, right, left_trigger, right_trigger),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_source_none_is_inert() {
        let mut src = PadSource::None;
        assert!(!src.is_attached());
        assert_eq!(src.backend(), None);
        assert_eq!(src.xinput_slot(), None);
        assert_eq!(src.poll(), None);
        src.set_rumble(0.5, 0.5).expect("none rumble is no-op");
    }
}
