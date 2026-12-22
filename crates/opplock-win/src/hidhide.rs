//! Direct `\\.\HidHide` `DeviceIoControl` bindings, RAII [`HidHideGuard`],
//! `SetConsoleCtrlHandler` + panic-hook safety net, and PID-liveness-aware
//! crash-recovery journal (`cloak_journal.json`).

#![allow(unsafe_code)]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    BOOL, CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GENERIC_READ,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    QueryDosDeviceW,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

use crate::devnode::is_virtual_bus_marker;
use crate::error::{WinError, WinResult};
use crate::process::{is_process_alive, to_wide_null};

/// Kernel symlink exposed by Nefarius `HidHide`.
pub const HIDHIDE_DEVICE_PATH: &str = "\\\\.\\HidHide";

/// Public Nefarius `HidHide` IOCTL codes (`CTL_CODE(32769, 2048..2055, METHOD_BUFFERED, FILE_READ_DATA)`).
pub const IOCTL_GET_WHITELIST: u32 = 0x8001_6000;
pub const IOCTL_SET_WHITELIST: u32 = 0x8001_6004;
pub const IOCTL_GET_BLACKLIST: u32 = 0x8001_6008;
pub const IOCTL_SET_BLACKLIST: u32 = 0x8001_600C;
pub const IOCTL_GET_ACTIVE: u32 = 0x8001_6010;
pub const IOCTL_SET_ACTIVE: u32 = 0x8001_6014;
pub const IOCTL_GET_WLINV: u32 = 0x8001_6018;
pub const IOCTL_SET_WLINV: u32 = 0x8001_601C;

/// Schema version for [`CloakJournal`].
pub const CLOAK_JOURNAL_SCHEMA: u32 = 1;
/// Filename of the unified crash-recovery cloak journal inside `%APPDATA%\OppLock\`.
pub const CLOAK_JOURNAL_FILE: &str = "cloak_journal.json";

/// Returns the default `%APPDATA%\OppLock` state directory.
pub fn default_state_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("OppLock")
    } else {
        std::env::temp_dir().join("OppLock")
    }
}

/// Encodes a slice of Rust strings into a Windows `REG_MULTI_SZ` UTF-16LE byte buffer.
pub fn encode_multi_sz_utf16(items: &[String]) -> Vec<u8> {
    let mut wide: Vec<u16> = Vec::new();
    for item in items {
        if item.is_empty() {
            continue;
        }
        wide.extend(item.encode_utf16());
        wide.push(0);
    }
    wide.push(0);

    let mut bytes = Vec::with_capacity(wide.len() * 2);
    for unit in wide {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// Decodes a Windows `REG_MULTI_SZ` UTF-16LE byte buffer into non-empty strings.
pub fn decode_multi_sz_utf16(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Vec<u16> = Vec::new();
    for chunk in bytes.chunks_exact(2) {
        let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
        if unit == 0 {
            if current.is_empty() {
                break;
            }
            out.push(String::from_utf16_lossy(&current));
            current.clear();
        } else {
            current.push(unit);
        }
    }
    if !current.is_empty() {
        out.push(String::from_utf16_lossy(&current));
    }
    out
}

/// Converts a Windows DOS path (e.g. `C:\Program Files\OppLock\opplock.exe`) into an NT device
/// path (`\Device\HarddiskVolume3\Program Files\OppLock\opplock.exe`) required by `HidHide`.
pub fn dos_path_to_nt_device_path(path: &Path) -> WinResult<String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    if trimmed.starts_with("\\Device\\") {
        return Ok(trimmed.to_string());
    }

    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || bytes[1] != b':' || !bytes[0].is_ascii_alphabetic() {
        return Err(WinError::Invalid(format!(
            "cannot convert non-drive path to NT device path: {trimmed}"
        )));
    }

    let drive = &trimmed[..2];
    let rest = &trimmed[2..];
    let wide_drive = to_wide_null(drive);
    let mut out_buf = vec![0u16; 512];

    // SAFETY: `wide_drive` is NUL-terminated; `out_buf` is a valid mutable UTF-16 slice.
    let len = unsafe { QueryDosDeviceW(PCWSTR(wide_drive.as_ptr()), Some(&mut out_buf)) };
    if len == 0 {
        return Err(WinError::from_last_error("QueryDosDeviceW"));
    }

    let nul = out_buf
        .iter()
        .take(len as usize)
        .position(|&c| c == 0)
        .unwrap_or(len as usize);
    let device_prefix = String::from_utf16_lossy(&out_buf[..nul]);
    Ok(format!("{device_prefix}{rest}"))
}

/// Low-level IOCTL transport abstraction for `\\.\HidHide` (enables deterministic mock tests).
pub trait HidHideTransport: Send + Sync {
    /// Returns `true` if `\\.\HidHide` is reachable.
    fn is_available(&self) -> bool;

    /// Executes a `HidHide` IOCTL.
    fn ioctl(&self, code: u32, input: &[u8], output: &mut [u8]) -> WinResult<usize>;
}

/// Production Win32 transport talking directly to `\\.\HidHide` via `CreateFileW` + `DeviceIoControl`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Win32HidHideTransport;

impl Win32HidHideTransport {
    fn open_device() -> WinResult<windows::Win32::Foundation::HANDLE> {
        let wide = to_wide_null(HIDHIDE_DEVICE_PATH);
        // SAFETY: Standard Win32 device open on `\\.\HidHide`.
        unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|e| {
            let code = (e.code().0 as u32) & 0xFFFF;
            if code == ERROR_FILE_NOT_FOUND.0 || code == ERROR_PATH_NOT_FOUND.0 {
                WinError::HidHideUnavailable
            } else {
                WinError::from_windows_error("CreateFileW(\\\\.\\HidHide)", &e)
            }
        })
    }
}

impl HidHideTransport for Win32HidHideTransport {
    fn is_available(&self) -> bool {
        if let Ok(handle) = Self::open_device() {
            // SAFETY: Immediately close probe handle.
            unsafe {
                let _ = CloseHandle(handle);
            }
            true
        } else {
            false
        }
    }

    fn ioctl(&self, code: u32, input: &[u8], output: &mut [u8]) -> WinResult<usize> {
        let handle = Self::open_device()?;
        let mut bytes_returned = 0u32;

        let in_ptr = if input.is_empty() {
            None
        } else {
            Some(input.as_ptr().cast())
        };
        let out_ptr = if output.is_empty() {
            None
        } else {
            Some(output.as_mut_ptr().cast())
        };

        // SAFETY: Buffers are valid for their respective byte lengths for the duration of the call.
        let res = unsafe {
            DeviceIoControl(
                handle,
                code,
                in_ptr,
                input.len() as u32,
                out_ptr,
                output.len() as u32,
                Some(&raw mut bytes_returned),
                None,
            )
        };

        // SAFETY: Always close the exclusive device handle before returning.
        unsafe {
            let _ = CloseHandle(handle);
        }

        res.map_err(|e| {
            let win32_code = (e.code().0 as u32) & 0xFFFF;
            WinError::HidHideIoctl {
                ioctl: code,
                code: win32_code,
            }
        })?;

        Ok(bytes_returned as usize)
    }
}

/// High-level `HidHide` controller operating over any [`HidHideTransport`].
#[derive(Debug, Clone)]
pub struct HidHideController<T: HidHideTransport = Win32HidHideTransport> {
    transport: T,
}

impl HidHideController<Win32HidHideTransport> {
    /// Creates a controller targeting the live `\\.\HidHide` driver.
    pub const fn new() -> Self {
        Self {
            transport: Win32HidHideTransport,
        }
    }
}

impl Default for HidHideController<Win32HidHideTransport> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: HidHideTransport> HidHideController<T> {
    /// Creates a controller backed by a custom transport (e.g., [`InMemoryHidHideTransport`]).
    pub const fn with_transport(transport: T) -> Self {
        Self { transport }
    }

    /// Reference to the underlying transport.
    pub const fn transport(&self) -> &T {
        &self.transport
    }

    /// Returns `true` if `\\.\HidHide` is present and reachable.
    pub fn is_available(&self) -> bool {
        self.transport.is_available()
    }

    fn get_multi_sz(&self, ioctl_code: u32) -> WinResult<Vec<String>> {
        let needed = self.transport.ioctl(ioctl_code, &[], &mut [])?;
        if needed == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; needed];
        let read = self.transport.ioctl(ioctl_code, &[], &mut buf)?;
        Ok(decode_multi_sz_utf16(&buf[..read]))
    }

    fn set_multi_sz(&self, ioctl_code: u32, items: &[String]) -> WinResult<()> {
        let encoded = encode_multi_sz_utf16(items);
        let _ = self.transport.ioctl(ioctl_code, &encoded, &mut [])?;
        Ok(())
    }

    fn get_bool(&self, ioctl_code: u32) -> WinResult<bool> {
        let mut out = [0u8; 1];
        let n = self.transport.ioctl(ioctl_code, &[], &mut out)?;
        Ok(n >= 1 && out[0] != 0)
    }

    fn set_bool(&self, ioctl_code: u32, value: bool) -> WinResult<()> {
        let input = [u8::from(value)];
        let _ = self.transport.ioctl(ioctl_code, &input, &mut [])?;
        Ok(())
    }

    /// Reads the list of whitelisted application NT device paths.
    pub fn get_whitelist(&self) -> WinResult<Vec<String>> {
        self.get_multi_sz(IOCTL_GET_WHITELIST)
    }

    /// Replaces the application whitelist (NT device paths).
    pub fn set_whitelist(&self, apps: &[String]) -> WinResult<()> {
        self.set_multi_sz(IOCTL_SET_WHITELIST, apps)
    }

    /// Reads the list of cloaked (blacklisted) HID device instance IDs.
    pub fn get_blacklist(&self) -> WinResult<Vec<String>> {
        self.get_multi_sz(IOCTL_GET_BLACKLIST)
    }

    /// Replaces the cloaked HID device instance ID blacklist.
    pub fn set_blacklist(&self, devices: &[String]) -> WinResult<()> {
        self.set_multi_sz(IOCTL_SET_BLACKLIST, devices)
    }

    /// Returns whether `HidHide` cloaking is currently active.
    pub fn get_active(&self) -> WinResult<bool> {
        self.get_bool(IOCTL_GET_ACTIVE)
    }

    /// Enables or disables `HidHide` cloaking globally.
    pub fn set_active(&self, active: bool) -> WinResult<()> {
        self.set_bool(IOCTL_SET_ACTIVE, active)
    }

    /// Returns whether application whitelist inversion mode is enabled.
    pub fn get_inverse(&self) -> WinResult<bool> {
        self.get_bool(IOCTL_GET_WLINV)
    }

    /// Sets application whitelist inversion mode (`false` = normal allow-listed apps can see devices).
    pub fn set_inverse(&self, inverse: bool) -> WinResult<()> {
        self.set_bool(IOCTL_SET_WLINV, inverse)
    }
}

/// Versioned write-ahead crash-recovery journal stored in `%APPDATA%\OppLock\cloak_journal.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloakJournal {
    pub schema_version: u32,
    pub owner_pid: u32,
    pub created_unix_s: u64,
    pub baseline_active: bool,
    pub baseline_inverse: bool,
    pub owned_devices: Vec<String>,
    pub owned_apps: Vec<String>,
}

/// Filters candidate device instance IDs down to physical controllers safe to cloak with
/// **zero artificial settle delay**: excludes known virtual-bus markers and any instance IDs
/// captured synchronously during our own `VirtualXboxPad::connect()`.
pub fn filter_cloakable_devices(
    candidates: &[String],
    excluded_virtual_ids: &[String],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in candidates {
        let id = raw.trim().to_ascii_uppercase();
        if id.is_empty()
            || is_virtual_bus_marker(&id)
            || excluded_virtual_ids
                .iter()
                .any(|v| v.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        if seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> WinResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| WinError::Invalid(format!("serialize json: {e}")))?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn journal_path(state_dir: &Path) -> PathBuf {
    state_dir.join(CLOAK_JOURNAL_FILE)
}

fn remove_ignore_missing(path: &Path) {
    let _ = std::fs::remove_file(path);
}

fn apply_journal_restore<T: HidHideTransport>(
    controller: &HidHideController<T>,
    journal: &CloakJournal,
) -> WinResult<()> {
    if !journal.owned_devices.is_empty() {
        let mut bl = controller.get_blacklist()?;
        bl.retain(|dev| {
            !journal
                .owned_devices
                .iter()
                .any(|added| added.eq_ignore_ascii_case(dev))
        });
        controller.set_blacklist(&bl)?;
    }

    if !journal.owned_apps.is_empty() {
        let mut wl = controller.get_whitelist()?;
        wl.retain(|app| {
            !journal
                .owned_apps
                .iter()
                .any(|added| added.eq_ignore_ascii_case(app))
        });
        controller.set_whitelist(&wl)?;
    }

    controller.set_inverse(journal.baseline_inverse)?;
    controller.set_active(journal.baseline_active)?;
    Ok(())
}

/// Recovers controller visibility if a previous crashed `OppLock` session left a journal behind.
///
/// When `respect_live_owner` is `true`, verifies via Win32 `OpenProcess` that `owner_pid` is no
/// longer running (unless `owner_pid == current_pid`) before reverting driver state, preventing
/// a secondary probe from clobbering an active session.
pub fn recover_abandoned_journal<T: HidHideTransport>(
    controller: &HidHideController<T>,
    state_dir: &Path,
    respect_live_owner: bool,
) -> WinResult<bool> {
    let path = journal_path(state_dir);
    let Ok(contents) = std::fs::read_to_string(&path) else {
        return Ok(false);
    };
    let Ok(journal) = serde_json::from_str::<CloakJournal>(&contents) else {
        remove_ignore_missing(&path);
        return Ok(false);
    };

    if respect_live_owner
        && journal.owner_pid != 0
        && journal.owner_pid != std::process::id()
        && is_process_alive(journal.owner_pid)
    {
        return Ok(false);
    }

    apply_journal_restore(controller, &journal)?;
    remove_ignore_missing(&path);
    Ok(true)
}

// ── Global emergency cleanup (SetConsoleCtrlHandler + panic hook) ───────────

static EMERGENCY_INSTALL: Once = Once::new();
static EMERGENCY_STATE_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn run_emergency_restore() {
    let dir = {
        let guard = EMERGENCY_STATE_DIR
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.clone()
    };
    if let Some(state_dir) = dir {
        let controller = HidHideController::new();
        let _ = recover_abandoned_journal(&controller, &state_dir, false);
    }
}

unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> BOOL {
    run_emergency_restore();
    BOOL(0)
}

/// Installs the process-wide `SetConsoleCtrlHandler` and panic hook once so controller visibility
/// is always restored even on Ctrl-C, console close, logoff, or unexpected panic.
pub fn install_emergency_cleanup_hooks() {
    EMERGENCY_INSTALL.call_once(|| {
        // SAFETY: `console_ctrl_handler` is a valid `extern "system"` callback matching `PHANDLER_ROUTINE`.
        unsafe {
            let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), true);
        }

        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            run_emergency_restore();
            prev_hook(panic_info);
        }));
    });
}

/// RAII guard that activates `HidHide` cloaking with write-ahead journal protection and guarantees
/// clean restoration on [`Drop`], Ctrl-C, console close, or Rust panic.
pub struct HidHideGuard<T: HidHideTransport = Win32HidHideTransport> {
    controller: HidHideController<T>,
    state_dir: PathBuf,
    journal: CloakJournal,
    armed: bool,
    register_global_emergency: bool,
}

impl HidHideGuard<Win32HidHideTransport> {
    /// Activates live `HidHide` cloaking using `%APPDATA%\OppLock` as the crash-safe journal directory.
    pub fn activate_live(
        allowlisted_nt_paths: &[String],
        device_instance_ids: &[String],
        excluded_virtual_ids: &[String],
    ) -> WinResult<Self> {
        install_emergency_cleanup_hooks();
        Self::activate_with_transport(
            HidHideController::new(),
            default_state_dir(),
            allowlisted_nt_paths,
            device_instance_ids,
            excluded_virtual_ids,
            true,
        )
    }
}

impl<T: HidHideTransport> HidHideGuard<T> {
    /// Activates `HidHide` cloaking against `controller` with write-ahead journal in `state_dir`.
    pub fn activate_with_transport(
        controller: HidHideController<T>,
        state_dir: PathBuf,
        allowlisted_nt_paths: &[String],
        device_instance_ids: &[String],
        excluded_virtual_ids: &[String],
        register_global_emergency: bool,
    ) -> WinResult<Self> {
        // Recover any abandoned journal from a prior crashed/handed-over session first.
        let _ = recover_abandoned_journal(&controller, &state_dir, true);

        let cloakable = filter_cloakable_devices(device_instance_ids, excluded_virtual_ids);

        let baseline_active = controller.get_active()?;
        let baseline_inverse = controller.get_inverse()?;
        let mut whitelist = controller.get_whitelist()?;
        let mut blacklist = controller.get_blacklist()?;

        let mut owned_apps = Vec::new();
        for app in allowlisted_nt_paths {
            let trimmed = app.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !whitelist.iter().any(|w| w.eq_ignore_ascii_case(trimmed)) {
                whitelist.push(trimmed.to_string());
                owned_apps.push(trimmed.to_string());
            }
        }

        let mut owned_devices = Vec::new();
        for dev in &cloakable {
            if !blacklist.iter().any(|b| b.eq_ignore_ascii_case(dev)) {
                blacklist.push(dev.clone());
                owned_devices.push(dev.clone());
            }
        }

        let journal = CloakJournal {
            schema_version: CLOAK_JOURNAL_SCHEMA,
            owner_pid: std::process::id(),
            created_unix_s: current_unix_seconds(),
            baseline_active,
            baseline_inverse,
            owned_devices,
            owned_apps,
        };

        // Write-ahead persistence BEFORE mutating kernel driver state.
        atomic_write_json(&journal_path(&state_dir), &journal)?;

        if register_global_emergency {
            let mut slot = EMERGENCY_STATE_DIR
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = Some(state_dir.clone());
        }

        let apply_result = (|| -> WinResult<()> {
            if !journal.owned_apps.is_empty() {
                controller.set_whitelist(&whitelist)?;
            }
            if !journal.owned_devices.is_empty() {
                controller.set_blacklist(&blacklist)?;
            }
            if baseline_inverse {
                controller.set_inverse(false)?;
            }
            if !cloakable.is_empty() && !baseline_active {
                controller.set_active(true)?;
            }
            Ok(())
        })();

        if let Err(err) = apply_result {
            let _ = apply_journal_restore(&controller, &journal);
            remove_ignore_missing(&journal_path(&state_dir));
            if register_global_emergency {
                let mut slot = EMERGENCY_STATE_DIR
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *slot = None;
            }
            return Err(err);
        }

        Ok(Self {
            controller,
            state_dir,
            journal,
            armed: true,
            register_global_emergency,
        })
    }

    /// Currently active write-ahead journal snapshot.
    pub const fn journal(&self) -> &CloakJournal {
        &self.journal
    }

    /// Reference to the underlying controller.
    pub const fn controller(&self) -> &HidHideController<T> {
        &self.controller
    }

    /// Reconciles newly hot-plugged physical controllers into the active cloak list.
    pub fn sync_devices(
        &mut self,
        device_instance_ids: &[String],
        excluded_virtual_ids: &[String],
    ) -> WinResult<usize> {
        if !self.armed {
            return Ok(0);
        }
        let cloakable = filter_cloakable_devices(device_instance_ids, excluded_virtual_ids);
        if cloakable.is_empty() {
            return Ok(0);
        }

        let mut blacklist = self.controller.get_blacklist()?;
        let mut newly_added = 0usize;
        for dev in cloakable {
            if !blacklist.iter().any(|b| b.eq_ignore_ascii_case(&dev)) {
                blacklist.push(dev.clone());
                self.journal.owned_devices.push(dev);
                newly_added += 1;
            }
        }

        if newly_added > 0 {
            atomic_write_json(&journal_path(&self.state_dir), &self.journal)?;
            self.controller.set_blacklist(&blacklist)?;
            if !self.controller.get_active()? {
                self.controller.set_active(true)?;
            }
        }

        Ok(newly_added)
    }

    /// Explicitly restores `HidHide` state and deletes the journal.
    pub fn restore(mut self) -> WinResult<()> {
        self.restore_inner()
    }

    /// Disarms the guard WITHOUT reverting driver state, resetting `owner_pid = 0` in the
    /// journal so a newly elevated instance immediately takes ownership without flicker.
    pub fn release_for_elevation(mut self) {
        self.armed = false;
        self.journal.owner_pid = 0;
        let _ = atomic_write_json(&journal_path(&self.state_dir), &self.journal);
        if self.register_global_emergency {
            let mut slot = EMERGENCY_STATE_DIR
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = None;
        }
    }

    fn restore_inner(&mut self) -> WinResult<()> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        let res = apply_journal_restore(&self.controller, &self.journal);
        if res.is_ok() {
            remove_ignore_missing(&journal_path(&self.state_dir));
        }
        if self.register_global_emergency {
            let mut slot = EMERGENCY_STATE_DIR
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = None;
        }
        res
    }
}

impl<T: HidHideTransport> Drop for HidHideGuard<T> {
    fn drop(&mut self) {
        let _ = self.restore_inner();
    }
}

/// In-memory mock `HidHide` IOCTL driver state for deterministic unit and supervisor tests.
#[derive(Debug, Clone, Default)]
pub struct InMemoryHidHideState {
    pub available: bool,
    pub active: bool,
    pub inverse: bool,
    pub whitelist: Vec<String>,
    pub blacklist: Vec<String>,
}

/// Thread-safe mock [`HidHideTransport`] implementing the exact `0x80016000..=0x8001601C` protocol.
#[derive(Debug, Clone)]
pub struct InMemoryHidHideTransport {
    state: Arc<Mutex<InMemoryHidHideState>>,
}

impl InMemoryHidHideTransport {
    /// Creates an available mock `HidHide` transport initialized with clean empty state.
    pub fn new() -> Self {
        Self::with_state(InMemoryHidHideState {
            available: true,
            ..Default::default()
        })
    }

    /// Creates a mock transport from an explicit initial state.
    pub fn with_state(state: InMemoryHidHideState) -> Self {
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// Clones a snapshot of the current mock driver state.
    pub fn snapshot(&self) -> InMemoryHidHideState {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Default for InMemoryHidHideTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl HidHideTransport for InMemoryHidHideTransport {
    fn is_available(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .available
    }

    fn ioctl(&self, code: u32, input: &[u8], output: &mut [u8]) -> WinResult<usize> {
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !st.available {
            return Err(WinError::HidHideUnavailable);
        }

        match code {
            IOCTL_GET_WHITELIST => {
                let encoded = encode_multi_sz_utf16(&st.whitelist);
                if output.is_empty() {
                    return Ok(encoded.len());
                }
                let n = encoded.len().min(output.len());
                output[..n].copy_from_slice(&encoded[..n]);
                Ok(n)
            }
            IOCTL_SET_WHITELIST => {
                st.whitelist = decode_multi_sz_utf16(input);
                Ok(0)
            }
            IOCTL_GET_BLACKLIST => {
                let encoded = encode_multi_sz_utf16(&st.blacklist);
                if output.is_empty() {
                    return Ok(encoded.len());
                }
                let n = encoded.len().min(output.len());
                output[..n].copy_from_slice(&encoded[..n]);
                Ok(n)
            }
            IOCTL_SET_BLACKLIST => {
                st.blacklist = decode_multi_sz_utf16(input);
                Ok(0)
            }
            IOCTL_GET_ACTIVE => {
                if output.is_empty() {
                    Ok(0)
                } else {
                    output[0] = u8::from(st.active);
                    Ok(1)
                }
            }
            IOCTL_SET_ACTIVE => {
                st.active = input.first().copied().unwrap_or(0) != 0;
                Ok(0)
            }
            IOCTL_GET_WLINV => {
                if output.is_empty() {
                    Ok(0)
                } else {
                    output[0] = u8::from(st.inverse);
                    Ok(1)
                }
            }
            IOCTL_SET_WLINV => {
                st.inverse = input.first().copied().unwrap_or(0) != 0;
                Ok(0)
            }
            _ => Err(WinError::HidHideIoctl {
                ioctl: code,
                code: 0x0000_0057,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "opplock_hidhide_test_{}_{}",
            label,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn multi_sz_utf16_roundtrip_and_empty() {
        let empty: Vec<String> = Vec::new();
        let enc_empty = encode_multi_sz_utf16(&empty);
        assert_eq!(enc_empty, vec![0, 0]);
        assert_eq!(decode_multi_sz_utf16(&enc_empty), Vec::<String>::new());

        let items = vec![
            "\\Device\\HarddiskVolume3\\OppLock\\opplock.exe".to_string(),
            "HID\\VID_045E&PID_0B12\\8&1234".to_string(),
        ];
        let enc = encode_multi_sz_utf16(&items);
        let dec = decode_multi_sz_utf16(&enc);
        assert_eq!(dec, items);
    }

    #[test]
    fn dos_path_to_nt_device_path_resolves_current_exe() {
        let exe = std::env::current_exe().expect("current_exe");
        let nt = dos_path_to_nt_device_path(&exe).expect("convert to NT device path");
        assert!(nt.starts_with("\\Device\\"), "unexpected NT path: {nt}");
    }

    #[test]
    fn mock_transport_ioctl_roundtrip() {
        let transport = InMemoryHidHideTransport::new();
        let ctrl = HidHideController::with_transport(transport);
        assert!(ctrl.is_available());
        assert!(!ctrl.get_active().unwrap());
        assert!(!ctrl.get_inverse().unwrap());

        ctrl.set_whitelist(&["\\Device\\HarddiskVolume3\\opplock.exe".to_string()])
            .unwrap();
        ctrl.set_blacklist(&["HID\\VID_054C&PID_0CE6\\1".to_string()])
            .unwrap();
        ctrl.set_inverse(false).unwrap();
        ctrl.set_active(true).unwrap();

        assert_eq!(
            ctrl.get_whitelist().unwrap(),
            vec!["\\Device\\HarddiskVolume3\\opplock.exe".to_string()]
        );
        assert_eq!(
            ctrl.get_blacklist().unwrap(),
            vec!["HID\\VID_054C&PID_0CE6\\1".to_string()]
        );
        assert!(ctrl.get_active().unwrap());
    }

    #[test]
    fn guard_preserves_existing_user_entries_and_restores_on_drop() {
        let dir = temp_state_dir("drop_restore");
        let transport = InMemoryHidHideTransport::with_state(InMemoryHidHideState {
            available: true,
            active: false,
            inverse: false,
            whitelist: vec!["\\Device\\HarddiskVolume3\\UserApp.exe".to_string()],
            blacklist: vec!["HID\\USER_EXISTING\\1".to_string()],
        });
        let ctrl = HidHideController::with_transport(transport.clone());

        let excluded_virtual = vec!["HID\\VID_045E&PID_028E\\OUR_VIGEM".to_string()];

        {
            let guard = HidHideGuard::activate_with_transport(
                ctrl,
                dir.clone(),
                &["\\Device\\HarddiskVolume3\\opplock.exe".to_string()],
                &[
                    "HID\\VID_045E&PID_028E\\OUR_VIGEM".to_string(),
                    "ROOT\\SYSTEM\\0000".to_string(),
                    "HID\\VID_054C&PID_0CE6\\PHYSICAL_1".to_string(),
                ],
                &excluded_virtual,
                false,
            )
            .expect("activate guard");

            let st = transport.snapshot();
            assert!(st.active);
            assert_eq!(st.whitelist.len(), 2);
            assert_eq!(st.blacklist.len(), 2);
            assert!(
                st.blacklist
                    .contains(&"HID\\VID_054C&PID_0CE6\\PHYSICAL_1".to_string())
            );
            assert!(
                !st.blacklist
                    .iter()
                    .any(|id| id.contains("OUR_VIGEM") || id.contains("ROOT"))
            );
            assert!(journal_path(&dir).exists());
            drop(guard);
        }

        let st = transport.snapshot();
        assert!(!st.active);
        assert_eq!(
            st.whitelist,
            vec!["\\Device\\HarddiskVolume3\\UserApp.exe".to_string()]
        );
        assert_eq!(st.blacklist, vec!["HID\\USER_EXISTING\\1".to_string()]);
        assert!(!journal_path(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn elevation_release_and_crash_recovery_restore_state() {
        let dir = temp_state_dir("elevation_recover");
        let transport = InMemoryHidHideTransport::new();
        let ctrl = HidHideController::with_transport(transport.clone());

        let guard = HidHideGuard::activate_with_transport(
            ctrl.clone(),
            dir.clone(),
            &["\\Device\\HarddiskVolume3\\opplock.exe".to_string()],
            &["HID\\VID_045E&PID_0B12\\PAD1".to_string()],
            &[],
            false,
        )
        .expect("activate");
        guard.release_for_elevation();

        assert!(transport.snapshot().active);
        assert!(journal_path(&dir).exists());

        let recovered = recover_abandoned_journal(&ctrl, &dir, true).expect("recover");
        assert!(recovered);
        let st = transport.snapshot();
        assert!(!st.active);
        assert_eq!(st.whitelist, Vec::<String>::new());
        assert_eq!(st.blacklist, Vec::<String>::new());
        assert!(!journal_path(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
