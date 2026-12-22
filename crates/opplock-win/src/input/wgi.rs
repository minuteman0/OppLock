//! Native `WinRT` `Windows.Gaming.Input` backend for Xbox One / Series Impulse Triggers.
//!
//! Uses `Windows::Gaming::Input::Gamepad::SetVibration` (`LeftMotor`, `RightMotor`,
//! `LeftTrigger`, `RightTrigger`) with zero proprietary kernel drivers and zero runtime
//! subprocesses. When no Impulse-Trigger-capable gamepad is present (e.g., Xbox 360, 8BitDo,
//! or generic `XInput` pads), callers fall back cleanly to `XInputSetState`.

#![allow(unsafe_code)]

use std::cell::Cell;

use windows::Gaming::Input::{Gamepad, GamepadVibration, RawGameController};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

use crate::error::{WinError, WinResult};
use crate::input::hid::VID_MICROSOFT;

/// Standard Xbox 360 wired controller PID (also emulated by `ViGEmBus`), which has NO
/// Impulse Triggers and must always be skipped by WGI attachment.
pub const PID_XBOX_360_CONTROLLER: u16 = 0x028E;

thread_local! {
    static WINRT_INITIALIZED: Cell<bool> = const { Cell::new(false) };
}

/// Ensures the `WinRT` multithreaded apartment is initialized once on the current thread.
fn ensure_winrt_mta() -> WinResult<()> {
    WINRT_INITIALIZED.with(|flag| {
        if flag.get() {
            return Ok(());
        }
        // SAFETY: `RoInitialize(RO_INIT_MULTITHREADED)` is safe to invoke on any worker thread.
        let res = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        match res {
            Ok(()) => {
                flag.set(true);
                Ok(())
            }
            Err(err) if err.code() == RPC_E_CHANGED_MODE => {
                // Thread already initialized COM/WinRT in another apartment (e.g., STA); still usable.
                flag.set(true);
                Ok(())
            }
            Err(err) => Err(WinError::Win32 {
                api: "RoInitialize(RO_INIT_MULTITHREADED)",
                code: err.code().0 as u32,
                message: err.message(),
            }),
        }
    })
}

/// Returns `true` if `(vid, pid)` matches an Xbox 360 controller (including `ViGEmBus` virtual pads).
#[inline]
pub const fn is_vigem_xbox360_vid_pid(vid: u16, pid: u16) -> bool {
    vid == VID_MICROSOFT && pid == PID_XBOX_360_CONTROLLER
}

/// Returns `true` if `(vid, pid)` is a physical Xbox One / Series controller with Impulse Triggers.
#[inline]
pub const fn is_xbox_impulse_trigger_vid_pid(vid: u16, pid: u16) -> bool {
    matches!(
        (vid, pid),
        (
            VID_MICROSOFT,
            0x02D1
                | 0x02DD
                | 0x02E0
                | 0x02E3
                | 0x02EA
                | 0x02FD
                | 0x02FF
                | 0x0B00
                | 0x0B05
                | 0x0B12
                | 0x0B13
                | 0x0B20
                | 0x0B22
        )
    )
}

/// Clamps a normalized motor intensity (`0.0..=1.0`) to a finite `f64` for `GamepadVibration`.
#[inline]
pub fn clamp_wgi_motor(v: f32) -> f64 {
    if v.is_finite() {
        f64::from(v.clamp(0.0, 1.0))
    } else {
        0.0
    }
}

/// Active `WinRT` `Windows.Gaming.Input.Gamepad` handle for 4-motor Xbox Impulse Triggers output.
pub struct WgiGamepadSink {
    gamepad: Gamepad,
    vendor_id: u16,
    product_id: u16,
}

impl WgiGamepadSink {
    /// Attempts to attach to a connected physical Xbox One / Series controller via
    /// `Windows.Gaming.Input`.
    ///
    /// Always skips `ViGEmBus` / Xbox 360 virtual controllers (`0x045E:0x028E`). Returns `Ok(None)`
    /// if no Impulse-Trigger-capable controller is currently exposed by `WinRT`.
    pub fn try_attach() -> WinResult<Option<Self>> {
        ensure_winrt_mta()?;

        let gamepads = Gamepad::Gamepads().map_err(|err| WinError::Win32 {
            api: "Gamepad::Gamepads",
            code: err.code().0 as u32,
            message: err.message(),
        })?;

        let count = gamepads.Size().unwrap_or(0);
        for idx in 0..count {
            let Ok(gp) = gamepads.GetAt(idx) else {
                continue;
            };
            let Ok(raw) = RawGameController::FromGameController(&gp) else {
                continue;
            };
            let vid = raw.HardwareVendorId().unwrap_or(0);
            let pid = raw.HardwareProductId().unwrap_or(0);

            if is_vigem_xbox360_vid_pid(vid, pid) {
                continue;
            }
            if is_xbox_impulse_trigger_vid_pid(vid, pid) {
                return Ok(Some(Self {
                    gamepad: gp,
                    vendor_id: vid,
                    product_id: pid,
                }));
            }
        }

        Ok(None)
    }

    /// USB Vendor ID and Product ID of the attached `WinRT` gamepad.
    #[inline]
    pub const fn vid_pid(&self) -> (u16, u16) {
        (self.vendor_id, self.product_id)
    }

    /// Dispatches all four normalized vibration channels (`0.0..=1.0`) to the Xbox One / Series
    /// controller (`LeftMotor`, `RightMotor`, `LeftTrigger`, `RightTrigger`). Zero heap allocations.
    #[inline]
    pub fn set_vibration(
        &self,
        left_motor: f32,
        right_motor: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> WinResult<()> {
        let vib = GamepadVibration {
            LeftMotor: clamp_wgi_motor(left_motor),
            RightMotor: clamp_wgi_motor(right_motor),
            LeftTrigger: clamp_wgi_motor(left_trigger),
            RightTrigger: clamp_wgi_motor(right_trigger),
        };
        self.gamepad
            .SetVibration(vib)
            .map_err(|err| WinError::Win32 {
                api: "Gamepad::SetVibration",
                code: err.code().0 as u32,
                message: err.message(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgi_vid_pid_classification_recognizes_xbox_one_series_and_excludes_vigem_360() {
        assert!(is_vigem_xbox360_vid_pid(VID_MICROSOFT, 0x028E));
        assert!(!is_xbox_impulse_trigger_vid_pid(VID_MICROSOFT, 0x028E));

        for pid in [0x02D1, 0x02EA, 0x02FD, 0x0B00, 0x0B12, 0x0B13, 0x0B20] {
            assert!(
                is_xbox_impulse_trigger_vid_pid(VID_MICROSOFT, pid),
                "expected Microsoft PID 0x{pid:04X} to support Impulse Triggers"
            );
        }

        assert!(!is_xbox_impulse_trigger_vid_pid(0x054C, 0x0CE6)); // DualSense
        assert!(!is_xbox_impulse_trigger_vid_pid(0x2DC8, 0x3106)); // 8BitDo
    }

    #[test]
    fn clamp_wgi_motor_bounds_and_handles_nan() {
        assert_eq!(clamp_wgi_motor(0.0), 0.0);
        assert_eq!(clamp_wgi_motor(0.5), 0.5);
        assert_eq!(clamp_wgi_motor(1.0), 1.0);
        assert_eq!(clamp_wgi_motor(-0.5), 0.0);
        assert_eq!(clamp_wgi_motor(2.0), 1.0);
        assert_eq!(clamp_wgi_motor(f32::NAN), 0.0);
        assert_eq!(clamp_wgi_motor(f32::INFINITY), 0.0);
    }

    #[test]
    fn wgi_try_attach_never_panics_without_hardware() {
        let _ = WgiGamepadSink::try_attach();
    }
}
