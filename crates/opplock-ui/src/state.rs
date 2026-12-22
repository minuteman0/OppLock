//! Cold UI state, preset/drivetrain helpers, async driver probe, CLI flag parser,
//! and adaptive repaint scheduling for `opplock-ui`.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use opplock_core::constants::{MAX_UDP_PORT, MIN_UDP_PORT};
use opplock_core::{ActiveConfig, AppConfig, Drivetrain, FfbTuning, PacingMode, snap_control_hz};
use opplock_engine::{DriverProbeReport, UiSnapshot, probe_drivers};

use crate::i18n::{Language, Strings, strings_for};

/// Active repaint interval (~60 Hz) when driving, interacting, or viewing live diagnostics.
pub const REPAINT_ACTIVE: Duration = Duration::from_millis(16);
/// Idle repaint interval (10 Hz) when no telemetry is flowing and the user is idle.
pub const REPAINT_IDLE: Duration = Duration::from_millis(100);
/// Debounce delay before persisting continuous slider drags to disk (`settings.json`).
pub const COLD_SAVE_DEBOUNCE: Duration = Duration::from_millis(320);
/// Duration to remain at 60 Hz after any UI interaction so animations stay silky.
pub const INTERACTION_ACTIVE_WINDOW: Duration = Duration::from_millis(750);
/// Default display duration for transient toast notifications.
pub const TOAST_DURATION: Duration = Duration::from_secs(4);

/// Top-level navigation tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiTab {
    #[default]
    Drive,
    Settings,
    Diagnostics,
}

/// Which tuning profile the primary FFB sliders are currently editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TuningScope {
    #[default]
    Global,
    Rwd,
    Awd,
    Fwd,
}

impl TuningScope {
    pub const fn label(self, global_label: &'static str) -> &'static str {
        match self {
            Self::Global => global_label,
            Self::Rwd => "RWD",
            Self::Awd => "AWD",
            Self::Fwd => "FWD",
        }
    }

    pub const fn drivetrain(self) -> Option<Drivetrain> {
        match self {
            Self::Global => None,
            Self::Rwd => Some(Drivetrain::Rwd),
            Self::Awd => Some(Drivetrain::Awd),
            Self::Fwd => Some(Drivetrain::Fwd),
        }
    }
}

/// Parsed command-line arguments for `opplock.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchFlags {
    pub dry_run: bool,
    pub synthetic: bool,
    pub hz: Option<u16>,
    pub pacing: Option<PacingMode>,
    pub port: Option<u16>,
    pub check_drivers: bool,
    pub heal_usb_only: bool,
    pub auto_heal: bool,
    pub help: bool,
}

/// Parses CLI arguments (excluding argv[0]) into [`LaunchFlags`].
pub fn parse_cli_args<I, S>(args: I) -> Result<LaunchFlags, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut flags = LaunchFlags::default();
    let mut iter = args.into_iter();

    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        match arg {
            "-h" | "--help" => flags.help = true,
            "--dry-run" => flags.dry_run = true,
            "--synthetic" => flags.synthetic = true,
            "--check-drivers" => flags.check_drivers = true,
            "--heal-usb-only" => flags.heal_usb_only = true,
            "--auto-heal" => flags.auto_heal = true,
            "--hz" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--hz requires a value (60|125|250|500)".to_string())?;
                let parsed = val
                    .as_ref()
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --hz value `{}`", val.as_ref()))?;
                flags.hz = Some(snap_control_hz(parsed));
            }
            "--pacing" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--pacing requires a value (eco|balanced|ultra)".to_string())?;
                flags.pacing = Some(match val.as_ref().to_ascii_lowercase().as_str() {
                    "eco" => PacingMode::Eco,
                    "balanced" => PacingMode::Balanced,
                    "ultra" => PacingMode::Ultra,
                    other => {
                        return Err(format!(
                            "invalid --pacing value `{other}` (expected: eco | balanced | ultra)"
                        ));
                    }
                });
            }
            "--port" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--port requires a UDP port number".to_string())?;
                let port = val
                    .as_ref()
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port value `{}`", val.as_ref()))?;
                flags.port = Some(port.clamp(MIN_UDP_PORT, MAX_UDP_PORT));
            }
            unknown => return Err(format!("unknown argument `{unknown}` (use --help)")),
        }
    }

    Ok(flags)
}

/// Recommended privilege / USB heal action for the bad-launch-order banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivilegeAction {
    /// Already elevated — trigger `EngineHandle::heal_usb_now()` directly.
    HealUsbInPlace,
    /// Standard user — spawn elevated `--heal-usb-only` helper via `ShellExecuteW("runas")`.
    ElevateHealUsbOnly,
    /// Standard user — relaunch elevated with `--auto-heal` and hand over `HidHide`.
    RelaunchElevatedAutoHeal,
}

/// Selects the primary USB heal action based on whether the current process is elevated.
pub const fn primary_heal_action(is_admin: bool) -> PrivilegeAction {
    if is_admin {
        PrivilegeAction::HealUsbInPlace
    } else {
        PrivilegeAction::ElevateHealUsbOnly
    }
}

/// Non-blocking background Windows driver probe (`ViGEmBus` + `HidHide`).
#[derive(Debug)]
pub struct AsyncDriverProbe {
    rx: Option<Receiver<DriverProbeReport>>,
    last_report: Option<DriverProbeReport>,
    in_flight: bool,
}

impl Default for AsyncDriverProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncDriverProbe {
    /// Creates an idle probe with no cached report.
    pub const fn new() -> Self {
        Self {
            rx: None,
            last_report: None,
            in_flight: false,
        }
    }

    /// Creates a probe pre-populated with a report (useful for unit tests).
    pub const fn with_report(report: DriverProbeReport) -> Self {
        Self {
            rx: None,
            last_report: Some(report),
            in_flight: false,
        }
    }

    /// Launches a background thread to run `probe_drivers()` without blocking the UI.
    pub fn start_probe(&mut self) {
        if self.in_flight {
            return;
        }
        let (tx, rx) = mpsc::channel();
        if thread::Builder::new()
            .name("opplock-driver-probe".to_string())
            .spawn(move || {
                let report = probe_drivers();
                let _ = tx.send(report);
            })
            .is_ok()
        {
            self.rx = Some(rx);
            self.in_flight = true;
        }
    }

    /// Non-blocking poll; returns `true` when a fresh report arrived this frame.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(report) => {
                self.last_report = Some(report);
                self.rx = None;
                self.in_flight = false;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.in_flight = false;
                false
            }
        }
    }

    /// Returns `true` while a background driver probe is running.
    pub const fn is_probing(&self) -> bool {
        self.in_flight
    }

    /// Returns the most recent driver probe report, if available.
    pub const fn report(&self) -> Option<&DriverProbeReport> {
        self.last_report.as_ref()
    }
}

/// Transient feedback banner displayed at the top of the window.
#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub message: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

/// Actions emitted by widgets during a frame, handled cleanly by `OppLockApp`.
#[derive(Debug, Default)]
pub struct UiActions {
    /// Hot `ActiveConfig` changed (publish lock-free to Control thread immediately).
    pub publish_hot: bool,
    /// Cold `AppConfig` changed and should be sent to Supervisor immediately (non-drag toggle/button).
    pub apply_cold_now: bool,
    /// Cold `AppConfig` changed during continuous drag (debounce persistence).
    pub mark_cold_dirty: bool,
    /// Live-switch control loop rate and/or timer precision.
    pub set_loop_timing: Option<(u16, PacingMode)>,
    /// Live-retune UDP listening port.
    pub set_udp_port: Option<u16>,
    /// Trigger privilege/USB heal flow.
    pub privilege_action: Option<PrivilegeAction>,
    /// Reset Virtual FFB wheel state.
    pub reset_ffb: bool,
    /// Reset compute & pacing histograms.
    pub reset_histograms: bool,
    /// Reset drift odometer to 0.
    pub reset_odometer: bool,
    /// Persist `settings.json` immediately.
    pub save_settings_now: bool,
    /// Refresh async driver probe.
    pub recheck_drivers: bool,
    /// Any user input occurred this frame (keeps 60 Hz repaint active briefly).
    pub interacted: bool,
}

/// Complete cold UI state owned exclusively by the UI thread.
#[derive(Debug)]
pub struct UiState {
    pub config: AppConfig,
    pub tab: UiTab,
    pub tuning_scope: TuningScope,
    pub udp_port_draft: String,
    pub new_preset_name: String,
    pub preset_save_open: bool,
    pub allowlist_draft: String,
    pub advanced_open: bool,
    pub driver_probe: AsyncDriverProbe,
    pub toast: Option<ToastNotice>,
    pub config_dirty_since: Option<Instant>,
    pub last_interaction: Instant,
    pub dry_run: bool,
    pub synthetic: bool,
    pub handover_pending: bool,
}

impl UiState {
    /// Constructs UI state from a sanitized [`AppConfig`].
    pub fn new(mut config: AppConfig, dry_run: bool, synthetic: bool) -> Self {
        config.sanitize();
        let udp_port_draft = config.udp_port.to_string();
        Self {
            config,
            tab: UiTab::Drive,
            tuning_scope: TuningScope::Global,
            udp_port_draft,
            new_preset_name: String::new(),
            preset_save_open: false,
            allowlist_draft: String::new(),
            advanced_open: false,
            driver_probe: AsyncDriverProbe::new(),
            toast: None,
            config_dirty_since: None,
            last_interaction: Instant::now(),
            dry_run,
            synthetic,
            handover_pending: false,
        }
    }

    /// Returns the active [`Language`] resolved from `config.language`.
    pub fn language(&self) -> Language {
        Language::from_code(&self.config.language)
    }

    /// Returns the localized static [`Strings`] table.
    pub fn strings(&self) -> &'static Strings {
        strings_for(self.language())
    }

    /// Sets the active language and updates `config.language`.
    pub fn set_language(&mut self, lang: Language) {
        self.config.language = lang.code().to_string();
    }

    /// Returns whether the currently selected [`TuningScope`] has an explicit override.
    pub fn scope_has_override(&self) -> bool {
        match self.tuning_scope {
            TuningScope::Global => true,
            TuningScope::Rwd => self.config.rwd_override.is_some(),
            TuningScope::Awd => self.config.awd_override.is_some(),
            TuningScope::Fwd => self.config.fwd_override.is_some(),
        }
    }

    /// Returns the [`FfbTuning`] currently displayed in the primary/advanced sliders.
    pub fn visible_tuning(&self) -> FfbTuning {
        match self.tuning_scope {
            TuningScope::Global => self.config.tuning,
            TuningScope::Rwd => self.config.rwd_override.unwrap_or(self.config.tuning),
            TuningScope::Awd => self.config.awd_override.unwrap_or(self.config.tuning),
            TuningScope::Fwd => self.config.fwd_override.unwrap_or(self.config.tuning),
        }
    }

    /// Mutable access to the currently scoped [`FfbTuning`].
    /// Editing a drivetrain scope automatically enables & clones its override from global tuning.
    pub fn visible_tuning_mut(&mut self) -> &mut FfbTuning {
        let fallback = self.config.tuning;
        match self.tuning_scope {
            TuningScope::Global => &mut self.config.tuning,
            TuningScope::Rwd => {
                self.config.drivetrain_overrides_enabled = true;
                self.config.rwd_override.get_or_insert(fallback)
            }
            TuningScope::Awd => {
                self.config.drivetrain_overrides_enabled = true;
                self.config.awd_override.get_or_insert(fallback)
            }
            TuningScope::Fwd => {
                self.config.drivetrain_overrides_enabled = true;
                self.config.fwd_override.get_or_insert(fallback)
            }
        }
    }

    /// Clears the override for the currently selected drivetrain scope (falls back to Global).
    pub fn clear_scope_override(&mut self) {
        match self.tuning_scope {
            TuningScope::Global => {}
            TuningScope::Rwd => self.config.rwd_override = None,
            TuningScope::Awd => self.config.awd_override = None,
            TuningScope::Fwd => self.config.fwd_override = None,
        }
    }

    /// Compiles a hot [`ActiveConfig`] matching the live vehicle drivetrain & `HidHide` state.
    pub fn compile_active_config(&self, snap: &UiSnapshot) -> ActiveConfig {
        self.config
            .to_active_config(snap.drivetrain, snap.physical_pad_cloaked)
    }

    /// Applies a named preset into the active tuning scope.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        if self.tuning_scope == TuningScope::Global {
            self.config.apply_preset(name)
        } else if let Some(preset) = self.config.presets.iter().find(|p| p.name == name) {
            let tuning = preset.tuning;
            *self.visible_tuning_mut() = tuning;
            true
        } else {
            false
        }
    }

    /// Saves the currently visible tuning under a sanitized preset name.
    pub fn save_current_preset(&mut self, raw_name: &str) -> bool {
        let name = raw_name.trim();
        if name.is_empty() || name.len() > 32 {
            return false;
        }
        let tuning = self.visible_tuning();
        self.config.tuning = tuning;
        self.config.save_preset(name.to_string());
        true
    }

    /// Deletes a preset by name (always keeps at least 1 preset available).
    pub fn delete_preset(&mut self, name: &str) -> bool {
        if self.config.presets.len() <= 1 {
            return false;
        }
        let prev_len = self.config.presets.len();
        self.config.presets.retain(|p| p.name != name);
        if self.config.presets.len() < prev_len {
            if self.config.active_preset == name
                && let Some(first) = self.config.presets.first()
            {
                self.config.active_preset = first.name.clone();
            }
            true
        } else {
            false
        }
    }

    /// Resets the currently visible tuning to default [`FfbTuning`].
    pub fn reset_visible_tuning(&mut self) {
        *self.visible_tuning_mut() = FfbTuning::default();
        if self.tuning_scope == TuningScope::Global {
            self.config.active_preset = "Balanced".to_string();
        }
    }

    /// Validates and applies `udp_port_draft` to `config.udp_port`.
    pub fn apply_udp_port_draft(&mut self) -> Result<u16, String> {
        let trimmed = self.udp_port_draft.trim();
        let port = trimmed
            .parse::<u16>()
            .map_err(|_| format!("Invalid port `{trimmed}`"))?;
        if !(MIN_UDP_PORT..=MAX_UDP_PORT).contains(&port) {
            return Err(format!(
                "Port must be between {MIN_UDP_PORT} and {MAX_UDP_PORT}"
            ));
        }
        self.config.udp_port = port;
        self.udp_port_draft = port.to_string();
        Ok(port)
    }

    /// Adds a non-empty allowlisted app path to `config.hidhide_allowlist` (case-insensitive dedup).
    pub fn add_allowlisted_app(&mut self) -> bool {
        let trimmed = self.allowlist_draft.trim().trim_matches('"');
        if trimmed.is_empty() {
            return false;
        }
        if self
            .config
            .hidhide_allowlist
            .iter()
            .any(|p| p.eq_ignore_ascii_case(trimmed))
        {
            self.allowlist_draft.clear();
            return false;
        }
        self.config.hidhide_allowlist.push(trimmed.to_string());
        self.allowlist_draft.clear();
        true
    }

    /// Removes an allowlisted app by index if in range.
    pub fn remove_allowlisted_app(&mut self, idx: usize) -> bool {
        if idx < self.config.hidhide_allowlist.len() {
            self.config.hidhide_allowlist.remove(idx);
            true
        } else {
            false
        }
    }

    /// Updates remembered window geometry if it changed meaningfully. Returns `true` when dirty.
    pub fn update_window_geometry(
        &mut self,
        x: Option<f32>,
        y: Option<f32>,
        width: f32,
        height: f32,
    ) -> bool {
        if !width.is_finite() || !height.is_finite() || width < 320.0 || height < 360.0 {
            return false;
        }
        let mut next = self.config.window;
        if let Some(px) = x
            && px.is_finite()
        {
            next.x = Some(px.round());
        }
        if let Some(py) = y
            && py.is_finite()
        {
            next.y = Some(py.round());
        }
        next.width = width.round();
        next.height = height.round();
        next.sanitize();

        let changed = (next.width - self.config.window.width).abs() >= 2.0
            || (next.height - self.config.window.height).abs() >= 2.0
            || next.x != self.config.window.x
            || next.y != self.config.window.y;
        if changed {
            self.config.window = next;
        }
        changed
    }

    /// Displays a transient toast banner for [`TOAST_DURATION`].
    pub fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastNotice {
            message: msg.into(),
            is_error,
            expires_at: Instant::now() + TOAST_DURATION,
        });
    }

    /// Clears expired toast notices.
    pub fn prune_toast(&mut self, now: Instant) {
        if self.toast.as_ref().is_some_and(|t| now >= t.expires_at) {
            self.toast = None;
        }
    }

    /// Marks the cold config as dirty for debounced disk persistence.
    pub fn mark_cold_dirty(&mut self, now: Instant) {
        if self.config_dirty_since.is_none() {
            self.config_dirty_since = Some(now);
        }
    }

    /// Returns `true` when debounced cold settings should be flushed to Supervisor/I/O Worker.
    pub fn should_flush_cold_config(&self, now: Instant) -> bool {
        self.config_dirty_since
            .is_some_and(|since| now.saturating_duration_since(since) >= COLD_SAVE_DEBOUNCE)
    }

    /// Adaptive repaint rate: 60 Hz when actively driving, interacting, or profiling; 10 Hz idle.
    pub fn desired_repaint_interval(&self, snap: &UiSnapshot, now: Instant) -> Duration {
        let recent_interaction =
            now.saturating_duration_since(self.last_interaction) < INTERACTION_ACTIVE_WINDOW;
        let active_stream = snap.telemetry_receiving
            || snap.heal_in_progress
            || self.driver_probe.is_probing()
            || self.tab == UiTab::Diagnostics
            || self.config_dirty_since.is_some()
            || recent_interaction;

        if active_stream {
            REPAINT_ACTIVE
        } else {
            REPAINT_IDLE
        }
    }
}

/// Formats drift distance cleanly (`412 m` under 1 km, `12.48 km` at/above 1 km).
pub fn format_distance(meters: f64) -> String {
    let m = if meters.is_finite() && meters > 0.0 {
        meters
    } else {
        0.0
    };
    if m < 1_000.0 {
        format!("{m:.0} m")
    } else {
        format!("{:.2} km", m * 0.001)
    }
}

/// Formats a Forza gear byte (`0 = R`, `1..=10 = 1..10`, `11 = N`).
pub fn format_gear(gear: u8) -> &'static str {
    match gear {
        0 => "R",
        1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        5 => "5",
        6 => "6",
        7 => "7",
        8 => "8",
        9 => "9",
        10 => "10",
        _ => "N",
    }
}

/// Formats a nanosecond latency value into a compact microsecond/millisecond string.
pub fn format_latency_ns(ns: u64) -> String {
    if ns >= 1_000_000 {
        format!("{:.2} ms", ns as f64 / 1_000_000.0)
    } else {
        format!("{:.1} us", ns as f64 / 1_000.0)
    }
}
