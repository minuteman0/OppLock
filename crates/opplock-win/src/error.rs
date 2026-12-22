//! Unified error type for `opplock-win`.

use std::fmt;

/// Result alias for native Windows operations.
pub type WinResult<T> = Result<T, WinError>;

/// Errors produced by the native Windows hardware, driver, timer, and process layer.
#[derive(Debug)]
pub enum WinError {
    /// Win32 API failure with API name, error code, and human-readable message.
    Win32 {
        api: &'static str,
        code: u32,
        message: String,
    },
    /// `CfgMgr32` (`CONFIGRET`) error code.
    CfgMgr { api: &'static str, code: u32 },
    /// `ViGEmBus` client/target error.
    Vigem(String),
    /// Native HID (`hidapi`) error.
    Hid(String),
    /// Another `OppLock` instance already holds the singleton mutex.
    AlreadyRunning,
    /// `\\.\HidHide` device symlink could not be opened (driver missing or unavailable).
    HidHideUnavailable,
    /// `DeviceIoControl` against `\\.\HidHide` failed.
    HidHideIoctl { ioctl: u32, code: u32 },
    /// Standard I/O error (e.g., crash-safe ledger persistence).
    Io(std::io::Error),
    /// The user declined the Windows UAC elevation prompt (`ERROR_CANCELLED`).
    ElevationCancelled,
    /// Operation requires administrator privileges.
    PrivilegeRequired(&'static str),
    /// Invalid argument, state, or data format.
    Invalid(String),
}

impl WinError {
    /// Constructs a [`WinError::Win32`] from the current thread's `GetLastError` value.
    #[cold]
    #[inline(never)]
    pub fn from_last_error(api: &'static str) -> Self {
        let err = windows::core::Error::from_win32();
        Self::from_windows_error(api, &err)
    }

    /// Constructs a [`WinError::Win32`] from an explicit Win32 error code.
    #[cold]
    #[inline(never)]
    pub fn from_win32_code(api: &'static str, code: u32) -> Self {
        let hresult = windows::core::HRESULT::from_win32(code);
        let err = windows::core::Error::from_hresult(hresult);
        Self::Win32 {
            api,
            code,
            message: err.message(),
        }
    }

    /// Constructs a [`WinError::Win32`] from a [`windows::core::Error`].
    #[cold]
    #[inline(never)]
    pub fn from_windows_error(api: &'static str, err: &windows::core::Error) -> Self {
        let raw = err.code().0 as u32;
        // Extract Win32 error code when HRESULT uses FACILITY_WIN32 (0x8007xxxx).
        let code = if (raw & 0xFFFF_0000) == 0x8007_0000 {
            raw & 0xFFFF
        } else {
            raw
        };
        Self::Win32 {
            api,
            code,
            message: err.message(),
        }
    }
}

impl fmt::Display for WinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win32 { api, code, message } => {
                write!(f, "Win32 API `{api}` failed (code 0x{code:08X}): {message}")
            }
            Self::CfgMgr { api, code } => {
                write!(f, "CfgMgr32 `{api}` failed (CONFIGRET 0x{code:08X})")
            }
            Self::Vigem(msg) => write!(f, "ViGEmBus error: {msg}"),
            Self::Hid(msg) => write!(f, "HID error: {msg}"),
            Self::AlreadyRunning => write!(f, "another OppLock instance is already running"),
            Self::HidHideUnavailable => {
                write!(f, "HidHide driver device (\\\\.\\HidHide) is unavailable")
            }
            Self::HidHideIoctl { ioctl, code } => {
                write!(
                    f,
                    "HidHide IOCTL 0x{ioctl:08X} failed (Win32 code 0x{code:08X})"
                )
            }
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::ElevationCancelled => write!(f, "UAC elevation prompt was cancelled by the user"),
            Self::PrivilegeRequired(op) => {
                write!(f, "administrator privileges required for {op}")
            }
            Self::Invalid(msg) => write!(f, "invalid argument/state: {msg}"),
        }
    }
}

impl std::error::Error for WinError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for WinError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<windows::core::Error> for WinError {
    fn from(err: windows::core::Error) -> Self {
        Self::from_windows_error("windows", &err)
    }
}

impl From<vigem_client::Error> for WinError {
    fn from(err: vigem_client::Error) -> Self {
        Self::Vigem(err.to_string())
    }
}

impl From<hidapi::HidError> for WinError {
    fn from(err: hidapi::HidError) -> Self {
        Self::Hid(err.to_string())
    }
}
