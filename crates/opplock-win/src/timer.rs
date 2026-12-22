//! High-resolution QPC clock, thread priorities, and live-configurable waitable-timer pacer.

#![allow(unsafe_code)]

use opplock_core::{PacingMode, snap_control_hz};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentThread, INFINITE,
    SetThreadPriority, SetWaitableTimer, THREAD_PRIORITY_ABOVE_NORMAL,
    THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL,
    THREAD_PRIORITY_TIME_CRITICAL, TIMER_ALL_ACCESS, WaitForSingleObject,
};

use crate::error::{WinError, WinResult};

/// Monotonic Windows `QueryPerformanceCounter` clock with overflow-safe nanosecond conversion.
#[derive(Debug, Clone, Copy)]
pub struct QpcClock {
    freq: u64,
    origin_ticks: i64,
}

impl QpcClock {
    /// Initializes a QPC clock anchored at the current counter value (`now_ns() == 0` at creation).
    pub fn new() -> Self {
        let mut freq_raw: i64 = 0;
        let mut origin_ticks: i64 = 0;
        // SAFETY: Both Win32 APIs write into valid aligned stack `i64` pointers and cannot fail
        // on Windows XP and later.
        unsafe {
            let _ = QueryPerformanceFrequency(&raw mut freq_raw);
            let _ = QueryPerformanceCounter(&raw mut origin_ticks);
        }
        let freq = if freq_raw > 0 {
            freq_raw as u64
        } else {
            10_000_000
        };
        Self { freq, origin_ticks }
    }

    /// Hardware counter frequency in ticks per second.
    #[inline]
    pub const fn frequency(&self) -> u64 {
        self.freq
    }

    /// Raw QPC counter value.
    #[inline]
    pub fn now_raw(&self) -> i64 {
        let mut ticks: i64 = 0;
        // SAFETY: Valid stack `i64` pointer.
        unsafe {
            let _ = QueryPerformanceCounter(&raw mut ticks);
        }
        ticks
    }

    /// Monotonic nanoseconds elapsed since this clock was constructed.
    #[inline]
    pub fn now_ns(&self) -> u64 {
        let delta = self.now_raw().saturating_sub(self.origin_ticks);
        if delta <= 0 {
            return 0;
        }
        self.ticks_to_ns(delta as u64)
    }

    /// Converts a QPC tick delta into nanoseconds using 128-bit arithmetic to avoid overflow.
    #[inline]
    pub const fn ticks_to_ns(&self, ticks: u64) -> u64 {
        ((ticks as u128).saturating_mul(1_000_000_000) / (self.freq as u128)) as u64
    }
}

impl Default for QpcClock {
    fn default() -> Self {
        Self::new()
    }
}

/// Logical thread priority levels mapped onto Win32 `SetThreadPriority`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadPriority {
    BelowNormal,
    Normal,
    AboveNormal,
    Highest,
    TimeCritical,
}

/// Sets the calling thread's scheduling priority via Win32 `SetThreadPriority`.
pub fn set_current_thread_priority(priority: ThreadPriority) -> WinResult<()> {
    let win_prio = match priority {
        ThreadPriority::BelowNormal => THREAD_PRIORITY_BELOW_NORMAL,
        ThreadPriority::Normal => THREAD_PRIORITY_NORMAL,
        ThreadPriority::AboveNormal => THREAD_PRIORITY_ABOVE_NORMAL,
        ThreadPriority::Highest => THREAD_PRIORITY_HIGHEST,
        ThreadPriority::TimeCritical => THREAD_PRIORITY_TIME_CRITICAL,
    };

    // SAFETY: `GetCurrentThread()` returns a pseudo-handle valid for the calling thread.
    unsafe {
        SetThreadPriority(GetCurrentThread(), win_prio)
            .map_err(|e| WinError::from_windows_error("SetThreadPriority", &e))
    }
}

/// Timing report returned on each tick of [`HighResPacer::wait_next`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TickTiming {
    /// Current monotonic timestamp in nanoseconds when the tick woke up.
    pub now_ns: u64,
    /// Scheduled deadline in nanoseconds for this tick.
    pub deadline_ns: u64,
    /// Positive lateness past the scheduled deadline (`now_ns.saturating_sub(deadline_ns)`).
    pub jitter_ns: u64,
    /// Number of full periods skipped if the thread fell behind by more than one full period.
    pub dropped_ticks: u32,
}

/// High-resolution hybrid sleep + QPC spin-tail pacer with live-switchable rate and spin margin.
///
/// Uses `CreateWaitableTimerExW(..., CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)` so the OS sleeps
/// accurately without modifying global system timer resolution (`timeBeginPeriod`), followed by
/// an optional `core::hint::spin_loop()` tail controlled by [`PacingMode`].
pub struct HighResPacer {
    clock: QpcClock,
    timer_handle: HANDLE,
    period_ns: u64,
    spin_margin_ns: u64,
    next_deadline_ns: u64,
}

// SAFETY: `HANDLE` is an owned Win32 kernel waitable timer handle that is never shared
// concurrently; moving ownership across threads is safe.
unsafe impl Send for HighResPacer {}

impl HighResPacer {
    /// Minimum remaining sleep duration above `spin_margin_ns` before invoking the kernel timer.
    const MIN_KERNEL_SLEEP_NS: u64 = 50_000;

    /// Creates a new pacer configured for `hz` (snapped to supported steps) and `pacing_mode`.
    pub fn new(hz: u16, pacing_mode: PacingMode) -> WinResult<Self> {
        let snapped = snap_control_hz(hz);
        let period_ns = 1_000_000_000u64 / u64::from(snapped);
        Self::with_period_ns(period_ns, pacing_mode.spin_margin_ns())
    }

    /// Creates a new pacer with an explicit tick period and spin-tail margin in nanoseconds.
    pub fn with_period_ns(period_ns: u64, spin_margin_ns: u64) -> WinResult<Self> {
        if period_ns == 0 {
            return Err(WinError::Invalid("period_ns must be > 0".to_string()));
        }

        // SAFETY: Passing `None` security attributes and `None` name creates an unnamed
        // synchronization waitable timer owned by this struct.
        let timer_handle = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
            .map_err(|e| WinError::from_windows_error("CreateWaitableTimerExW", &e))?
        };

        let clock = QpcClock::new();
        let now_ns = clock.now_ns();

        Ok(Self {
            clock,
            timer_handle,
            period_ns,
            spin_margin_ns,
            next_deadline_ns: now_ns,
        })
    }

    /// Returns a copy of the underlying [`QpcClock`].
    #[inline]
    pub const fn clock(&self) -> QpcClock {
        self.clock
    }

    /// Current configured tick period in nanoseconds.
    #[inline]
    pub const fn period_ns(&self) -> u64 {
        self.period_ns
    }

    /// Current configured spin-tail margin in nanoseconds.
    #[inline]
    pub const fn spin_margin_ns(&self) -> u64 {
        self.spin_margin_ns
    }

    /// Updates the spin-tail margin live without recreating the kernel timer.
    #[inline]
    pub fn set_spin_margin_ns(&mut self, ns: u64) {
        self.spin_margin_ns = ns;
    }

    /// Updates the spin-tail margin live from a [`PacingMode`].
    #[inline]
    pub fn set_pacing_mode(&mut self, mode: PacingMode) {
        self.spin_margin_ns = mode.spin_margin_ns();
    }

    /// Updates the tick rate live without recreating the kernel timer.
    #[inline]
    pub fn set_hz(&mut self, hz: u16) {
        let snapped = snap_control_hz(hz);
        self.period_ns = 1_000_000_000u64 / u64::from(snapped);
        self.next_deadline_ns = self.clock.now_ns();
    }

    /// Resets the internal phase anchor to `now`.
    #[inline]
    pub fn reset(&mut self) {
        self.next_deadline_ns = self.clock.now_ns();
    }

    /// Sleeps and spins until the next tick deadline. Zero heap allocations.
    #[inline]
    pub fn wait_next(&mut self) -> TickTiming {
        let deadline = self.next_deadline_ns.saturating_add(self.period_ns);
        let mut now = self.clock.now_ns();

        if now < deadline {
            let remaining = deadline - now;
            if remaining
                > self
                    .spin_margin_ns
                    .saturating_add(Self::MIN_KERNEL_SLEEP_NS)
            {
                let sleep_ns = remaining - self.spin_margin_ns;
                let due_100ns = -((sleep_ns / 100).max(1) as i64);
                // SAFETY: `self.timer_handle` is a valid waitable timer handle owned by `self`.
                unsafe {
                    if SetWaitableTimer(
                        self.timer_handle,
                        &raw const due_100ns,
                        0,
                        None,
                        None,
                        false,
                    )
                    .is_ok()
                    {
                        let _ = WaitForSingleObject(self.timer_handle, INFINITE);
                    }
                }
                now = self.clock.now_ns();
            }

            while now < deadline {
                core::hint::spin_loop();
                now = self.clock.now_ns();
            }
        }

        let jitter_ns = now.saturating_sub(deadline);
        let dropped_ticks = if jitter_ns >= self.period_ns {
            let skipped = (jitter_ns / self.period_ns).min(u64::from(u32::MAX)) as u32;
            // Resync phase to current wall time so we don't burst-spin through missed frames.
            self.next_deadline_ns = now;
            skipped
        } else {
            self.next_deadline_ns = deadline;
            0
        };

        TickTiming {
            now_ns: now,
            deadline_ns: deadline,
            jitter_ns,
            dropped_ticks,
        }
    }
}

impl Drop for HighResPacer {
    fn drop(&mut self) {
        if !self.timer_handle.is_invalid() {
            // SAFETY: `self.timer_handle` is uniquely owned by `self`.
            unsafe {
                let _ = CloseHandle(self.timer_handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qpc_clock_is_monotonic() {
        let clock = QpcClock::new();
        assert!(clock.frequency() > 0);
        let t0 = clock.now_ns();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let t1 = clock.now_ns();
        assert!(t1 > t0, "expected t1 ({t1}) > t0 ({t0})");
        assert!(t1 - t0 >= 2_000_000, "elapsed too short: {}", t1 - t0);
    }

    #[test]
    fn ticks_to_ns_handles_large_values_without_overflow() {
        let clock = QpcClock {
            freq: 10_000_000,
            origin_ticks: 0,
        };
        // 100 days worth of 10 MHz ticks.
        let ticks = 10_000_000u64 * 86_400 * 100;
        assert_eq!(clock.ticks_to_ns(ticks), 86_400u64 * 100 * 1_000_000_000);
    }

    #[test]
    fn high_res_pacer_live_mode_and_hz_switching() {
        let mut pacer = HighResPacer::new(250, PacingMode::Ultra).expect("create pacer");
        assert_eq!(pacer.period_ns(), 4_000_000);
        assert_eq!(pacer.spin_margin_ns(), 500_000);

        let t1 = pacer.wait_next();
        assert!(t1.now_ns >= t1.deadline_ns);

        pacer.set_spin_margin_ns(PacingMode::Eco.spin_margin_ns());
        assert_eq!(pacer.spin_margin_ns(), 0);
        pacer.set_pacing_mode(PacingMode::Balanced);
        assert_eq!(pacer.spin_margin_ns(), 150_000);

        pacer.set_hz(500);
        assert_eq!(pacer.period_ns(), 2_000_000);
        let t2 = pacer.wait_next();
        assert!(t2.now_ns >= t2.deadline_ns);
    }

    #[test]
    fn thread_priority_normal_succeeds() {
        set_current_thread_priority(ThreadPriority::Normal).expect("set normal priority");
    }
}
