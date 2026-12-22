//! Virtual Xbox 360 gamepad (`ViGEmBus`) with deterministic slot/instance capture
//! and lock-free rumble notification forwarding.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_utils::CachePadded;
use opplock_core::GamepadReport;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

use crate::devnode::enumerate_all_hid_gamepad_instances;
use crate::error::WinResult;
use crate::input::xinput::{MAX_XINPUT_SLOTS, enumerate_xinput_slots, poll_slot};

/// Harmless sub-deadzone right-stick signature (~0.5% deflection) used briefly during
/// startup to identify our exact `ViGEmBus` `XInput` user slot with 100% certainty.
const PROBE_THUMB_RX: i16 = 137;
const PROBE_THUMB_RY: i16 = -211;

/// Packs `(large_motor, small_motor)` rumble bytes into a single `u32` for lock-free atomics.
#[inline]
pub const fn pack_rumble(large_motor: u8, small_motor: u8) -> u32 {
    ((large_motor as u32) << 8) | (small_motor as u32)
}

/// Unpacks `(large_motor, small_motor)` rumble bytes from a packed `u32`.
#[inline]
pub const fn unpack_rumble(packed: u32) -> (u8, u8) {
    (((packed >> 8) & 0xFF) as u8, (packed & 0xFF) as u8)
}

/// Converts a core [`GamepadReport`] into a `vigem-client` [`XGamepad`] with zero allocations.
#[inline]
pub const fn report_to_xgamepad(report: &GamepadReport) -> XGamepad {
    XGamepad {
        buttons: XButtons {
            raw: report.buttons,
        },
        left_trigger: report.left_trigger,
        right_trigger: report.right_trigger,
        thumb_lx: report.thumb_lx,
        thumb_ly: report.thumb_ly,
        thumb_rx: report.thumb_rx,
        thumb_ry: report.thumb_ry,
    }
}

/// Emulated wired Xbox 360 controller backed by Nefarius `ViGEmBus`.
///
/// Game vibration notifications are received on a dedicated notification thread and written
/// lock-free (`Ordering::Relaxed`) into `rumble_state` with zero allocations per notification.
pub struct VirtualXboxPad {
    target: Xbox360Wired<Client>,
    rumble_state: Arc<CachePadded<AtomicU32>>,
    notif_thread: Option<JoinHandle<()>>,
    user_index: Option<u32>,
    virtual_instance_ids: Vec<String>,
}

impl VirtualXboxPad {
    /// Connects to `ViGEmBus`, plugs in a virtual Xbox 360 pad, waits until ready, identifies
    /// its true `XInput` user slot via an active signature probe, records any newly spawned
    /// HID instance IDs synchronously, and attaches the lock-free rumble notification listener.
    pub fn connect(rumble_state: Arc<CachePadded<AtomicU32>>) -> WinResult<Self> {
        let pre_slots = enumerate_xinput_slots();
        let pre_hid = enumerate_all_hid_gamepad_instances().unwrap_or_default();

        let client = Client::connect()?;
        let mut target = Xbox360Wired::new(client, TargetId::XBOX360_WIRED);
        target.plugin()?;
        target.wait_ready()?;

        let user_index = detect_virtual_xinput_slot(&mut target, pre_slots);
        let post_hid = enumerate_all_hid_gamepad_instances().unwrap_or_default();
        let virtual_instance_ids: Vec<String> = post_hid
            .into_iter()
            .filter(|id| !pre_hid.iter().any(|prev| prev.eq_ignore_ascii_case(id)))
            .collect();

        let notif_thread = match target.request_notification() {
            Ok(req) => {
                let sink = Arc::clone(&rumble_state);
                Some(req.spawn_thread(move |_req, notif| {
                    // Hot path: strictly zero allocations, zero locks, Relaxed single-word store.
                    sink.store(
                        pack_rumble(notif.large_motor, notif.small_motor),
                        Ordering::Relaxed,
                    );
                }))
            }
            Err(_) => None,
        };

        Ok(Self {
            target,
            rumble_state,
            notif_thread,
            user_index,
            virtual_instance_ids,
        })
    }

    /// Connects to `ViGEmBus` using a freshly allocated `CachePadded<AtomicU32>` rumble channel.
    pub fn connect_default() -> WinResult<Self> {
        Self::connect(Arc::new(CachePadded::new(AtomicU32::new(0))))
    }

    /// Returns any HID device instance IDs that appeared synchronously during this virtual pad's
    /// plugin sequence (defense-in-depth exclusion list for `HidHide`).
    #[inline]
    pub fn virtual_instance_ids(&self) -> &[String] {
        &self.virtual_instance_ids
    }

    /// Submits a [`GamepadReport`] to the virtual Xbox 360 controller. Zero heap allocations.
    #[inline]
    pub fn update(&mut self, report: &GamepadReport) -> WinResult<()> {
        let gp = report_to_xgamepad(report);
        self.target.update(&gp)?;
        Ok(())
    }

    /// Submits a completely neutral (centered, no buttons/triggers) report.
    #[inline]
    pub fn reset_neutral(&mut self) -> WinResult<()> {
        self.update(&GamepadReport::neutral())
    }

    /// Returns the verified `XInput` user index (`0..=3`) if available.
    pub fn user_index(&mut self) -> Option<u32> {
        if self.user_index.is_none() {
            self.user_index = probe_virtual_slot_by_signature(&mut self.target)
                .or_else(|| self.target.get_user_index().ok());
        }
        self.user_index
    }

    /// Shared lock-free rumble atomic written by the `ViGEmBus` notification thread.
    #[inline]
    pub fn rumble_atomic(&self) -> &Arc<CachePadded<AtomicU32>> {
        &self.rumble_state
    }

    /// Latest `(large_motor, small_motor)` rumble intensities reported by the game.
    #[inline]
    pub fn latest_rumble(&self) -> (u8, u8) {
        unpack_rumble(self.rumble_state.load(Ordering::Relaxed))
    }
}

impl Drop for VirtualXboxPad {
    fn drop(&mut self) {
        let _ = self.reset_neutral();
        self.rumble_state.store(0, Ordering::Relaxed);
        // Unplugging aborts any pending ViGEm notification IOCTL so `notif_thread` exits cleanly.
        let _ = self.target.unplug();
        if let Some(handle) = self.notif_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Identifies the exact `XInput` slot (`0..=3`) assigned to our newly plugged `ViGEmBus` pad.
fn detect_virtual_xinput_slot(
    target: &mut Xbox360Wired<Client>,
    pre_slots: [bool; 4],
) -> Option<u32> {
    for _ in 0..25 {
        if let Some(slot) = probe_virtual_slot_by_signature(target) {
            return Some(slot);
        }

        let now_slots = enumerate_xinput_slots();
        let mut newly_added: Option<u32> = None;
        let mut new_count = 0u32;
        for (idx, (&was, &now)) in pre_slots.iter().zip(now_slots.iter()).enumerate() {
            if !was && now {
                newly_added = Some(idx as u32);
                new_count += 1;
            }
        }
        if new_count == 1 {
            return newly_added;
        }

        thread::sleep(Duration::from_millis(20));
    }

    target.get_user_index().ok()
}

/// Briefly writes a sub-deadzone right-stick signature (`thumb_rx = 137, thumb_ry = -211`) to
/// `target`, scans all 4 `XInput` slots for that exact signature, and immediately restores neutral.
fn probe_virtual_slot_by_signature(target: &mut Xbox360Wired<Client>) -> Option<u32> {
    let probe_report = GamepadReport {
        thumb_rx: PROBE_THUMB_RX,
        thumb_ry: PROBE_THUMB_RY,
        ..GamepadReport::neutral()
    };
    let neutral = report_to_xgamepad(&GamepadReport::neutral());

    if target.update(&report_to_xgamepad(&probe_report)).is_err() {
        return None;
    }
    thread::sleep(Duration::from_millis(8));

    let mut matched = None;
    for slot in 0..MAX_XINPUT_SLOTS {
        if let Some(sample) = poll_slot(slot)
            && sample.thumb_rx == PROBE_THUMB_RX
            && sample.thumb_ry == PROBE_THUMB_RY
        {
            matched = Some(slot);
            break;
        }
    }

    let _ = target.update(&neutral);
    matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use opplock_core::constants::{XINPUT_A, XINPUT_LB};

    #[test]
    fn pack_and_unpack_rumble_roundtrip() {
        for (large, small) in [(0u8, 0u8), (255, 0), (0, 255), (128, 64), (255, 255)] {
            let packed = pack_rumble(large, small);
            assert_eq!(unpack_rumble(packed), (large, small));
        }
    }

    #[test]
    fn report_to_xgamepad_maps_all_fields() {
        let report = GamepadReport {
            buttons: XINPUT_A | XINPUT_LB,
            thumb_lx: -12345,
            thumb_ly: 23456,
            thumb_rx: -32767,
            thumb_ry: 32767,
            left_trigger: 99,
            right_trigger: 200,
        };
        let gp = report_to_xgamepad(&report);
        assert_eq!(gp.buttons.raw, XINPUT_A | XINPUT_LB);
        assert_eq!(gp.thumb_lx, -12345);
        assert_eq!(gp.thumb_ly, 23456);
        assert_eq!(gp.thumb_rx, -32767);
        assert_eq!(gp.thumb_ry, 32767);
        assert_eq!(gp.left_trigger, 99);
        assert_eq!(gp.right_trigger, 200);
    }

    #[test]
    #[ignore = "requires live ViGEmBus driver installed on Windows"]
    fn live_vigem_smoke_test() {
        let mut pad = VirtualXboxPad::connect_default().expect("connect ViGEmBus");
        pad.reset_neutral().expect("submit neutral report");
        let _slot = pad.user_index();
    }
}
