#![forbid(unsafe_code)]
//! Lock-free 5-thread real-time runtime for `OppLock` (`opplock-engine`).
//!
//! Spawns and coordinates five dedicated threads with zero `tokio` runtime overhead and
//! zero runtime subprocesses:
//! 1. **Control** (`THREAD_PRIORITY_HIGHEST`, 60–500 Hz, zero-alloc hot loop)
//! 2. **UDP Telemetry** (`THREAD_PRIORITY_ABOVE_NORMAL`, 60 Hz Forza Dash listener)
//! 3. **Rumble** (`THREAD_PRIORITY_NORMAL`, <= 25 Hz integer haptic shaper)
//! 4. **Supervisor** (`THREAD_PRIORITY_BELOW_NORMAL`, `HidHide`, USB recovery, game/slot watch)
//! 5. **I/O Worker** (`THREAD_PRIORITY_BELOW_NORMAL`, `settings.json`, `opplock.log`, CSV)

pub mod channels;
pub mod control;
pub mod io_worker;
pub mod rumble;
pub mod supervisor;
pub mod udp;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;

pub use opplock_core;
pub use opplock_win;

pub use opplock_win::{
    DriverProbeReport, DriverStatus, ForzaTitle, HealSummary, SingletonGuard, WinError, WinResult,
    default_state_dir, signal_existing_to_quit,
};

use opplock_core::{ActiveConfig, AppConfig, InputBackend, PacingMode, snap_control_hz};
use opplock_win::{
    HighResPacer, NativeHidPad, PadSource, VirtualXboxPad, connected_slots, enumerate_hid_gamepads,
    install_emergency_cleanup_hooks, is_admin,
};

pub use crate::channels::{
    CONTROL_CMD_RING_CAP, ControlCommand, DebugSample, EVENT_RING_CAP, EngineCmd, EngineEvent,
    FixedStr, HISTOGRAM_BOUNDS_NS, IoCmd, LatencyHistogram, LogLevel, RUMBLE_CMD_RING_CAP,
    RumbleTarget, SharedAtomics, SupervisorStatus, TelemetrySnapshot, UiSnapshot,
};
pub use crate::control::{ControlRuntime, ControlRuntimeInit};
pub use crate::io_worker::{LOG_FILE, SETTINGS_FILE, load_settings, save_settings};
pub use crate::supervisor::{
    DEVICE_RECONCILE_INTERVAL_NS, SupervisorLogic, USB_REENUM_COOLDOWN_NS, USB_REENUM_SETTLE_NS,
};
pub use crate::udp::{SYNTHETIC_CAR_ORDINAL, build_synthetic_dash_packet, load_car_catalog};

/// Unified error type returned by [`EngineHandle`] lifecycle operations.
#[derive(Debug)]
pub enum EngineError {
    /// Failed to bind UDP socket or spawn an OS thread.
    Io(std::io::Error),
    /// Native Windows timer/driver/hardware initialization failure.
    Win(WinError),
    /// The supervisor command channel is no longer accepting commands.
    ChannelClosed,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "engine I/O error: {err}"),
            Self::Win(err) => write!(f, "engine Windows error: {err}"),
            Self::ChannelClosed => write!(f, "engine supervisor command channel is closed"),
        }
    }
}

impl std::error::Error for EngineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Win(err) => Some(err),
            Self::ChannelClosed => None,
        }
    }
}

impl From<std::io::Error> for EngineError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<WinError> for EngineError {
    fn from(err: WinError) -> Self {
        Self::Win(err)
    }
}

/// Result alias for `opplock-engine` public APIs.
pub type EngineResult<T> = Result<T, EngineError>;

/// Launch options for [`EngineHandle::start`].
#[derive(Debug, Clone)]
pub struct EngineOptions {
    /// Initial application configuration.
    pub config: AppConfig,
    /// Optional override for `%APPDATA%\OppLock` persistence directory (useful in tests).
    pub state_dir: Option<PathBuf>,
    /// When `true`, skips `ViGEmBus`, `HidHide`, and physical pad hardware access.
    pub dry_run: bool,
    /// When `true`, spawns a 60 Hz synthetic Forza UDP telemetry generator on `127.0.0.1`.
    pub synthetic: bool,
    /// Local IP address to bind the UDP telemetry listener (default `0.0.0.0`).
    pub udp_bind_ip: IpAddr,
    /// Optional raw UDP port override (`Some(0)` binds an OS-chosen ephemeral port for tests).
    pub udp_port_override: Option<u16>,
    /// Optional path to start writing a CSV debug trace immediately on startup.
    pub debug_csv_path: Option<PathBuf>,
    /// When `true` (e.g. elevated handover via `--auto-heal`), triggers a USB heal on startup.
    pub auto_heal: bool,
    /// Optional diagnostic control loop rate override (defaults to 250 Hz).
    pub control_hz: Option<u16>,
    /// Optional diagnostic timer precision override (defaults to Ultra).
    pub pacing_mode: Option<PacingMode>,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            config: AppConfig::default(),
            state_dir: None,
            dry_run: false,
            synthetic: false,
            udp_bind_ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            udp_port_override: None,
            debug_csv_path: None,
            auto_heal: false,
            control_hz: None,
            pacing_mode: None,
        }
    }
}

/// Non-blocking public facade controlling the 5-thread `OppLock` real-time engine.
pub struct EngineHandle {
    shared: Arc<SharedAtomics>,
    active_cfg_tx: triple_buffer::Input<ActiveConfig>,
    ui_rx: triple_buffer::Output<UiSnapshot>,
    cmd_tx: mpsc::Sender<EngineCmd>,
    udp_port: u16,
    threads: Vec<JoinHandle<()>>,
    shut_down: bool,
}

impl EngineHandle {
    /// Starts all 5 real-time engine threads (plus optional synthetic telemetry sender).
    pub fn start(opts: EngineOptions) -> EngineResult<Self> {
        let mut cfg = opts.config;
        cfg.sanitize();

        let state_dir = opts.state_dir.unwrap_or_else(default_state_dir);
        let control_hz = opts
            .control_hz
            .map_or(opplock_core::constants::DEFAULT_CONTROL_HZ, snap_control_hz);
        let pacing_mode = opts.pacing_mode.unwrap_or(PacingMode::Ultra);
        let pacer = HighResPacer::new(control_hz, pacing_mode)?;
        let clock = pacer.clock();

        let bind_port = opts.udp_port_override.unwrap_or(cfg.udp_port);
        let udp_socket = udp::bind_telemetry_socket(opts.udp_bind_ip, bind_port)?;
        let actual_udp_port = udp_socket.local_addr().map_or(bind_port, |a| a.port());

        let shared = Arc::new(SharedAtomics::new(actual_udp_port, control_hz, pacing_mode));

        let elevated = is_admin();
        let (mut virtual_pad, excluded_virtual_ids) = if opts.dry_run {
            (None, Vec::new())
        } else {
            install_emergency_cleanup_hooks();
            match VirtualXboxPad::connect(Arc::clone(&shared.game_rumble)) {
                Ok(pad) => {
                    let ids = pad.virtual_instance_ids().to_vec();
                    (Some(pad), ids)
                }
                Err(_) => (None, Vec::new()),
            }
        };
        let vigem_slot = virtual_pad.as_mut().and_then(VirtualXboxPad::user_index);

        let (initial_pad, initial_rumble, initial_pad_slot, initial_pad_backend) = if opts.dry_run {
            (PadSource::None, RumbleTarget::None, None, None)
        } else {
            probe_initial_pad(InputBackend::XInput, vigem_slot)
        };

        let initial_active_cfg = cfg.to_active_config(false);
        let (active_cfg_tx, active_cfg_rx) = triple_buffer::triple_buffer(&initial_active_cfg);
        let (telemetry_tx, telemetry_rx) =
            triple_buffer::triple_buffer(&TelemetrySnapshot::default());
        let (ui_tx, ui_rx) = triple_buffer::triple_buffer(&UiSnapshot {
            target_hz: control_hz,
            pacing_mode,
            udp_port: actual_udp_port,
            is_admin: elevated,
            enabled: cfg.enabled,
            vigem_connected: virtual_pad.is_some(),
            vigem_slot,
            pad_slot: initial_pad_slot,
            pad_backend: initial_pad_backend,
            ..UiSnapshot::default()
        });

        let (control_cmd_tx, control_cmd_rx) = rtrb::RingBuffer::new(CONTROL_CMD_RING_CAP);
        let (rumble_cmd_tx, rumble_cmd_rx) = rtrb::RingBuffer::new(RUMBLE_CMD_RING_CAP);
        let (ctrl_ev_tx, ctrl_ev_rx) = rtrb::RingBuffer::new(EVENT_RING_CAP);
        let (udp_ev_tx, udp_ev_rx) = rtrb::RingBuffer::new(EVENT_RING_CAP);
        let (sup_ev_tx, sup_ev_rx) = rtrb::RingBuffer::new(EVENT_RING_CAP);
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (io_tx, io_rx) = mpsc::channel();

        let debug_csv_enabled = opts.debug_csv_path.is_some();
        let initial_csv_path = if debug_csv_enabled {
            Some(
                opts.debug_csv_path
                    .unwrap_or_else(|| state_dir.join("debug_trace.csv")),
            )
        } else {
            None
        };

        let mut threads = Vec::with_capacity(6);

        // 1. I/O Worker
        threads.push(io_worker::spawn_io_worker(io_worker::IoWorkerConfig {
            state_dir: state_dir.clone(),
            initial_config: cfg.clone(),
            clock,
            shared: Arc::clone(&shared),
            control_events: ctrl_ev_rx,
            udp_events: udp_ev_rx,
            supervisor_events: sup_ev_rx,
            cmd_rx: io_rx,
            initial_debug_csv: initial_csv_path,
        })?);

        // 2. UDP Telemetry listener
        let mut catalog = udp::load_car_catalog(&state_dir);
        if opts.synthetic && catalog.get(udp::SYNTHETIC_CAR_ORDINAL as u32).is_none() {
            catalog.insert(
                udp::SYNTHETIC_CAR_ORDINAL as u32,
                "Synthetic RWD Drift Chassis",
            );
        }
        threads.push(udp::spawn_udp_thread(udp::UdpWorkerConfig {
            bind_ip: opts.udp_bind_ip,
            socket: udp_socket,
            catalog,
            initial_odometer_m: cfg.odometer_m,
            clock,
            shared: Arc::clone(&shared),
            telemetry_tx,
            event_tx: udp_ev_tx,
        })?);

        // 3. Dedicated haptic output thread
        threads.push(rumble::spawn_rumble_thread(
            Arc::clone(&shared),
            clock,
            rumble_cmd_rx,
            initial_rumble,
        )?);

        // 4. Real-Time Control thread
        let control_rt = ControlRuntime::new(ControlRuntimeInit {
            pad_source: initial_pad,
            virtual_pad,
            telemetry_rx,
            config_rx: active_cfg_rx,
            ui_tx,
            cmd_rx: control_cmd_rx,
            event_tx: ctrl_ev_tx,
            shared: Arc::clone(&shared),
            initial_hz: control_hz,
            initial_pacing: pacing_mode,
            is_admin: elevated,
            debug_csv: debug_csv_enabled,
        });
        threads.push(control::spawn_control_thread(control_rt, pacer)?);

        // 5. Supervisor thread
        threads.push(supervisor::spawn_supervisor_thread(
            supervisor::SupervisorConfig {
                initial_config: cfg,
                state_dir,
                dry_run: opts.dry_run,
                auto_heal: opts.auto_heal,
                vigem_slot,
                excluded_virtual_ids,
                initial_pad_slot,
                initial_pad_backend,
                clock,
                shared: Arc::clone(&shared),
                cmd_rx,
                control_tx: control_cmd_tx,
                rumble_tx: rumble_cmd_tx,
                event_tx: sup_ev_tx,
                io_tx,
            },
        )?);

        // Optional synthetic 60 Hz Forza telemetry generator.
        if opts.synthetic {
            threads.push(udp::spawn_synthetic_sender(Arc::clone(&shared), clock)?);
        }

        Ok(Self {
            shared,
            active_cfg_tx,
            ui_rx,
            cmd_tx,
            udp_port: actual_udp_port,
            threads,
            shut_down: false,
        })
    }

    /// Wait-free read of the latest [`UiSnapshot`] published by the Control thread.
    #[inline]
    pub fn snapshot(&mut self) -> UiSnapshot {
        *self.ui_rx.read()
    }

    /// Immediate, lock-free publish of a precomputed [`ActiveConfig`] to the Control thread.
    ///
    /// Used by the UI during live slider drags so FFB parameter updates take effect on the very
    /// next Control tick with zero Mutexes or round-trip latency.
    #[inline]
    pub fn publish_active_config(&mut self, cfg: ActiveConfig) {
        self.active_cfg_tx.write(cfg);
    }

    /// Compiles and immediately publishes `cfg` lock-free to Control, then forwards cold updates
    /// (UDP port, persistence) to the Supervisor.
    pub fn apply_config(&mut self, mut cfg: AppConfig) -> EngineResult<()> {
        cfg.sanitize();
        let cloaked = self.shared.physical_pad_cloaked.load(Ordering::Relaxed);
        self.publish_active_config(cfg.to_active_config(cloaked));
        self.send_cmd(EngineCmd::ApplyConfig(Box::new(cfg)))
    }

    /// Live-switches the Control loop rate (`60 / 125 / 250 / 500 Hz`) and [`PacingMode`].
    pub fn set_loop_timing(&self, hz: u16, pacing_mode: PacingMode) -> EngineResult<()> {
        self.send_cmd(EngineCmd::SetLoopTiming {
            hz: snap_control_hz(hz),
            pacing_mode,
        })
    }

    /// Live-retunes the UDP telemetry listening port.
    pub fn set_udp_port(&self, port: u16) -> EngineResult<()> {
        self.send_cmd(EngineCmd::SetUdpPort(port))
    }

    /// Triggers native USB port cycling (`IOCTL_USB_HUB_CYCLE_PORT`), subject to 15 s cooldown.
    pub fn heal_usb_now(&self) -> EngineResult<()> {
        self.send_cmd(EngineCmd::HealUsbNow)
    }

    /// Resets the Virtual FFB Wheel and button router.
    pub fn reset_ffb(&self) -> EngineResult<()> {
        self.send_cmd(EngineCmd::ResetFfb)
    }

    /// Resets compute & pacing jitter histograms.
    pub fn reset_histograms(&self) -> EngineResult<()> {
        self.send_cmd(EngineCmd::ResetHistograms)
    }

    /// Resets the persistent drift odometer to `0.0`.
    pub fn reset_odometer(&self) -> EngineResult<()> {
        self.send_cmd(EngineCmd::ResetOdometer)
    }

    /// Sends a cold [`EngineCmd`] to the Supervisor thread without blocking Control.
    pub fn send_cmd(&self, cmd: EngineCmd) -> EngineResult<()> {
        self.cmd_tx
            .send(cmd)
            .map_err(|_| EngineError::ChannelClosed)
    }

    /// Shared lock-free atomics (useful for Ctrl-C handlers and diagnostics).
    #[inline]
    pub fn shared(&self) -> &Arc<SharedAtomics> {
        &self.shared
    }

    /// Currently bound UDP listening port.
    #[inline]
    pub fn active_udp_port(&self) -> u16 {
        let live = self.shared.active_udp_port.load(Ordering::Relaxed);
        if live != 0 { live } else { self.udp_port }
    }

    /// Releases `HidHideGuard` for seamless elevation transfer and shuts down cleanly.
    pub fn shutdown_for_elevation(mut self) {
        let _ = self.cmd_tx.send(EngineCmd::ReleaseForElevation);
        self.join_all();
    }

    /// Cleanly stops all engine threads, restores `HidHide`, neutralizes `ViGEm`, and flushes I/O.
    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(EngineCmd::Shutdown);
        self.shared.stop();
        self.join_all();
    }

    fn join_all(&mut self) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.shared.stop();
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        if !self.shut_down {
            let _ = self.cmd_tx.send(EngineCmd::Shutdown);
            self.join_all();
        }
    }
}

fn probe_initial_pad(
    backend: InputBackend,
    vigem_slot: Option<u32>,
) -> (PadSource, RumbleTarget, Option<u32>, Option<InputBackend>) {
    match backend {
        InputBackend::XInput => {
            if let Some(&slot) = connected_slots(vigem_slot).first() {
                (
                    PadSource::XInput { slot },
                    RumbleTarget::XInput { slot },
                    Some(slot),
                    Some(InputBackend::XInput),
                )
            } else {
                (PadSource::None, RumbleTarget::None, None, None)
            }
        }
        InputBackend::Hid => {
            if let Ok(devices) = enumerate_hid_gamepads() {
                for summary in &devices {
                    if let Ok(pad) = NativeHidPad::open(summary) {
                        let rumble = NativeHidPad::open(summary)
                            .map_or(RumbleTarget::None, |r| RumbleTarget::Hid(Box::new(r)));
                        return (
                            PadSource::Hid(Box::new(pad)),
                            rumble,
                            None,
                            Some(InputBackend::Hid),
                        );
                    }
                }
            }
            (PadSource::None, RumbleTarget::None, None, None)
        }
    }
}

// ── Native privilege & hardware helper facade for UI / CLI ──────────────────

/// Returns `true` if the current process is running with Administrator elevation.
pub fn is_process_elevated() -> bool {
    opplock_win::is_admin()
}

/// Relaunches the current executable elevated via native `ShellExecuteW("runas")`.
pub fn relaunch_self_elevated(extra_args: &[&str]) -> WinResult<()> {
    opplock_win::relaunch_elevated(extra_args)
}

/// Cycles physical USB ports for connected gamepads using native `CfgMgr32` +
/// `IOCTL_USB_HUB_CYCLE_PORT` (zero subprocesses).
pub fn run_usb_heal_only(instance_ids: Option<&[String]>) -> WinResult<HealSummary> {
    opplock_win::heal_connected_pads_usb_only(instance_ids)
}

/// Attaches a GUI-subsystem process to its parent console for CLI diagnostic output.
pub fn attach_parent_console() -> bool {
    opplock_win::attach_parent_console()
}

/// Probes native Windows `ViGEmBus` and `HidHide` driver installation states.
pub fn probe_drivers() -> DriverProbeReport {
    opplock_win::probe_drivers()
}
