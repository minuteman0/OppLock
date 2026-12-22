//! Dedicated physical controller rumble & trigger haptics thread driven by
//! [`HapticsShaper`] (25 Hz steady-state cap, 32-level integer resolution, 16 ms fast-edge
//! onset/release, and zero-latency all-zero silence).
//!
//! Backends:
//! - **Xbox One / Series (`XInput` mode):** `WinRT` `Windows.Gaming.Input` (`GamepadVibration`
//!   with 2 main motors + 2 Impulse Triggers), falling back cleanly to `XInputSetState` on
//!   Xbox 360 / 8BitDo / generic `XInput` controllers.
//! - **Sony `DualSense` (Native HID):** Native HID Output Report (`0x02` USB / `0x31` BT)
//!   driving main motors + progressive `L2`/`R2` Adaptive Trigger vibration profiles.
//! - **Xbox HID / `DualShock` 4 (Native HID):** Native HID output reports (`0x03` 4-motor Xbox HID
//!   or `0x05`/`0x11` DS4 main motors).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use opplock_core::{HapticBackend, HapticsShaper, ShapedHaptics, unpack_haptics};
use opplock_win::{
    QpcClock, ThreadPriority, WgiGamepadSink, WinResult, input::xinput, set_current_thread_priority,
};

use crate::channels::{RumbleTarget, SharedAtomics};

/// Wake cadence for the haptics thread (~125 Hz poll so all-zero stops execute within <= 8 ms,
/// while steady-state writes are rate-shaped to <= 25 Hz by [`HapticsShaper`]).
const HAPTICS_POLL_SLEEP: Duration = Duration::from_millis(8);

/// Low-level zero-allocation 4-channel haptic output sink (concrete production enum + mockable).
pub trait RumbleSink {
    fn set_haptics(
        &mut self,
        left: f32,
        right: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> WinResult<()>;

    fn backend(&self) -> HapticBackend;
}

/// Production static-dispatch haptic sink (`None`, `XInput` + optional `WinRT` `WGI`, or `NativeHidPad`).
pub enum PhysicalRumbleSink {
    None,
    XInput {
        slot: u32,
        wgi: Option<WgiGamepadSink>,
    },
    Hid(Box<opplock_win::NativeHidPad>),
}

impl From<RumbleTarget> for PhysicalRumbleSink {
    fn from(target: RumbleTarget) -> Self {
        match target {
            RumbleTarget::None => Self::None,
            RumbleTarget::XInput { slot } => {
                let wgi = WgiGamepadSink::try_attach().ok().flatten();
                Self::XInput { slot, wgi }
            }
            RumbleTarget::Hid(pad) => Self::Hid(pad),
        }
    }
}

impl RumbleSink for PhysicalRumbleSink {
    #[inline]
    fn set_haptics(
        &mut self,
        left: f32,
        right: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> WinResult<()> {
        match self {
            Self::None => Ok(()),
            Self::XInput { slot, wgi } => {
                if let Some(sink) = wgi.as_ref() {
                    if sink
                        .set_vibration(left, right, left_trigger, right_trigger)
                        .is_ok()
                    {
                        return Ok(());
                    }
                    *wgi = None;
                }
                xinput::set_rumble_slot(*slot, left, right)
            }
            Self::Hid(pad) => pad.set_haptics(left, right, left_trigger, right_trigger),
        }
    }

    #[inline]
    fn backend(&self) -> HapticBackend {
        match self {
            Self::None => HapticBackend::None,
            Self::XInput { wgi: Some(_), .. } => HapticBackend::WgiImpulseTriggers,
            Self::XInput { wgi: None, .. } => HapticBackend::XInputMainMotors,
            Self::Hid(pad) => pad.haptic_backend(),
        }
    }
}

/// Stateful integer-native 4-channel haptic processor driving any [`RumbleSink`] with zero allocations.
pub struct RumbleProcessor<S: RumbleSink> {
    sink: S,
    shaper: HapticsShaper,
}

impl<S: RumbleSink> RumbleProcessor<S> {
    /// Creates a new processor wrapping `sink` in the silent state.
    pub const fn new(sink: S) -> Self {
        Self {
            sink,
            shaper: HapticsShaper::new(),
        }
    }

    /// Reference to the underlying sink.
    #[inline]
    pub const fn sink(&self) -> &S {
        &self.sink
    }

    /// Active [`HapticBackend`] currently driven by this processor.
    #[inline]
    pub fn backend(&self) -> HapticBackend {
        self.sink.backend()
    }

    /// Processes a packed 64-bit haptic command word at monotonic time `now_ns`.
    ///
    /// Returns `Some(ShapedHaptics)` when a physical write was issued, or `None` when suppressed.
    #[inline]
    pub fn step(&mut self, packed_haptics: u64, now_ns: u64) -> Option<ShapedHaptics> {
        let cmd = unpack_haptics(packed_haptics);
        if let Some(shaped) = self.shaper.update(
            cmd.large,
            cmd.small,
            cmd.left_trigger,
            cmd.right_trigger,
            now_ns,
        ) {
            let (l, r, lt, rt) = shaped.as_normalized();
            let _ = self.sink.set_haptics(l, r, lt, rt);
            return Some(shaped);
        }
        None
    }

    /// Immediately zeroes all physical motors & adaptive triggers and resets shaper state.
    pub fn silence(&mut self) {
        let _ = self.sink.set_haptics(0.0, 0.0, 0.0, 0.0);
        self.shaper.reset();
    }

    /// Replaces the active sink after silencing the previous controller.
    pub fn swap_sink(&mut self, new_sink: S) {
        self.silence();
        self.sink = new_sink;
    }
}

/// Spawns the `THREAD_PRIORITY_NORMAL` dedicated rumble & trigger haptics thread.
pub fn spawn_rumble_thread(
    shared: Arc<SharedAtomics>,
    clock: QpcClock,
    mut cmd_rx: rtrb::Consumer<RumbleTarget>,
    initial_target: RumbleTarget,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("opplock-rumble".to_string())
        .spawn(move || {
            let _ = set_current_thread_priority(ThreadPriority::Normal);
            let mut proc = RumbleProcessor::new(PhysicalRumbleSink::from(initial_target));
            let mut published_backend = proc.backend();
            shared
                .active_haptic_backend
                .store(published_backend as u8, Ordering::Relaxed);

            while shared.is_running() {
                while let Ok(target) = cmd_rx.pop() {
                    proc.swap_sink(PhysicalRumbleSink::from(target));
                    let next_backend = proc.backend();
                    if next_backend != published_backend {
                        published_backend = next_backend;
                        shared
                            .active_haptic_backend
                            .store(published_backend as u8, Ordering::Relaxed);
                    }
                }

                let packed = shared.pad_rumble.load(Ordering::Relaxed);
                let _ = proc.step(packed, clock.now_ns());

                let cur_backend = proc.backend();
                if cur_backend != published_backend {
                    published_backend = cur_backend;
                    shared
                        .active_haptic_backend
                        .store(published_backend as u8, Ordering::Relaxed);
                }

                thread::sleep(HAPTICS_POLL_SLEEP);
            }

            proc.silence();
            shared
                .active_haptic_backend
                .store(HapticBackend::None as u8, Ordering::Relaxed);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use opplock_core::constants::{HAPTICS_FAST_EDGE_INTERVAL_NS, HAPTICS_STEADY_INTERVAL_NS};
    use opplock_core::{HapticsCommand, pack_haptics};

    #[derive(Default)]
    struct MockRumbleSink {
        writes: Vec<(f32, f32, f32, f32)>,
    }

    impl RumbleSink for MockRumbleSink {
        fn set_haptics(
            &mut self,
            left: f32,
            right: f32,
            left_trigger: f32,
            right_trigger: f32,
        ) -> WinResult<()> {
            self.writes.push((left, right, left_trigger, right_trigger));
            Ok(())
        }

        fn backend(&self) -> HapticBackend {
            HapticBackend::WgiImpulseTriggers
        }
    }

    fn pack_4(l: u8, r: u8, lt: u8, rt: u8) -> u64 {
        pack_haptics(HapticsCommand {
            large: l,
            small: r,
            left_trigger: lt,
            right_trigger: rt,
            slot: 0,
            flags: 0x07,
        })
    }

    #[test]
    fn rumble_processor_enforces_25hz_steady_cap_fast_edge_and_instant_silence() {
        let mut proc = RumbleProcessor::new(MockRumbleSink::default());

        // First non-zero pulse at t = 0 dispatches immediately.
        let first = proc.step(pack_4(128, 64, 0, 0), 0);
        assert!(first.is_some());
        assert_eq!(proc.sink().writes.len(), 1);

        // Steady modulation within 40 ms (and without sharp onset from zero) is suppressed.
        for ms in [5u64, 15, 25, 35] {
            let out = proc.step(pack_4(200, 120, 0, 0), ms * 1_000_000);
            assert!(out.is_none(), "expected steady cap suppression at {ms} ms");
        }
        assert_eq!(proc.sink().writes.len(), 1);

        // Sharp onset on left_trigger (>= 64 from 0) passes via the 16 ms fast-edge path!
        let fast = proc.step(
            pack_4(200, 120, 192, 0),
            HAPTICS_FAST_EDGE_INTERVAL_NS + 2_000_000,
        );
        assert!(fast.is_some());
        assert_eq!(proc.sink().writes.len(), 2);

        // Next steady update passes after HAPTICS_STEADY_INTERVAL_NS (40 ms).
        let t_steady = HAPTICS_FAST_EDGE_INTERVAL_NS + HAPTICS_STEADY_INTERVAL_NS + 3_000_000;
        let second = proc.step(pack_4(255, 255, 192, 0), t_steady);
        assert!(second.is_some());
        assert_eq!(proc.sink().writes.len(), 3);

        // Transition to all-zero ONLY 2 ms later bypasses every timer window immediately!
        let stop = proc.step(pack_4(0, 0, 0, 0), t_steady + 2_000_000);
        assert_eq!(stop, Some(ShapedHaptics::default()));
        assert_eq!(proc.sink().writes.len(), 4);

        // Repeated all-zero writes do NOT spam USB.
        assert!(
            proc.step(pack_4(0, 0, 0, 0), t_steady + 100_000_000)
                .is_none()
        );
        assert_eq!(proc.sink().writes.len(), 4);
    }

    #[test]
    fn rumble_processor_steady_writes_over_1s_stay_bounded_at_25hz() {
        let mut proc = RumbleProcessor::new(MockRumbleSink::default());
        for tick in 0..1000u64 {
            let now_ns = tick * 1_000_000;
            // Continuously oscillating non-zero levels (no zero->onset edge)
            let level = if tick % 2 == 0 { 255 } else { 96 };
            let _ = proc.step(pack_4(level, level, level, level), now_ns);
        }
        assert!(
            proc.sink().writes.len() <= 26,
            "expected <= 26 steady writes in 1s (25 Hz), got {}",
            proc.sink().writes.len()
        );
    }
}
