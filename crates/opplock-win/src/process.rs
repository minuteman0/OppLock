//! Process utilities: singleton mutex + quit event handover, elevation check,
//! native `ShellExecuteW("runas")`, parent console attach, and Forza process detection.

#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, GetLastError, HANDLE,
    STILL_ACTIVE, WAIT_OBJECT_0,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetCurrentProcess, GetExitCodeProcess,
    OpenEventW, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, ReleaseMutex,
    SetEvent, WaitForSingleObject,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use crate::error::{WinError, WinResult};

/// Default named mutex ensuring a single running `OppLock` instance.
pub const SINGLETON_MUTEX_NAME: &str = "Global\\OppLockSingleton";
/// Default named event used to ask an existing `OppLock` instance to exit cleanly (handover).
pub const QUIT_EVENT_NAME: &str = "Global\\OppLockQuitEvent";

/// Encodes a Rust string slice as a NUL-terminated UTF-16 wide string vector.
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

/// Encodes a filesystem [`Path`] as a NUL-terminated UTF-16 wide string vector.
pub(crate) fn path_to_wide_null(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// RAII guard holding the named singleton mutex and listening on the handover quit event.
pub struct SingletonGuard {
    mutex: HANDLE,
    quit_event: HANDLE,
}

// SAFETY: Both kernel handles are uniquely owned by `SingletonGuard`.
unsafe impl Send for SingletonGuard {}

impl SingletonGuard {
    /// Acquires the default `OppLock` singleton mutex and handover quit event.
    pub fn acquire() -> WinResult<Self> {
        Self::acquire_named(SINGLETON_MUTEX_NAME, QUIT_EVENT_NAME)
    }

    /// Acquires a custom-named singleton mutex and quit event (also used by unit tests).
    pub fn acquire_named(mutex_name: &str, event_name: &str) -> WinResult<Self> {
        let mutex_wide = to_wide_null(mutex_name);
        let event_wide = to_wide_null(event_name);

        // SAFETY: `mutex_wide` is NUL-terminated UTF-16; handle is closed on error or in `Drop`.
        let mutex = unsafe {
            match CreateMutexW(None, true, PCWSTR(mutex_wide.as_ptr())) {
                Ok(h) => {
                    if GetLastError() == ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(h);
                        return Err(WinError::AlreadyRunning);
                    }
                    h
                }
                Err(e) => {
                    let code = (e.code().0 as u32) & 0xFFFF;
                    if code == ERROR_ACCESS_DENIED.0 {
                        // Elevated instance already holds the Global\ mutex.
                        return Err(WinError::AlreadyRunning);
                    }
                    return Err(WinError::from_windows_error("CreateMutexW", &e));
                }
            }
        };

        // SAFETY: `event_wide` is NUL-terminated UTF-16; manual-reset event starts non-signaled.
        let quit_event = unsafe {
            match CreateEventW(None, true, false, PCWSTR(event_wide.as_ptr())) {
                Ok(h) => h,
                Err(e) => {
                    let _ = ReleaseMutex(mutex);
                    let _ = CloseHandle(mutex);
                    return Err(WinError::from_windows_error("CreateEventW", &e));
                }
            }
        };

        Ok(Self { mutex, quit_event })
    }

    /// Non-blocking check returning `true` if another process signaled our handover quit event.
    #[inline]
    pub fn quit_requested(&self) -> bool {
        // SAFETY: `self.quit_event` is a valid event handle owned by `self`.
        unsafe { WaitForSingleObject(self.quit_event, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for SingletonGuard {
    fn drop(&mut self) {
        // SAFETY: Both handles are owned by `self` and released once on drop.
        unsafe {
            if !self.quit_event.is_invalid() {
                let _ = CloseHandle(self.quit_event);
            }
            if !self.mutex.is_invalid() {
                let _ = ReleaseMutex(self.mutex);
                let _ = CloseHandle(self.mutex);
            }
        }
    }
}

/// Signals an existing `OppLock` instance to exit cleanly so a newly elevated instance can take over.
pub fn signal_existing_to_quit() -> bool {
    signal_named_to_quit(QUIT_EVENT_NAME)
}

/// Signals a custom-named quit event. Returns `true` if the event existed and was signaled.
pub fn signal_named_to_quit(event_name: &str) -> bool {
    let wide = to_wide_null(event_name);
    // SAFETY: `wide` is NUL-terminated UTF-16; handle is closed immediately after signaling.
    unsafe {
        let Ok(handle) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wide.as_ptr())) else {
            return false;
        };
        let ok = SetEvent(handle).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}

/// Returns `true` if a Windows process with `pid` currently exists and has not exited.
///
/// Used by the crash-recovery cloak journal to ensure a live sibling instance's active
/// `HidHide` session is never prematurely reverted while still running.
pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    // SAFETY: Opens a minimal query-only handle to check process exit status and closes it immediately.
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(handle) => {
                let mut exit_code = 0u32;
                let ok = GetExitCodeProcess(handle, &raw mut exit_code).is_ok();
                let _ = CloseHandle(handle);
                ok && exit_code == STILL_ACTIVE.0 as u32
            }
            Err(e) => {
                // `ERROR_ACCESS_DENIED` means the process exists (e.g., elevated) even though
                // our standard token cannot open it.
                let code = (e.code().0 as u32) & 0xFFFF;
                code == ERROR_ACCESS_DENIED.0
            }
        }
    }
}

/// Returns `true` if the current process token is elevated (Administrator).
pub fn is_admin() -> bool {
    // SAFETY: Queries the current process access token using stack-allocated structs and closes
    // the token handle before returning.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut out_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &raw mut out_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Attaches a GUI-subsystem process to its parent console (e.g., for CLI flags like `--check-drivers`).
pub fn attach_parent_console() -> bool {
    // SAFETY: Standard Win32 call; harmless if there is no parent console.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS).is_ok() }
}

/// Quotes a single command-line argument according to MSVC `CommandLineToArgvW` rules.
pub fn format_windows_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".to_string();
    }
    let needs_quotes = arg
        .chars()
        .any(|c| c == ' ' || c == '\t' || c == '"' || c == '\n' || c == '\r');
    if !needs_quotes {
        return arg.to_string();
    }

    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            // Double preceding backslashes and escape the quote.
            for _ in 0..=(backslashes * 2) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    // Double any trailing backslashes before the closing quote.
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Joins multiple command-line arguments into a Windows parameter string.
pub fn join_windows_args(args: &[&str]) -> String {
    let mut out = String::new();
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&format_windows_arg(arg));
    }
    out
}

/// Launches `exe_path` elevated via native `ShellExecuteW("runas")` with zero subprocess shells.
pub fn launch_elevated_executable(exe_path: &Path, args: &[&str]) -> WinResult<()> {
    let verb = to_wide_null("runas");
    let file = path_to_wide_null(exe_path);
    let joined_params = join_windows_args(args);
    let params_wide = if joined_params.is_empty() {
        None
    } else {
        Some(to_wide_null(&joined_params))
    };
    let params_pcwstr = params_wide
        .as_ref()
        .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr()));

    // SAFETY: All UTF-16 buffers remain alive for the duration of `ShellExecuteW`.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params_pcwstr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    let code = result.0 as isize;
    if code > 32 {
        return Ok(());
    }

    // `ShellExecuteW` returns <= 32 on failure; inspect `GetLastError` for UAC cancellation.
    // SAFETY: Reading thread-local Win32 error code.
    let last_err = unsafe { GetLastError() };
    if last_err == ERROR_CANCELLED || code == 5 {
        return Err(WinError::ElevationCancelled);
    }

    Err(WinError::from_win32_code(
        "ShellExecuteW(runas)",
        if last_err.0 != 0 {
            last_err.0
        } else {
            code.max(0) as u32
        },
    ))
}

/// Relaunches the currently running executable with UAC elevation (`ShellExecuteW("runas")`).
pub fn relaunch_elevated(extra_args: &[&str]) -> WinResult<()> {
    let exe_path = std::env::current_exe()?;
    launch_elevated_executable(&exe_path, extra_args)
}

/// Running Windows process summary returned by [`enumerate_processes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub exe_name: String,
}

/// Enumerates running Windows processes via `CreateToolhelp32Snapshot`.
pub fn enumerate_processes() -> WinResult<Vec<ProcessInfo>> {
    // SAFETY: Standard ToolHelp snapshot lifecycle; handle is always closed before return.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
            .map_err(|e| WinError::from_windows_error("CreateToolhelp32Snapshot", &e))?;

        let mut processes = Vec::with_capacity(128);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if Process32FirstW(snapshot, &raw mut entry).is_ok() {
            loop {
                let nul_pos = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
                processes.push(ProcessInfo {
                    pid: entry.th32ProcessID,
                    exe_name,
                });

                entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
                if Process32NextW(snapshot, &raw mut entry).is_err() {
                    break;
                }
            }
        }

        let _ = CloseHandle(snapshot);
        Ok(processes)
    }
}

/// Recognized Forza Horizon game titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForzaTitle {
    ForzaHorizon6,
    ForzaHorizon5,
    ForzaHorizon4,
    ForzaOther,
}

impl ForzaTitle {
    /// Short badge label for UI and logs.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::ForzaHorizon6 => "FH6",
            Self::ForzaHorizon5 => "FH5",
            Self::ForzaHorizon4 => "FH4",
            Self::ForzaOther => "Forza",
        }
    }
}

/// Running Forza game process detected via `ToolHelp` snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedGame {
    pub title: ForzaTitle,
    pub exe_name: String,
    pub pid: u32,
}

/// Classifies an executable name into a [`ForzaTitle`] if it matches Forza Horizon / Motorsport.
pub fn match_forza_exe(exe_name: &str) -> Option<ForzaTitle> {
    let lower = exe_name.to_ascii_lowercase();
    if lower == "forzahorizon6.exe" || lower.starts_with("forzahorizon6_") {
        Some(ForzaTitle::ForzaHorizon6)
    } else if lower == "forzahorizon5.exe" || lower.starts_with("forzahorizon5_") {
        Some(ForzaTitle::ForzaHorizon5)
    } else if lower == "forzahorizon4.exe" || lower.starts_with("forzahorizon4_") {
        Some(ForzaTitle::ForzaHorizon4)
    } else if lower.contains("forzahorizon") || lower.starts_with("forza_gaming") {
        Some(ForzaTitle::ForzaOther)
    } else {
        None
    }
}

/// Scans running processes and returns the first detected Forza Horizon instance, if any.
pub fn detect_running_game() -> WinResult<Option<DetectedGame>> {
    let processes = enumerate_processes()?;
    Ok(find_forza_in_processes(&processes))
}

/// Pure helper selecting a Forza process from a snapshot list (prefers FH6 > FH5 > FH4 > Other).
pub fn find_forza_in_processes(processes: &[ProcessInfo]) -> Option<DetectedGame> {
    let mut best: Option<(u8, &ProcessInfo, ForzaTitle)> = None;
    for proc_info in processes {
        if let Some(title) = match_forza_exe(&proc_info.exe_name) {
            let rank = match title {
                ForzaTitle::ForzaHorizon6 => 0,
                ForzaTitle::ForzaHorizon5 => 1,
                ForzaTitle::ForzaHorizon4 => 2,
                ForzaTitle::ForzaOther => 3,
            };
            if best.is_none_or(|(best_rank, _, _)| rank < best_rank) {
                best = Some((rank, proc_info, title));
            }
        }
    }
    best.map(|(_, info, title)| DetectedGame {
        title,
        exe_name: info.exe_name.clone(),
        pid: info.pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_arg_quoting_rules() {
        assert_eq!(format_windows_arg(""), "\"\"");
        assert_eq!(format_windows_arg("--dry-run"), "--dry-run");
        assert_eq!(format_windows_arg("hello world"), "\"hello world\"");
        assert_eq!(format_windows_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(
            format_windows_arg("C:\\Program Files\\"),
            "\"C:\\Program Files\\\\\""
        );
        assert_eq!(format_windows_arg("a\\\"b"), "\"a\\\\\\\"b\"");
        assert_eq!(
            join_windows_args(&["--auto-heal", "C:\\My Path\\", "--port", "21337"]),
            "--auto-heal \"C:\\My Path\\\\\" --port 21337"
        );
    }

    #[test]
    fn singleton_guard_blocks_second_holder_and_supports_quit_signal() {
        let pid = std::process::id();
        let mutex_name = format!("Local\\OppLockTestMutex_{pid}");
        let event_name = format!("Local\\OppLockTestQuit_{pid}");

        let guard = SingletonGuard::acquire_named(&mutex_name, &event_name).expect("first acquire");
        assert!(!guard.quit_requested());

        let second = SingletonGuard::acquire_named(&mutex_name, &event_name);
        assert!(matches!(second, Err(WinError::AlreadyRunning)));

        assert!(signal_named_to_quit(&event_name));
        assert!(guard.quit_requested());

        drop(guard);

        // Once dropped, acquiring again must succeed.
        let third = SingletonGuard::acquire_named(&mutex_name, &event_name).expect("reacquire");
        assert!(!third.quit_requested());
    }

    #[test]
    fn forza_detection_prefers_newer_horizon_titles() {
        assert_eq!(
            match_forza_exe("ForzaHorizon6.exe"),
            Some(ForzaTitle::ForzaHorizon6)
        );
        assert_eq!(
            match_forza_exe("ForzaHorizon5.exe"),
            Some(ForzaTitle::ForzaHorizon5)
        );
        assert_eq!(
            match_forza_exe("forzahorizon4.exe"),
            Some(ForzaTitle::ForzaHorizon4)
        );
        assert_eq!(
            match_forza_exe("forza_gaming.desktop.x64_release_final.exe"),
            Some(ForzaTitle::ForzaOther)
        );
        assert_eq!(match_forza_exe("notepad.exe"), None);

        let procs = vec![
            ProcessInfo {
                pid: 100,
                exe_name: "explorer.exe".to_string(),
            },
            ProcessInfo {
                pid: 200,
                exe_name: "ForzaHorizon4.exe".to_string(),
            },
            ProcessInfo {
                pid: 300,
                exe_name: "ForzaHorizon5.exe".to_string(),
            },
        ];
        let detected = find_forza_in_processes(&procs).expect("should detect FH5");
        assert_eq!(detected.title, ForzaTitle::ForzaHorizon5);
        assert_eq!(detected.pid, 300);
    }

    #[test]
    fn enumerate_processes_returns_current_process() {
        let procs = enumerate_processes().expect("enumerate processes");
        let my_pid = std::process::id();
        assert!(procs.iter().any(|p| p.pid == my_pid));
    }
}
