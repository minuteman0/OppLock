//! Below-normal-priority Supervisor thread isolating all slow Windows OS, `HidHide`,
//! `CfgMgr32` USB port recovery, Forza process watching, and physical controller hot-plug work.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use opplock_core::{ActiveConfig, AppConfig, Drivetrain, InputBackend, snap_control_hz};
use opplock_win::{
    ForzaTitle, HidHideController, HidHideGuard, NativeHidPad, PadSource, QpcClock, ThreadPriority,
    WinError, connected_slots, detect_running_game, dos_path_to_nt_device_path,
    enumerate_hid_gamepads, enumerate_physical_gamepad_instances, filter_cloakable_devices,
    heal_connected_pads_usb_only, is_admin, is_slot_connected, set_current_thread_priority,
};

use crate::channels::{
    ControlCommand, EngineCmd, EngineEvent, IoCmd, LogLevel, RumbleTarget, SharedAtomics,
    SupervisorStatus, push_event_nonblocking,
};

/// Physical controller slot monitor cadence (1 Hz).
pub const SLOT_WATCH_INTERVAL_NS: u64 = 1_000_000_000;
/// Forza Horizon process watch cadence (0.5 Hz = 2 s).
pub const GAME_WATCH_INTERVAL_NS: u64 = 2_000_000_000;
/// Periodic `HidHide` physical gamepad hot-plug reconciliation interval (3 s).
pub const DEVICE_RECONCILE_INTERVAL_NS: u64 = 3_000_000_000;
/// Minimum cooldown between consecutive USB port re-enumerations (15 s).
pub const USB_REENUM_COOLDOWN_NS: u64 = 15_000_000_000;
/// Post-reset `PnP` settle guard while Windows re-enumerates USB devices (6 s).
pub const USB_REENUM_SETTLE_NS: u64 = 6_000_000_000;

const SUPERVISOR_POLL_TIMEOUT: Duration = Duration::from_millis(50);

/// Pure, deterministic Supervisor state machine tracking USB re-enumeration cooldown,
/// post-reset `PnP` settle window, kernel handle-order health (`cloak_applied_after_game`),
/// and per-drivetrain override dispatch.
#[derive(Debug, Clone)]
pub struct SupervisorLogic {
    last_reenum_ns: Option<u64>,
    reenum_settle_until_ns: u64,
    cloaked_before_game_start: bool,
    cloak_applied_after_game: bool,
    game_running: bool,
    game_title: Option<ForzaTitle>,
    last_drivetrain: Drivetrain,
    last_override_enabled: bool,
}

impl Default for SupervisorLogic {
    fn default() -> Self {
        Self::new()
    }
}

impl SupervisorLogic {
    /// Initializes clean supervisor logic state.
    pub const fn new() -> Self {
        Self {
            last_reenum_ns: None,
            reenum_settle_until_ns: 0,
            cloaked_before_game_start: false,
            cloak_applied_after_game: false,
            game_running: false,
            game_title: None,
            last_drivetrain: Drivetrain::Unknown,
            last_override_enabled: false,
        }
    }

    /// Returns `true` if `USB_REENUM_COOLDOWN_NS` (15 s) has elapsed since the previous USB reset.
    #[inline]
    pub fn can_reenumerate_usb(&self, now_ns: u64) -> bool {
        self.last_reenum_ns
            .is_none_or(|prev| now_ns.saturating_sub(prev) >= USB_REENUM_COOLDOWN_NS)
    }

    /// Remaining cooldown seconds before the next USB reset is permitted (`0` when ready).
    #[inline]
    pub fn reenum_cooldown_remaining_s(&self, now_ns: u64) -> u64 {
        match self.last_reenum_ns {
            Some(prev) => {
                let elapsed = now_ns.saturating_sub(prev);
                if elapsed >= USB_REENUM_COOLDOWN_NS {
                    0
                } else {
                    (USB_REENUM_COOLDOWN_NS - elapsed).div_ceil(1_000_000_000)
                }
            }
            None => 0,
        }
    }

    /// Returns `true` while within the `USB_REENUM_SETTLE_NS` (6 s) post-reset settle window.
    #[inline]
    pub const fn in_reenum_settle(&self, now_ns: u64) -> bool {
        now_ns < self.reenum_settle_until_ns
    }

    /// Marks the start of a USB re-enumeration, activating cooldown and settle suppression.
    pub fn on_reenum_started(&mut self, now_ns: u64) {
        self.last_reenum_ns = Some(now_ns);
        self.reenum_settle_until_ns = now_ns.saturating_add(USB_REENUM_SETTLE_NS);
    }

    /// Marks a completed USB re-enumeration, clearing `cloak_applied_after_game`.
    pub fn on_reenum_succeeded(&mut self, now_ns: u64) {
        self.cloak_applied_after_game = false;
        self.cloaked_before_game_start = true;
        self.reenum_settle_until_ns = now_ns.saturating_add(USB_REENUM_SETTLE_NS);
    }

    /// Updates game detection state and kernel handle-order flag.
    ///
    /// Flags `cloak_applied_after_game` strictly when `HidHide` cloaking is actively engaged
    /// **after** Forza was already running (meaning Forza may hold a pre-existing file handle to
    /// the physical controller until USB re-enumeration or a game restart). When `HidHide` is not
    /// active (e.g., driver missing, auto-hide disabled, or no physical pad cloaked yet), the
    /// late-cloaking banner stays suppressed.
    pub fn on_game_poll(
        &mut self,
        detected: Option<ForzaTitle>,
        hidhide_active: bool,
        auto_hide: bool,
        now_ns: u64,
    ) {
        let was_running = self.game_running;
        self.game_title = detected;
        self.game_running = detected.is_some();

        if !self.game_running {
            self.cloak_applied_after_game = false;
            self.cloaked_before_game_start = false;
            return;
        }

        if !was_running {
            self.cloaked_before_game_start = hidhide_active;
            self.cloak_applied_after_game = false;
            return;
        }

        if !auto_hide || !hidhide_active {
            // While uncloaked, Forza may acquire an open handle to the physical pad; clear the
            // stale-handle banner until cloaking actually engages again.
            self.cloak_applied_after_game = false;
            self.cloaked_before_game_start = false;
        } else if !self.cloaked_before_game_start && !self.in_reenum_settle(now_ns) {
            self.cloak_applied_after_game = true;
        }
    }

    /// Whether Forza opened before `HidHide` cloaking activated (needs USB port cycle or restart).
    #[inline]
    pub const fn cloak_applied_after_game(&self) -> bool {
        self.cloak_applied_after_game
    }

    /// Whether a Forza Horizon process is currently detected.
    #[inline]
    pub const fn game_running(&self) -> bool {
        self.game_running
    }

    /// Currently detected Forza Horizon title, if any.
    #[inline]
    pub const fn game_title(&self) -> Option<ForzaTitle> {
        self.game_title
    }

    /// Checks whether a per-drivetrain [`ActiveConfig`] override update should be sent to Control.
    pub fn check_drivetrain_override(
        &mut self,
        cfg: &AppConfig,
        drivetrain: Drivetrain,
        physical_pad_cloaked: bool,
        force: bool,
    ) -> Option<Option<ActiveConfig>> {
        if !force
            && drivetrain == self.last_drivetrain
            && cfg.drivetrain_overrides_enabled == self.last_override_enabled
        {
            return None;
        }
        self.last_drivetrain = drivetrain;
        self.last_override_enabled = cfg.drivetrain_overrides_enabled;

        if !cfg.drivetrain_overrides_enabled {
            return Some(None);
        }
        let has_override = match drivetrain {
            Drivetrain::Rwd => cfg.rwd_override.is_some(),
            Drivetrain::Awd => cfg.awd_override.is_some(),
            Drivetrain::Fwd => cfg.fwd_override.is_some(),
            Drivetrain::Unknown => false,
        };
        if has_override {
            Some(Some(cfg.to_active_config(drivetrain, physical_pad_cloaked)))
        } else {
            Some(None)
        }
    }
}

/// Startup bundle for the Supervisor thread.
pub struct SupervisorConfig {
    pub initial_config: AppConfig,
    pub state_dir: PathBuf,
    pub dry_run: bool,
    pub auto_heal: bool,
    pub vigem_slot: Option<u32>,
    pub excluded_virtual_ids: Vec<String>,
    pub initial_pad_slot: Option<u32>,
    pub initial_pad_backend: Option<InputBackend>,
    pub clock: QpcClock,
    pub shared: Arc<SharedAtomics>,
    pub cmd_rx: mpsc::Receiver<EngineCmd>,
    pub control_tx: rtrb::Producer<ControlCommand>,
    pub rumble_tx: rtrb::Producer<RumbleTarget>,
    pub event_tx: rtrb::Producer<EngineEvent>,
    pub io_tx: mpsc::Sender<IoCmd>,
}

/// Spawns the `THREAD_PRIORITY_BELOW_NORMAL` Supervisor thread.
pub fn spawn_supervisor_thread(cfg: SupervisorConfig) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("opplock-supervisor".to_string())
        .spawn(move || run_supervisor(cfg))
}

fn build_hidhide_allowlist(allowlisted_apps: &[String]) -> Vec<String> {
    let mut nt_paths = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Ok(nt) = dos_path_to_nt_device_path(&exe)
    {
        nt_paths.push(nt);
    }
    for app in allowlisted_apps {
        let trimmed = app.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(nt) = dos_path_to_nt_device_path(std::path::Path::new(trimmed)) {
            if !nt_paths.iter().any(|p| p.eq_ignore_ascii_case(&nt)) {
                nt_paths.push(nt);
            }
        }
    }
    nt_paths
}

fn attach_physical_pad(
    backend: InputBackend,
    vigem_slot: Option<u32>,
) -> Option<(PadSource, RumbleTarget, Option<u32>, InputBackend)> {
    match backend {
        InputBackend::XInput => {
            let slots = connected_slots(vigem_slot);
            let slot = *slots.first()?;
            Some((
                PadSource::XInput { slot },
                RumbleTarget::XInput { slot },
                Some(slot),
                InputBackend::XInput,
            ))
        }
        InputBackend::Hid => {
            let devices = enumerate_hid_gamepads().ok()?;
            for summary in &devices {
                if let Ok(pad) = NativeHidPad::open(summary) {
                    let rumble = NativeHidPad::open(summary)
                        .map_or(RumbleTarget::None, |r| RumbleTarget::Hid(Box::new(r)));
                    return Some((
                        PadSource::Hid(Box::new(pad)),
                        rumble,
                        None,
                        InputBackend::Hid,
                    ));
                }
            }
            None
        }
    }
}

fn run_supervisor(mut cfg: SupervisorConfig) {
    let _ = set_current_thread_priority(ThreadPriority::BelowNormal);

    let elevated = is_admin();
    let mut app_cfg = cfg.initial_config;
    app_cfg.sanitize();

    let mut logic = SupervisorLogic::new();
    let mut hidhide_guard: Option<HidHideGuard> = None;
    let mut hidhide_available = !cfg.dry_run && HidHideController::new().is_available();
    let mut attached_backend = cfg.initial_pad_backend;
    let mut attached_slot = cfg.initial_pad_slot;
    let mut last_heal_cycled: u16 = 0;
    let mut last_heal_failed: u16 = 0;

    let start_ns = cfg.clock.now_ns();
    let mut last_slot_watch_ns = start_ns;
    let mut last_game_watch_ns = start_ns;
    // Trigger immediate first HidHide reconciliation on tick 0 (zero artificial settle delay!).
    let mut last_reconcile_ns: u64 = 0;

    let publish_status = |status: SupervisorStatus,
                          control_tx: &mut rtrb::Producer<ControlCommand>,
                          shared: &SharedAtomics| {
        shared
            .physical_pad_cloaked
            .store(status.physical_pad_cloaked, Ordering::Relaxed);
        let _ = control_tx.push(ControlCommand::UpdateSupervisorStatus(status));
    };

    let make_status = |logic: &SupervisorLogic,
                       hidhide_available: bool,
                       hidhide_active: bool,
                       attached_slot: Option<u32>,
                       attached_backend: Option<InputBackend>,
                       heal_in_progress: bool,
                       last_heal_cycled: u16,
                       last_heal_failed: u16| SupervisorStatus {
        is_admin: elevated,
        hidhide_available,
        hidhide_active,
        physical_pad_cloaked: hidhide_active,
        cloak_applied_after_game: logic.cloak_applied_after_game(),
        game_running: logic.game_running(),
        game_title: logic.game_title(),
        vigem_slot: cfg.vigem_slot,
        pad_slot: attached_slot,
        pad_backend: attached_backend,
        heal_in_progress,
        last_heal_cycled,
        last_heal_failed,
    };

    // Snapshot whether Forza was ALREADY running BEFORE we engage HidHide so launch-order
    // tracking accurately distinguishes "Forza opened before OppLock" from "OppLock opened first".
    let initial_game = if cfg.dry_run {
        None
    } else {
        detect_running_game().ok().flatten().map(|g| g.title)
    };
    if initial_game.is_some() {
        logic.on_game_poll(initial_game, false, app_cfg.auto_hide, start_ns);
    }

    // Immediately activate HidHide on startup when auto_hide is enabled and a physical
    // controller is connected, so Forza sees a clean cloaked state with zero settle delay.
    if !cfg.dry_run && app_cfg.auto_hide && hidhide_available {
        let current_instances = enumerate_physical_gamepad_instances().unwrap_or_default();
        let cloakable = filter_cloakable_devices(&current_instances, &cfg.excluded_virtual_ids);
        if !cloakable.is_empty() {
            let allowlist = build_hidhide_allowlist(&app_cfg.hidhide_allowlist);
            if let Ok(guard) =
                HidHideGuard::activate_live(&allowlist, &cloakable, &cfg.excluded_virtual_ids)
            {
                hidhide_guard = Some(guard);
                last_reconcile_ns = start_ns;
            }
        }
    }

    if initial_game.is_some() && hidhide_guard.is_some() {
        logic.on_game_poll(initial_game, true, app_cfg.auto_hide, start_ns);
    }

    publish_status(
        make_status(
            &logic,
            hidhide_available,
            hidhide_guard.is_some(),
            attached_slot,
            attached_backend,
            false,
            last_heal_cycled,
            last_heal_failed,
        ),
        &mut cfg.control_tx,
        &cfg.shared,
    );

    let mut pending_heal = cfg.auto_heal && !cfg.dry_run;
    let mut release_for_elevation = false;
    let mut shutdown_requested = false;

    while cfg.shared.is_running() && !shutdown_requested {
        if pending_heal {
            pending_heal = false;
            let now_ns = cfg.clock.now_ns();
            if !elevated {
                push_event_nonblocking(
                    &mut cfg.event_tx,
                    &cfg.shared,
                    EngineEvent::log(
                        now_ns,
                        LogLevel::Warn,
                        "USB re-enumeration requires administrator elevation",
                    ),
                );
            } else if !logic.can_reenumerate_usb(now_ns) {
                push_event_nonblocking(
                    &mut cfg.event_tx,
                    &cfg.shared,
                    EngineEvent::log(
                        now_ns,
                        LogLevel::Info,
                        "USB re-enumeration skipped (15 s cooldown active)",
                    ),
                );
            } else {
                logic.on_reenum_started(now_ns);
                publish_status(
                    make_status(
                        &logic,
                        hidhide_available,
                        hidhide_guard.is_some(),
                        attached_slot,
                        attached_backend,
                        true,
                        last_heal_cycled,
                        last_heal_failed,
                    ),
                    &mut cfg.control_tx,
                    &cfg.shared,
                );

                match heal_connected_pads_usb_only(None) {
                    Ok(summary) => {
                        last_heal_cycled = summary.cycled.min(u16::MAX as usize) as u16;
                        last_heal_failed = summary.failed.min(u16::MAX as usize) as u16;
                        let done_ns = cfg.clock.now_ns();
                        if summary.cycled > 0 && summary.failed == 0 {
                            logic.on_reenum_succeeded(done_ns);
                        }
                        push_event_nonblocking(
                            &mut cfg.event_tx,
                            &cfg.shared,
                            EngineEvent::log(done_ns, LogLevel::Info, "USB port cycle completed"),
                        );
                    }
                    Err(WinError::PrivilegeRequired(_)) => {
                        last_heal_failed = last_heal_failed.saturating_add(1);
                        push_event_nonblocking(
                            &mut cfg.event_tx,
                            &cfg.shared,
                            EngineEvent::log(
                                cfg.clock.now_ns(),
                                LogLevel::Warn,
                                "USB port cycle denied: elevation required",
                            ),
                        );
                    }
                    Err(_) => {
                        last_heal_failed = last_heal_failed.saturating_add(1);
                        push_event_nonblocking(
                            &mut cfg.event_tx,
                            &cfg.shared,
                            EngineEvent::log(
                                cfg.clock.now_ns(),
                                LogLevel::Warn,
                                "USB port cycle failed",
                            ),
                        );
                    }
                }

                publish_status(
                    make_status(
                        &logic,
                        hidhide_available,
                        hidhide_guard.is_some(),
                        attached_slot,
                        attached_backend,
                        false,
                        last_heal_cycled,
                        last_heal_failed,
                    ),
                    &mut cfg.control_tx,
                    &cfg.shared,
                );
            }
        }

        // 1. Drain cold EngineCmd messages promptly.
        match cfg.cmd_rx.recv_timeout(SUPERVISOR_POLL_TIMEOUT) {
            Ok(cmd) => match cmd {
                EngineCmd::ApplyConfig(new_cfg) => {
                    let mut next = *new_cfg;
                    next.sanitize();
                    let timing_changed = next.control_hz != app_cfg.control_hz
                        || next.pacing_mode != app_cfg.pacing_mode;
                    let port_changed = next.udp_port != app_cfg.udp_port;
                    let backend_changed = next.input_backend != app_cfg.input_backend;
                    let hide_changed = next.auto_hide != app_cfg.auto_hide
                        || next.hidhide_allowlist != app_cfg.hidhide_allowlist;
                    let csv_changed = next.debug_csv != app_cfg.debug_csv;

                    app_cfg = next;

                    if timing_changed {
                        let _ = cfg.control_tx.push(ControlCommand::SetLoopTiming {
                            hz: app_cfg.control_hz,
                            pacing_mode: app_cfg.pacing_mode,
                        });
                    }
                    if port_changed {
                        cfg.shared
                            .desired_udp_port
                            .store(app_cfg.udp_port, Ordering::Relaxed);
                    }
                    if backend_changed && !cfg.dry_run {
                        attached_backend = None;
                        attached_slot = None;
                        let _ = cfg
                            .control_tx
                            .push(ControlCommand::SwapPad(PadSource::None));
                        let _ = cfg.rumble_tx.push(RumbleTarget::None);
                        last_slot_watch_ns = 0;
                    }
                    if hide_changed && !cfg.dry_run {
                        if app_cfg.auto_hide {
                            hidhide_guard = None;
                            last_reconcile_ns = 0;
                        } else {
                            hidhide_guard = None;
                            publish_status(
                                make_status(
                                    &logic,
                                    hidhide_available,
                                    false,
                                    attached_slot,
                                    attached_backend,
                                    false,
                                    last_heal_cycled,
                                    last_heal_failed,
                                ),
                                &mut cfg.control_tx,
                                &cfg.shared,
                            );
                        }
                    }
                    if csv_changed {
                        let _ = cfg
                            .control_tx
                            .push(ControlCommand::SetDebugCsv(app_cfg.debug_csv));
                        let _ = cfg.io_tx.send(IoCmd::SetDebugCsv {
                            enabled: app_cfg.debug_csv,
                            path: None,
                        });
                    }

                    if let Some(ov) = logic.check_drivetrain_override(
                        &app_cfg,
                        cfg.shared.drivetrain(),
                        hidhide_guard.is_some(),
                        true,
                    ) {
                        let _ = cfg.control_tx.push(ControlCommand::SetConfigOverride(ov));
                    }

                    let _ = cfg.io_tx.send(IoCmd::SaveConfig(Box::new(app_cfg.clone())));
                }
                EngineCmd::SetLoopTiming { hz, pacing_mode } => {
                    let snapped = snap_control_hz(hz);
                    app_cfg.control_hz = snapped;
                    app_cfg.pacing_mode = pacing_mode;
                    let _ = cfg.control_tx.push(ControlCommand::SetLoopTiming {
                        hz: snapped,
                        pacing_mode,
                    });
                }
                EngineCmd::SetUdpPort(port) => {
                    let clamped = port.clamp(
                        opplock_core::constants::MIN_UDP_PORT,
                        opplock_core::constants::MAX_UDP_PORT,
                    );
                    app_cfg.udp_port = clamped;
                    cfg.shared
                        .desired_udp_port
                        .store(clamped, Ordering::Relaxed);
                }
                EngineCmd::SetInputBackend(backend) => {
                    if app_cfg.input_backend != backend {
                        app_cfg.input_backend = backend;
                        if !cfg.dry_run {
                            attached_backend = None;
                            attached_slot = None;
                            let _ = cfg
                                .control_tx
                                .push(ControlCommand::SwapPad(PadSource::None));
                            let _ = cfg.rumble_tx.push(RumbleTarget::None);
                            last_slot_watch_ns = 0;
                        }
                    }
                }
                EngineCmd::SetAutoHide(enabled) => {
                    app_cfg.auto_hide = enabled;
                    if !enabled {
                        hidhide_guard = None;
                        publish_status(
                            make_status(
                                &logic,
                                hidhide_available,
                                false,
                                attached_slot,
                                attached_backend,
                                false,
                                last_heal_cycled,
                                last_heal_failed,
                            ),
                            &mut cfg.control_tx,
                            &cfg.shared,
                        );
                    } else if !cfg.dry_run {
                        last_reconcile_ns = 0;
                    }
                }
                EngineCmd::SetHidHideAllowlist(apps) => {
                    app_cfg.hidhide_allowlist = apps;
                    if !cfg.dry_run && app_cfg.auto_hide {
                        hidhide_guard = None;
                        last_reconcile_ns = 0;
                    }
                }
                EngineCmd::SetDebugCsv { enabled, path } => {
                    app_cfg.debug_csv = enabled;
                    let _ = cfg.control_tx.push(ControlCommand::SetDebugCsv(enabled));
                    let _ = cfg.io_tx.send(IoCmd::SetDebugCsv { enabled, path });
                }
                EngineCmd::HealUsbNow => {
                    if !cfg.dry_run {
                        pending_heal = true;
                    }
                }
                EngineCmd::ResetFfb => {
                    let _ = cfg.control_tx.push(ControlCommand::ResetFfb);
                }
                EngineCmd::ResetHistograms => {
                    let _ = cfg.control_tx.push(ControlCommand::ResetHistograms);
                }
                EngineCmd::ResetOdometer => {
                    app_cfg.odometer_m = 0.0;
                    cfg.shared
                        .reset_odometer_flag
                        .store(true, Ordering::Relaxed);
                }
                EngineCmd::SaveSettingsNow => {
                    let _ = cfg.io_tx.send(IoCmd::SaveConfig(Box::new(app_cfg.clone())));
                }
                EngineCmd::ReleaseForElevation => {
                    release_for_elevation = true;
                    shutdown_requested = true;
                }
                EngineCmd::Shutdown => {
                    shutdown_requested = true;
                }
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                shutdown_requested = true;
            }
        }

        if shutdown_requested || !cfg.shared.is_running() {
            break;
        }

        let now_ns = cfg.clock.now_ns();

        // 2. Check per-drivetrain override updates (zero cost unless drivetrain changed).
        if let Some(ov) = logic.check_drivetrain_override(
            &app_cfg,
            cfg.shared.drivetrain(),
            hidhide_guard.is_some(),
            false,
        ) {
            let _ = cfg.control_tx.push(ControlCommand::SetConfigOverride(ov));
        }

        if cfg.dry_run {
            continue;
        }

        // 3. 1 Hz physical controller slot monitor & hot-plug recovery (both XInput AND Native HID).
        if now_ns.saturating_sub(last_slot_watch_ns) >= SLOT_WATCH_INTERVAL_NS {
            last_slot_watch_ns = now_ns;
            let hid_dropped = cfg
                .shared
                .hid_pad_disconnected
                .swap(false, Ordering::Relaxed);
            let needs_attach = match (attached_backend, attached_slot) {
                (Some(InputBackend::XInput), Some(slot)) => !is_slot_connected(slot),
                (Some(InputBackend::Hid), _) => hid_dropped,
                _ => true,
            };

            if needs_attach {
                if attached_backend.is_some() {
                    attached_backend = None;
                    attached_slot = None;
                    let _ = cfg
                        .control_tx
                        .push(ControlCommand::SwapPad(PadSource::None));
                    let _ = cfg.rumble_tx.push(RumbleTarget::None);
                }

                if let Some((pad_src, rumble_target, slot, backend)) =
                    attach_physical_pad(app_cfg.input_backend, cfg.vigem_slot)
                {
                    attached_backend = Some(backend);
                    attached_slot = slot;
                    let _ = cfg.control_tx.push(ControlCommand::SwapPad(pad_src));
                    let _ = cfg.rumble_tx.push(rumble_target);
                    publish_status(
                        make_status(
                            &logic,
                            hidhide_available,
                            hidhide_guard.is_some(),
                            attached_slot,
                            attached_backend,
                            false,
                            last_heal_cycled,
                            last_heal_failed,
                        ),
                        &mut cfg.control_tx,
                        &cfg.shared,
                    );
                }
            }
        }

        // 4. 0.5 Hz Forza Horizon process monitor & handle-order tracking.
        if now_ns.saturating_sub(last_game_watch_ns) >= GAME_WATCH_INTERVAL_NS {
            last_game_watch_ns = now_ns;
            let prev_running = logic.game_running();
            let prev_title = logic.game_title();
            let prev_after = logic.cloak_applied_after_game();

            let detected = detect_running_game().ok().flatten().map(|g| g.title);
            logic.on_game_poll(detected, hidhide_guard.is_some(), app_cfg.auto_hide, now_ns);

            if logic.game_running() != prev_running
                || logic.game_title() != prev_title
                || logic.cloak_applied_after_game() != prev_after
            {
                publish_status(
                    make_status(
                        &logic,
                        hidhide_available,
                        hidhide_guard.is_some(),
                        attached_slot,
                        attached_backend,
                        false,
                        last_heal_cycled,
                        last_heal_failed,
                    ),
                    &mut cfg.control_tx,
                    &cfg.shared,
                );
            }
        }

        // 5. 3 s deterministic HidHide physical gamepad hot-plug reconciliation.
        if app_cfg.auto_hide
            && now_ns.saturating_sub(last_reconcile_ns) >= DEVICE_RECONCILE_INTERVAL_NS
        {
            last_reconcile_ns = now_ns;
            hidhide_available = HidHideController::new().is_available();

            if hidhide_available {
                let current_instances = enumerate_physical_gamepad_instances().unwrap_or_default();

                if let Some(guard) = &mut hidhide_guard {
                    let _ = guard.sync_devices(&current_instances, &cfg.excluded_virtual_ids);
                } else {
                    let cloakable =
                        filter_cloakable_devices(&current_instances, &cfg.excluded_virtual_ids);
                    if !cloakable.is_empty() {
                        let allowlist = build_hidhide_allowlist(&app_cfg.hidhide_allowlist);
                        match HidHideGuard::activate_live(
                            &allowlist,
                            &cloakable,
                            &cfg.excluded_virtual_ids,
                        ) {
                            Ok(guard) => {
                                hidhide_guard = Some(guard);
                                if logic.game_running() {
                                    logic.on_game_poll(
                                        logic.game_title(),
                                        true,
                                        app_cfg.auto_hide,
                                        now_ns,
                                    );
                                }
                                publish_status(
                                    make_status(
                                        &logic,
                                        true,
                                        true,
                                        attached_slot,
                                        attached_backend,
                                        false,
                                        last_heal_cycled,
                                        last_heal_failed,
                                    ),
                                    &mut cfg.control_tx,
                                    &cfg.shared,
                                );
                            }
                            Err(_) => {
                                push_event_nonblocking(
                                    &mut cfg.event_tx,
                                    &cfg.shared,
                                    EngineEvent::log(
                                        now_ns,
                                        LogLevel::Warn,
                                        "HidHide activation deferred",
                                    ),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    // Cleanly restore or release HidHide before exiting.
    if let Some(guard) = hidhide_guard.take() {
        if release_for_elevation {
            guard.release_for_elevation();
        } else {
            let _ = guard.restore();
        }
    }

    cfg.shared.stop();
    let _ = cfg.io_tx.send(IoCmd::Shutdown);
}

#[cfg(test)]
mod tests {
    use super::*;
    use opplock_core::FfbTuning;

    #[test]
    fn supervisor_logic_enforces_reenum_cooldown_and_settle_window() {
        let mut logic = SupervisorLogic::new();
        assert!(logic.can_reenumerate_usb(0));
        assert!(!logic.in_reenum_settle(0));

        let t0 = 5_000_000_000u64;
        logic.on_reenum_started(t0);
        assert!(!logic.can_reenumerate_usb(t0 + 1_000_000_000));
        assert!(logic.in_reenum_settle(t0 + 3_000_000_000));
        assert!(!logic.in_reenum_settle(t0 + USB_REENUM_SETTLE_NS));
        assert!(!logic.can_reenumerate_usb(t0 + USB_REENUM_COOLDOWN_NS - 1));
        assert!(logic.can_reenumerate_usb(t0 + USB_REENUM_COOLDOWN_NS));
        assert_eq!(
            logic.reenum_cooldown_remaining_s(t0 + USB_REENUM_COOLDOWN_NS),
            0
        );
    }

    #[test]
    fn supervisor_logic_detects_late_cloaking_and_clears_on_reenum_or_exit() {
        let mut logic = SupervisorLogic::new();

        // Forza starts while HidHide is NOT active yet (e.g., missing driver or no pad yet):
        // do NOT raise a misleading "cloaked after game" banner until cloaking actually activates.
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon5), false, true, 1_000_000_000);
        assert!(logic.game_running());
        assert_eq!(logic.game_title(), Some(ForzaTitle::ForzaHorizon5));
        assert!(!logic.cloak_applied_after_game());

        // Still uncloaked on subsequent poll -> still suppressed.
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon5), false, true, 2_000_000_000);
        assert!(!logic.cloak_applied_after_game());

        // HidHide turns on later while Forza is already open -> flags cloak_applied_after_game!
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon5), true, true, 3_000_000_000);
        assert!(logic.cloak_applied_after_game());

        // USB re-enumeration succeeds -> clears flag and activates settle guard.
        logic.on_reenum_succeeded(4_000_000_000);
        assert!(!logic.cloak_applied_after_game());
        assert!(logic.in_reenum_settle(7_000_000_000));

        // Subsequent poll while still cloaked stays healthy.
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon5), true, true, 12_000_000_000);
        assert!(!logic.cloak_applied_after_game());

        // Forza exits -> clean reset.
        logic.on_game_poll(None, true, true, 20_000_000_000);
        assert!(!logic.game_running());
        assert!(!logic.cloak_applied_after_game());

        // Next launch with HidHide ALREADY active -> healthy handle order!
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon6), true, true, 22_000_000_000);
        assert!(logic.game_running());
        assert!(!logic.cloak_applied_after_game());

        // Toggling auto_hide off and back on while Forza is running flags late re-cloaking.
        logic.on_game_poll(
            Some(ForzaTitle::ForzaHorizon6),
            false,
            false,
            24_000_000_000,
        );
        assert!(!logic.cloak_applied_after_game());
        logic.on_game_poll(Some(ForzaTitle::ForzaHorizon6), true, true, 26_000_000_000);
        assert!(logic.cloak_applied_after_game());
    }

    #[test]
    fn supervisor_logic_emits_drivetrain_override_only_on_change() {
        let mut logic = SupervisorLogic::new();
        let cfg = AppConfig {
            drivetrain_overrides_enabled: true,
            rwd_override: Some(FfbTuning {
                self_align: 80.0,
                ..FfbTuning::default()
            }),
            ..AppConfig::default()
        };

        let first = logic.check_drivetrain_override(&cfg, Drivetrain::Rwd, false, false);
        assert!(matches!(first, Some(Some(_))));
        assert!(
            logic
                .check_drivetrain_override(&cfg, Drivetrain::Rwd, false, false)
                .is_none()
        );
        let awd = logic.check_drivetrain_override(&cfg, Drivetrain::Awd, false, false);
        assert_eq!(awd, Some(None));
    }
}
