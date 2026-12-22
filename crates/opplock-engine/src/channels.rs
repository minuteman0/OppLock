//! Lock-free cross-thread channels, cache-line-padded atomics, stack-allocated
//! latency histograms, and POD snapshot types for `opplock-engine`.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};

use crossbeam_utils::CachePadded;
use opplock_core::{
    ActiveConfig, AppConfig, DriftSnapshot, Drivetrain, HapticBackend, InputBackend, PacingMode,
    TelemetryFrame,
};
use opplock_win::{ForzaTitle, PadSource, VirtualXboxPad};

/// Bounded SPSC ring capacity for `Supervisor -> Control` commands.
pub const CONTROL_CMD_RING_CAP: usize = 64;
/// Bounded SPSC ring capacity for `Supervisor -> Rumble` target updates.
pub const RUMBLE_CMD_RING_CAP: usize = 32;
/// Bounded SPSC ring capacity for each `Producer -> I/O Worker` event stream.
pub const EVENT_RING_CAP: usize = 2048;

/// Upper bounds (in nanoseconds) for buckets `0..31` of [`LatencyHistogram`].
/// Bucket `31` accumulates all samples strictly greater than `100_000_000` ns (100 ms).
pub const HISTOGRAM_BOUNDS_NS: [u64; 31] = [
    250,         // 0: <= 0.25 us
    500,         // 1: <= 0.5 us
    1_000,       // 2: <= 1 us
    2_000,       // 3: <= 2 us
    5_000,       // 4: <= 5 us
    10_000,      // 5: <= 10 us
    20_000,      // 6: <= 20 us
    35_000,      // 7: <= 35 us
    50_000,      // 8: <= 50 us
    75_000,      // 9: <= 75 us
    100_000,     // 10: <= 100 us
    125_000,     // 11: <= 125 us
    150_000,     // 12: <= 150 us
    175_000,     // 13: <= 175 us
    200_000,     // 14: <= 200 us
    250_000,     // 15: <= 250 us
    300_000,     // 16: <= 300 us
    350_000,     // 17: <= 350 us
    400_000,     // 18: <= 400 us
    450_000,     // 19: <= 450 us
    500_000,     // 20: <= 500 us
    750_000,     // 21: <= 750 us
    1_000_000,   // 22: <= 1 ms
    1_500_000,   // 23: <= 1.5 ms
    2_000_000,   // 24: <= 2 ms
    3_000_000,   // 25: <= 3 ms
    5_000_000,   // 26: <= 5 ms
    10_000_000,  // 27: <= 10 ms
    20_000_000,  // 28: <= 20 ms
    50_000_000,  // 29: <= 50 ms
    100_000_000, // 30: <= 100 ms
];

/// Fixed-capacity inline UTF-8 string (`Copy`, zero heap allocations).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FixedStr<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> Default for FixedStr<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> FixedStr<N> {
    /// Creates an empty inline string.
    #[inline]
    pub const fn new() -> Self {
        Self {
            bytes: [0u8; N],
            len: 0,
        }
    }

    /// Copies as many complete UTF-8 characters from `s` as fit within `N` bytes (at most 255).
    #[inline]
    pub fn from_str_trunc(s: &str) -> Self {
        let cap = if N > 255 { 255 } else { N };
        let mut end = s.len().min(cap);
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0u8; N];
        bytes[..end].copy_from_slice(&s.as_bytes()[..end]);
        Self {
            bytes,
            len: end as u8,
        }
    }

    /// Returns the stored UTF-8 string slice.
    #[inline]
    pub fn as_str(&self) -> &str {
        let n = (self.len as usize).min(N);
        core::str::from_utf8(&self.bytes[..n]).unwrap_or("")
    }

    /// Returns `true` when empty.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Byte length of the stored string.
    #[inline]
    pub const fn len(&self) -> usize {
        self.len as usize
    }
}

impl<const N: usize> fmt::Debug for FixedStr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FixedStr").field(&self.as_str()).finish()
    }
}

impl<const N: usize> fmt::Display for FixedStr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stack-allocated 32-bucket nanosecond latency/jitter histogram (`Copy`, zero heap allocations).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatencyHistogram {
    buckets: [u64; 32],
    count: u64,
    sum_ns: u64,
    min_ns: u64,
    max_ns: u64,
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        Self::new()
    }
}

impl LatencyHistogram {
    /// Creates an empty 32-bucket histogram.
    #[inline]
    pub const fn new() -> Self {
        Self {
            buckets: [0; 32],
            count: 0,
            sum_ns: 0,
            min_ns: u64::MAX,
            max_ns: 0,
        }
    }

    /// Resets all buckets and summary counters to zero.
    #[inline]
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Records a single duration sample in nanoseconds. Zero allocations.
    #[inline]
    pub fn record(&mut self, ns: u64) {
        let idx = HISTOGRAM_BOUNDS_NS.partition_point(|&bound| bound < ns);
        self.buckets[idx] = self.buckets[idx].saturating_add(1);
        self.count = self.count.saturating_add(1);
        self.sum_ns = self.sum_ns.saturating_add(ns);
        if ns < self.min_ns {
            self.min_ns = ns;
        }
        if ns > self.max_ns {
            self.max_ns = ns;
        }
    }

    /// Total recorded sample count.
    #[inline]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Minimum observed sample in nanoseconds (`0` when empty).
    #[inline]
    pub const fn min_ns(&self) -> u64 {
        if self.count == 0 { 0 } else { self.min_ns }
    }

    /// Maximum observed sample in nanoseconds.
    #[inline]
    pub const fn max_ns(&self) -> u64 {
        self.max_ns
    }

    /// Arithmetic mean in nanoseconds (`0` when empty).
    #[inline]
    pub const fn mean_ns(&self) -> u64 {
        match self.sum_ns.checked_div(self.count) {
            Some(v) => v,
            None => 0,
        }
    }

    /// Raw bucket counts (`32` entries).
    #[inline]
    pub const fn buckets(&self) -> &[u64; 32] {
        &self.buckets
    }

    /// Upper-bound estimate in nanoseconds for quantile `q in 0.0..=1.0`, clamped to `max_ns`.
    #[inline]
    pub fn percentile_ns(&self, q: f64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let q = q.clamp(0.0, 1.0);
        let target = ((self.count as f64) * q).ceil().max(1.0) as u64;
        let mut cumulative = 0u64;
        for (idx, &bucket_count) in self.buckets.iter().enumerate() {
            cumulative = cumulative.saturating_add(bucket_count);
            if cumulative >= target {
                let bound = if idx < HISTOGRAM_BOUNDS_NS.len() {
                    HISTOGRAM_BOUNDS_NS[idx]
                } else {
                    self.max_ns
                };
                return bound.min(self.max_ns);
            }
        }
        self.max_ns
    }

    /// Median (`p50`) estimate in nanoseconds.
    #[inline]
    pub fn p50_ns(&self) -> u64 {
        self.percentile_ns(0.50)
    }

    /// 95th percentile (`p95`) estimate in nanoseconds.
    #[inline]
    pub fn p95_ns(&self) -> u64 {
        self.percentile_ns(0.95)
    }

    /// 99th percentile (`p99`) estimate in nanoseconds.
    #[inline]
    pub fn p99_ns(&self) -> u64 {
        self.percentile_ns(0.99)
    }

    /// 99.9th percentile (`p99.9`) estimate in nanoseconds.
    #[inline]
    pub fn p999_ns(&self) -> u64 {
        self.percentile_ns(0.999)
    }
}

/// Cache-line-padded cross-thread shared atomics (zero false sharing).
///
/// Hot paths strictly use `Ordering::Relaxed` for single-word counters, flags, and packed rumble.
pub struct SharedAtomics {
    /// Global run flag (`false` triggers clean shutdown across all 5 threads).
    pub running: CachePadded<AtomicBool>,
    /// Packed `(large_motor << 8 | small_motor)` written by the `ViGEmBus` notification thread.
    pub game_rumble: Arc<CachePadded<AtomicU32>>,
    /// Packed 4-channel haptics `(large, small, left_trigger, right_trigger, slot, flags)`
    /// published by Control for the Rumble thread (`opplock_core::pack_haptics`).
    pub pad_rumble: CachePadded<AtomicU64>,
    /// Active physical haptic backend (`HapticBackend as u8`), written by the Rumble thread.
    pub active_haptic_backend: CachePadded<AtomicU8>,
    /// Total Control thread ticks completed.
    pub tick_count: CachePadded<AtomicU64>,
    /// Total Control thread missed periods.
    pub dropped_ticks: CachePadded<AtomicU64>,
    /// Total events dropped due to full SPSC rings (never blocks hot threads).
    pub dropped_events: CachePadded<AtomicU64>,
    /// Total valid Forza UDP packets processed.
    pub udp_packets: CachePadded<AtomicU64>,
    /// Desired UDP listening port (written by UI/Supervisor, polled by UDP thread).
    pub desired_udp_port: CachePadded<AtomicU16>,
    /// Currently bound UDP listening port (written by UDP thread).
    pub active_udp_port: CachePadded<AtomicU16>,
    /// One-shot flag telling the UDP thread to reset the persistent drift odometer to `0.0`.
    pub reset_odometer_flag: CachePadded<AtomicBool>,
    /// Latest detected vehicle drivetrain (`Drivetrain as u8`) for per-drivetrain overrides.
    pub current_drivetrain: CachePadded<AtomicU8>,
    /// Current target Control loop rate (Hz).
    pub target_hz: CachePadded<AtomicU16>,
    /// Current Control loop pacing mode (`PacingMode as u8`).
    pub pacing_mode: CachePadded<AtomicU8>,
    /// Authoritative `HidHide` active cloaking state (`true` = full controller passthrough).
    pub physical_pad_cloaked: CachePadded<AtomicBool>,
    /// Flag set by Control when a native HID gamepad encounters a transport read disconnect.
    pub hid_pad_disconnected: CachePadded<AtomicBool>,
}

impl SharedAtomics {
    /// Initializes all cache-padded atomics for a fresh engine session.
    pub fn new(initial_udp_port: u16, initial_hz: u16, initial_pacing: PacingMode) -> Self {
        Self {
            running: CachePadded::new(AtomicBool::new(true)),
            game_rumble: Arc::new(CachePadded::new(AtomicU32::new(0))),
            pad_rumble: CachePadded::new(AtomicU64::new(0)),
            active_haptic_backend: CachePadded::new(AtomicU8::new(HapticBackend::None as u8)),
            tick_count: CachePadded::new(AtomicU64::new(0)),
            dropped_ticks: CachePadded::new(AtomicU64::new(0)),
            dropped_events: CachePadded::new(AtomicU64::new(0)),
            udp_packets: CachePadded::new(AtomicU64::new(0)),
            desired_udp_port: CachePadded::new(AtomicU16::new(initial_udp_port)),
            active_udp_port: CachePadded::new(AtomicU16::new(initial_udp_port)),
            reset_odometer_flag: CachePadded::new(AtomicBool::new(false)),
            current_drivetrain: CachePadded::new(AtomicU8::new(Drivetrain::Unknown as u8)),
            target_hz: CachePadded::new(AtomicU16::new(initial_hz)),
            pacing_mode: CachePadded::new(AtomicU8::new(initial_pacing as u8)),
            physical_pad_cloaked: CachePadded::new(AtomicBool::new(false)),
            hid_pad_disconnected: CachePadded::new(AtomicBool::new(false)),
        }
    }

    /// Returns `true` while the engine should continue running.
    #[inline]
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Requests all engine threads to stop cleanly.
    #[inline]
    pub fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }

    /// Decodes `current_drivetrain` back into [`Drivetrain`].
    #[inline]
    pub fn drivetrain(&self) -> Drivetrain {
        match self.current_drivetrain.load(Ordering::Relaxed) {
            0 => Drivetrain::Fwd,
            1 => Drivetrain::Rwd,
            2 => Drivetrain::Awd,
            _ => Drivetrain::Unknown,
        }
    }

    /// Decodes `active_haptic_backend` back into [`HapticBackend`].
    #[inline]
    pub fn haptic_backend(&self) -> HapticBackend {
        HapticBackend::from_u8(self.active_haptic_backend.load(Ordering::Relaxed))
    }
}

/// Telemetry & drift snapshot published wait-free from the UDP thread to the Control thread.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TelemetrySnapshot {
    pub frame: TelemetryFrame,
    pub drift: DriftSnapshot,
    pub rpm_top: f32,
    pub car_name: FixedStr<64>,
    pub udp_port: u16,
}

/// Compact supervisor health/driver status forwarded to the Control thread for [`UiSnapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SupervisorStatus {
    pub is_admin: bool,
    pub hidhide_available: bool,
    pub hidhide_active: bool,
    pub physical_pad_cloaked: bool,
    pub cloak_applied_after_game: bool,
    pub game_running: bool,
    pub game_title: Option<ForzaTitle>,
    pub vigem_slot: Option<u32>,
    pub pad_slot: Option<u32>,
    pub pad_backend: Option<InputBackend>,
    pub heal_in_progress: bool,
    pub last_heal_cycled: u16,
    pub last_heal_failed: u16,
}

/// Read-only HUD & diagnostics snapshot published at ~60 Hz from Control to UI via `TripleBuffer`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiSnapshot {
    // 8-byte aligned fields first
    pub tick_count: u64,
    pub dropped_ticks: u64,
    pub dropped_events: u64,
    pub udp_packets: u64,
    pub drift: DriftSnapshot,
    pub compute_hist: LatencyHistogram,
    pub jitter_hist: LatencyHistogram,

    // 4-byte aligned fields
    pub actual_hz: f32,
    pub raw_stick_x: f32,
    pub wheel_theta: f32,
    pub wheel_omega: f32,
    pub tau_driver: f32,
    pub tau_caster: f32,
    pub tau_yaw: f32,
    pub beta_pred: f32,
    pub speed_gate: f32,
    pub speed_kmh: f32,
    pub rpm: f32,
    pub rpm_top: f32,
    pub accel: f32,
    pub brake: f32,
    pub handbrake: f32,
    pub car_ordinal: i32,
    pub car_class: i32,
    pub car_pi: i32,
    pub pad_slot: Option<u32>,
    pub vigem_slot: Option<u32>,

    // 2-byte aligned fields
    pub target_hz: u16,
    pub udp_port: u16,
    pub steer_out_i16: i16,
    pub buttons_out: u16,
    pub last_heal_cycled: u16,
    pub last_heal_failed: u16,

    // 1-byte aligned fields
    pub car_name: FixedStr<64>,
    pub pacing_mode: PacingMode,
    pub drivetrain: Drivetrain,
    pub pad_backend: Option<InputBackend>,
    pub game_title: Option<ForzaTitle>,
    pub gear: u8,
    pub game_rumble_large: u8,
    pub game_rumble_small: u8,
    pub pad_rumble_left: u8,
    pub pad_rumble_right: u8,
    pub pad_trigger_left: u8,
    pub pad_trigger_right: u8,
    pub haptic_backend: HapticBackend,
    pub is_admin: bool,
    pub enabled: bool,
    pub physical_pad_cloaked: bool,
    pub hidhide_available: bool,
    pub hidhide_active: bool,
    pub vigem_connected: bool,
    pub cloak_applied_after_game: bool,
    pub game_running: bool,
    pub telemetry_receiving: bool,
    pub telemetry_alive: bool,
    pub in_menu: bool,
    pub pad_connected: bool,
    pub heal_in_progress: bool,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            tick_count: 0,
            dropped_ticks: 0,
            dropped_events: 0,
            udp_packets: 0,
            drift: DriftSnapshot::default(),
            compute_hist: LatencyHistogram::new(),
            jitter_hist: LatencyHistogram::new(),
            actual_hz: 0.0,
            raw_stick_x: 0.0,
            wheel_theta: 0.0,
            wheel_omega: 0.0,
            tau_driver: 0.0,
            tau_caster: 0.0,
            tau_yaw: 0.0,
            beta_pred: 0.0,
            speed_gate: 0.0,
            speed_kmh: 0.0,
            rpm: 0.0,
            rpm_top: 0.0,
            accel: 0.0,
            brake: 0.0,
            handbrake: 0.0,
            car_ordinal: 0,
            car_class: 0,
            car_pi: 0,
            pad_slot: None,
            vigem_slot: None,
            target_hz: opplock_core::constants::DEFAULT_CONTROL_HZ,
            udp_port: opplock_core::constants::DEFAULT_UDP_PORT,
            steer_out_i16: 0,
            buttons_out: 0,
            last_heal_cycled: 0,
            last_heal_failed: 0,
            car_name: FixedStr::new(),
            pacing_mode: PacingMode::Ultra,
            drivetrain: Drivetrain::Unknown,
            pad_backend: None,
            game_title: None,
            gear: 0,
            game_rumble_large: 0,
            game_rumble_small: 0,
            pad_rumble_left: 0,
            pad_rumble_right: 0,
            pad_trigger_left: 0,
            pad_trigger_right: 0,
            haptic_backend: HapticBackend::None,
            is_admin: false,
            enabled: true,
            physical_pad_cloaked: false,
            hidhide_available: false,
            hidhide_active: false,
            vigem_connected: false,
            cloak_applied_after_game: false,
            game_running: false,
            telemetry_receiving: false,
            telemetry_alive: false,
            in_menu: false,
            pad_connected: false,
            heal_in_progress: false,
        }
    }
}

/// Commands sent lock-free (`rtrb` SPSC) from Supervisor to the real-time Control thread.
pub enum ControlCommand {
    /// Swaps the active physical gamepad input source.
    SwapPad(PadSource),
    /// Updates `HighResPacer` rate and spin-tail margin live without restarting.
    SetLoopTiming { hz: u16, pacing_mode: PacingMode },
    /// Applies or clears a Supervisor-computed [`ActiveConfig`] override (e.g., per-drivetrain).
    SetConfigOverride(Option<ActiveConfig>),
    /// Replaces the virtual Xbox 360 output pad (or disconnects it).
    SetVirtualPad(Option<VirtualXboxPad>),
    /// Updates Supervisor health/driver/game metadata folded into [`UiSnapshot`].
    UpdateSupervisorStatus(SupervisorStatus),
    /// Toggles streaming [`DebugSample`] records to the I/O Worker CSV writer.
    SetDebugCsv(bool),
    /// Resets `VirtualFfbWheel` and `ButtonRouter`.
    ResetFfb,
    /// Resets compute and pacing latency histograms.
    ResetHistograms,
}

/// Commands sent lock-free (`rtrb` SPSC) from Supervisor to the dedicated Rumble thread.
pub enum RumbleTarget {
    /// No physical controller attached (immediately silences previous pad).
    None,
    /// Native Windows `XInput` user slot (`0..=3`).
    XInput { slot: u32 },
    /// Dedicated native `hidapi` handle for output rumble reports.
    Hid(Box<opplock_win::NativeHidPad>),
}

/// Log severity level for [`EngineEvent::Log`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LogLevel {
    Info = 0,
    Warn = 1,
    Error = 2,
}

impl LogLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// Per-tick telemetry & physics record streamed to the optional CSV debug trace (`Copy`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DebugSample {
    pub ts_ns: u64,
    pub raw_stick_x: f32,
    pub wheel_theta: f32,
    pub wheel_omega: f32,
    pub tau_driver: f32,
    pub tau_caster: f32,
    pub tau_yaw: f32,
    pub beta_rad: f32,
    pub beta_pred_rad: f32,
    pub yaw_rate: f32,
    pub speed_kmh: f32,
    pub steer_out_i16: i16,
    pub telemetry_alive: bool,
}

/// Lock-free, zero-allocation event sent over bounded `rtrb` SPSC rings to the I/O Worker.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineEvent {
    /// Human-readable timestamped log entry appended to `opplock.log`.
    Log {
        ts_ns: u64,
        level: LogLevel,
        message: FixedStr<128>,
    },
    /// Per-tick CSV debug trace sample.
    DebugSample(DebugSample),
    /// Updated cumulative drift odometer distance (meters) for periodic persistence.
    OdometerUpdate { odometer_m: f64 },
}

impl EngineEvent {
    /// Convenience constructor for a zero-alloc log event.
    #[inline]
    pub fn log(ts_ns: u64, level: LogLevel, msg: &str) -> Self {
        Self::Log {
            ts_ns,
            level,
            message: FixedStr::from_str_trunc(msg),
        }
    }
}

/// Cold commands sent over `std::sync::mpsc` from UI / CLI to the Supervisor thread.
#[derive(Debug)]
pub enum EngineCmd {
    /// Applies updated cold configuration (triggers persistence, port/timing/backend updates).
    ApplyConfig(Box<AppConfig>),
    /// Live control loop rate & timer precision update.
    SetLoopTiming { hz: u16, pacing_mode: PacingMode },
    /// Live UDP listening port retune.
    SetUdpPort(u16),
    /// Switches physical input backend (`XInput` / `Hid`).
    SetInputBackend(InputBackend),
    /// Enables or disables automatic `HidHide` cloaking.
    SetAutoHide(bool),
    /// Updates allowlisted executable paths for `HidHide`.
    SetHidHideAllowlist(Vec<String>),
    /// Toggles optional CSV debug trace recording.
    SetDebugCsv {
        enabled: bool,
        path: Option<PathBuf>,
    },
    /// Triggers native USB port cycling (`IOCTL_USB_HUB_CYCLE_PORT`) subject to cooldown.
    HealUsbNow,
    /// Resets the Virtual FFB Wheel and button router.
    ResetFfb,
    /// Resets compute & pacing latency histograms.
    ResetHistograms,
    /// Resets the persistent drift odometer to `0.0`.
    ResetOdometer,
    /// Persists `settings.json` immediately.
    SaveSettingsNow,
    /// Releases `HidHideGuard` without restoring so an elevated instance can take over cleanly.
    ReleaseForElevation,
    /// Cleanly shuts down the engine.
    Shutdown,
}

/// Cold commands sent over `std::sync::mpsc` from Supervisor to the I/O Worker thread.
#[derive(Debug)]
pub enum IoCmd {
    /// Persists the full `AppConfig` atomically to `settings.json`.
    SaveConfig(Box<AppConfig>),
    /// Starts or stops the CSV debug trace writer.
    SetDebugCsv {
        enabled: bool,
        path: Option<PathBuf>,
    },
    /// Forces an immediate flush of logs, CSV, and dirty odometer state.
    Flush,
    /// Stops the I/O Worker after draining remaining events.
    Shutdown,
}

/// Pushes an event into a bounded `rtrb` SPSC ring without blocking, incrementing
/// `shared.dropped_events` on overflow. Strictly zero heap allocations.
#[inline]
pub fn push_event_nonblocking(
    tx: &mut rtrb::Producer<EngineEvent>,
    shared: &SharedAtomics,
    event: EngineEvent,
) {
    if tx.push(event).is_err() {
        shared.dropped_events.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::align_of;

    #[test]
    fn shared_atomics_and_cache_padding_prevent_false_sharing() {
        assert!(align_of::<CachePadded<AtomicU64>>() >= 64);
        assert!(align_of::<CachePadded<AtomicU32>>() >= 64);
        assert!(align_of::<CachePadded<AtomicBool>>() >= 64);

        let shared = SharedAtomics::new(21337, 250, PacingMode::Ultra);
        assert!(shared.is_running());
        assert_eq!(shared.active_udp_port.load(Ordering::Relaxed), 21337);
        assert_eq!(shared.drivetrain(), Drivetrain::Unknown);
        shared.stop();
        assert!(!shared.is_running());
    }

    #[test]
    fn fixed_str_truncates_on_utf8_boundary_without_allocating() {
        let s = FixedStr::<8>::from_str_trunc("héllo world");
        assert!(s.len() <= 8);
        assert!(s.as_str().starts_with("héllo"));

        let empty = FixedStr::<16>::new();
        assert!(empty.is_empty());
        assert_eq!(empty.as_str(), "");
    }

    #[test]
    fn latency_histogram_records_percentiles_accurately() {
        let mut hist = LatencyHistogram::new();
        assert_eq!(hist.count(), 0);
        assert_eq!(hist.min_ns(), 0);
        assert_eq!(hist.p999_ns(), 0);

        for i in 0..1000u64 {
            // 990 samples at 50 us, 9 samples at 180 us, 1 sample at 420 us.
            let sample = if i < 990 {
                50_000
            } else if i < 999 {
                180_000
            } else {
                420_000
            };
            hist.record(sample);
        }

        assert_eq!(hist.count(), 1000);
        assert_eq!(hist.min_ns(), 50_000);
        assert_eq!(hist.max_ns(), 420_000);
        assert_eq!(hist.p50_ns(), 50_000);
        assert_eq!(hist.p99_ns(), 50_000);
        assert!(hist.p999_ns() <= 420_000);
        assert!(hist.p999_ns() >= 200_000);
    }

    #[test]
    fn triple_buffer_handoff_publishes_latest_snapshot() {
        let (mut tx, mut rx) = triple_buffer::triple_buffer(&TelemetrySnapshot::default());
        let snap = TelemetrySnapshot {
            rpm_top: 8200.0,
            car_name: FixedStr::from_str_trunc("Nissan Silvia S15"),
            ..TelemetrySnapshot::default()
        };
        tx.write(snap);

        let read = *rx.read();
        assert_eq!(read.rpm_top, 8200.0);
        assert_eq!(read.car_name.as_str(), "Nissan Silvia S15");
    }

    #[test]
    fn push_event_nonblocking_counts_drops_on_full_ring() {
        let shared = SharedAtomics::new(21337, 250, PacingMode::Ultra);
        let (mut tx, mut rx) = rtrb::RingBuffer::new(2);
        push_event_nonblocking(&mut tx, &shared, EngineEvent::log(1, LogLevel::Info, "a"));
        push_event_nonblocking(&mut tx, &shared, EngineEvent::log(2, LogLevel::Info, "b"));
        push_event_nonblocking(&mut tx, &shared, EngineEvent::log(3, LogLevel::Info, "c"));

        assert_eq!(shared.dropped_events.load(Ordering::Relaxed), 1);
        assert!(rx.pop().is_ok());
        assert!(rx.pop().is_ok());
        assert!(rx.pop().is_err());
    }
}
