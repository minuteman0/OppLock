//! Native Windows driver detection (`ViGEmBus` & `HidHide`), `drivers-manifest.json`
//! deserialization, and semantic version gating (zero runtime subprocesses).

#![allow(unsafe_code)]

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows::core::PCWSTR;

use crate::error::{WinError, WinResult};
use crate::hidhide::{HidHideController, Win32HidHideTransport};
use crate::process::to_wide_null;

const UNINSTALL_KEYS: [&str; 2] = [
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
];

/// Display name substrings identifying Nefarius `ViGEmBus` (both v1.22+ and legacy MSI).
pub const VIGEM_DISPLAY_NAME_PATTERNS: [&str; 2] =
    ["ViGEm Bus Driver", "Virtual Gamepad Emulation"];

/// Display name substring identifying Nefarius `HidHide`.
pub const HIDHIDE_DISPLAY_NAME_PATTERNS: [&str; 1] = ["HidHide"];

/// Detected installation state for a single kernel driver.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub display_name: Option<String>,
    pub service_present: bool,
    pub device_link_present: bool,
}

/// Combined native driver probe report (`ViGEmBus` + `HidHide`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverProbeReport {
    pub vigem: DriverStatus,
    pub hidhide: DriverStatus,
}

/// Single driver entry inside `installer/drivers-manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverManifestEntry {
    pub name: String,
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub silent_args: Vec<String>,
}

/// Parsed `installer/drivers-manifest.json` structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverManifest {
    pub vigembus: DriverManifestEntry,
    pub hidhide: DriverManifestEntry,
}

impl DriverManifest {
    /// Parses a `drivers-manifest.json` document and validates basic invariants.
    pub fn from_json_str(json: &str) -> WinResult<Self> {
        let manifest: Self = serde_json::from_str(json)
            .map_err(|e| WinError::Invalid(format!("invalid driver manifest JSON: {e}")))?;
        validate_manifest_entry(&manifest.vigembus)?;
        validate_manifest_entry(&manifest.hidhide)?;
        Ok(manifest)
    }
}

fn validate_manifest_entry(entry: &DriverManifestEntry) -> WinResult<()> {
    if entry.name.trim().is_empty() {
        return Err(WinError::Invalid(
            "driver manifest entry has empty name".to_string(),
        ));
    }
    if parse_version(&entry.version).is_none() {
        return Err(WinError::Invalid(format!(
            "driver manifest entry `{}` has invalid version `{}`",
            entry.name, entry.version
        )));
    }
    let sha_ok = entry.sha256.len() == 64 && entry.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !sha_ok {
        return Err(WinError::Invalid(format!(
            "driver manifest entry `{}` has invalid SHA-256 `{}`",
            entry.name, entry.sha256
        )));
    }
    Ok(())
}

/// Recommended installation/upgrade action for a driver against a required minimum version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverAction {
    UpToDate,
    Install { required: String },
    Upgrade { installed: String, required: String },
}

/// Parses a dotted numeric version string (e.g. `"1.22.0"`, `"v1.5.230.0"`) into up to 4 parts.
pub fn parse_version(raw: &str) -> Option<(u32, u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = [0u32; 4];
    let mut count = 0usize;
    for segment in trimmed.split('.') {
        if count >= 4 {
            break;
        }
        // Strip trailing pre-release suffix like `-beta` or `+build`.
        let numeric: String = segment.chars().take_while(char::is_ascii_digit).collect();
        if numeric.is_empty() {
            return None;
        }
        parts[count] = numeric.parse::<u32>().ok()?;
        count += 1;
    }
    if count == 0 {
        None
    } else {
        Some((parts[0], parts[1], parts[2], parts[3]))
    }
}

/// Returns `true` if `installed` is strictly older than `required`.
pub fn is_version_older(installed: &str, required: &str) -> bool {
    match (parse_version(installed), parse_version(required)) {
        (Some(inst), Some(req)) => inst < req,
        _ => false,
    }
}

/// Evaluates whether a driver should be installed, upgraded, or left untouched.
pub fn decide_driver_action(status: &DriverStatus, required_version: &str) -> DriverAction {
    if !status.installed {
        return DriverAction::Install {
            required: required_version.to_string(),
        };
    }

    if let Some(ref inst) = status.version
        && is_version_older(inst, required_version)
    {
        return DriverAction::Upgrade {
            installed: inst.clone(),
            required: required_version.to_string(),
        };
    }

    DriverAction::UpToDate
}

/// Pure matcher recognizing `ViGEmBus` uninstall display names (both v1.22+ and legacy MSI).
pub fn matches_vigem_display_name(display_name: &str) -> bool {
    let lower = display_name.to_ascii_lowercase();
    VIGEM_DISPLAY_NAME_PATTERNS
        .iter()
        .any(|pat| lower.contains(&pat.to_ascii_lowercase()))
}

/// Pure matcher recognizing `HidHide` uninstall display names.
pub fn matches_hidhide_display_name(display_name: &str) -> bool {
    let lower = display_name.to_ascii_lowercase();
    HIDHIDE_DISPLAY_NAME_PATTERNS
        .iter()
        .any(|pat| lower.contains(&pat.to_ascii_lowercase()))
}

// ── Native HKLM Registry helpers ────────────────────────────────────────────

fn reg_key_exists(root: HKEY, subkey: &str) -> bool {
    let wide = to_wide_null(subkey);
    let mut handle = HKEY::default();
    // SAFETY: Standard read-only registry open + immediate close.
    let rc = unsafe { RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), 0, KEY_READ, &raw mut handle) };
    if rc == ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(handle);
        }
        true
    } else {
        false
    }
}

fn reg_read_string(key: HKEY, value_name: &str) -> Option<String> {
    let wide_name = to_wide_null(value_name);
    let mut val_type = windows::Win32::System::Registry::REG_VALUE_TYPE(0);
    let mut size_bytes = 0u32;

    // SAFETY: Queries required byte size of a string value.
    let rc = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&raw mut val_type),
            None,
            Some(&raw mut size_bytes),
        )
    };
    if rc != ERROR_SUCCESS || size_bytes < 2 {
        return None;
    }

    let mut buf = vec![0u8; size_bytes as usize];
    // SAFETY: Reads value into `buf` of length `size_bytes`.
    let rc = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&raw mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&raw mut size_bytes),
        )
    };
    if rc != ERROR_SUCCESS || val_type != REG_SZ {
        return None;
    }

    let u16s: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    let s = String::from_utf16_lossy(&u16s);
    if s.is_empty() { None } else { Some(s) }
}

fn find_uninstall_entry<F>(matcher: F) -> Option<(String, Option<String>)>
where
    F: Fn(&str) -> bool,
{
    for base in UNINSTALL_KEYS {
        let wide_base = to_wide_null(base);
        let mut parent = HKEY::default();
        // SAFETY: Read-only HKLM enumeration.
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(wide_base.as_ptr()),
                0,
                KEY_READ,
                &raw mut parent,
            )
        };
        if rc != ERROR_SUCCESS {
            continue;
        }

        let mut index = 0u32;
        let mut name_buf = [0u16; 256];
        let mut found = None;

        loop {
            let mut name_len = name_buf.len() as u32;
            // SAFETY: Enumerates child key name into `name_buf`.
            let enum_rc = unsafe {
                RegEnumKeyExW(
                    parent,
                    index,
                    windows::core::PWSTR(name_buf.as_mut_ptr()),
                    &raw mut name_len,
                    None,
                    windows::core::PWSTR::null(),
                    None,
                    None,
                )
            };
            if enum_rc != ERROR_SUCCESS {
                break;
            }
            index += 1;

            let mut subkey = HKEY::default();
            // SAFETY: `name_buf` is NUL-terminated by `RegEnumKeyExW`.
            let open_rc = unsafe {
                RegOpenKeyExW(
                    parent,
                    PCWSTR(name_buf.as_ptr()),
                    0,
                    KEY_READ,
                    &raw mut subkey,
                )
            };
            if open_rc == ERROR_SUCCESS {
                if let Some(display_name) = reg_read_string(subkey, "DisplayName")
                    && matcher(&display_name)
                {
                    let version = reg_read_string(subkey, "DisplayVersion");
                    found = Some((display_name, version));
                }
                // SAFETY: Closes opened subkey handle.
                unsafe {
                    let _ = RegCloseKey(subkey);
                }
            }
            if found.is_some() {
                break;
            }
        }

        // SAFETY: Closes parent Uninstall key handle.
        unsafe {
            let _ = RegCloseKey(parent);
        }
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Probes `ViGEmBus` installation via HKLM Services and Uninstall registry entries.
pub fn probe_vigembus() -> DriverStatus {
    let service_present = reg_key_exists(
        HKEY_LOCAL_MACHINE,
        "SYSTEM\\CurrentControlSet\\Services\\ViGEmBus",
    );
    let uninstall = find_uninstall_entry(matches_vigem_display_name);

    let (display_name, version) = match uninstall {
        Some((name, ver)) => (Some(name), ver),
        None => (None, None),
    };

    let installed = service_present || display_name.is_some();

    DriverStatus {
        installed,
        version,
        display_name,
        service_present,
        device_link_present: service_present,
    }
}

/// Probes `HidHide` installation via HKLM Services, Uninstall registry, and `\\.\HidHide` link.
pub fn probe_hidhide() -> DriverStatus {
    let service_present = reg_key_exists(
        HKEY_LOCAL_MACHINE,
        "SYSTEM\\CurrentControlSet\\Services\\HidHide",
    );
    let device_link_present = HidHideController::<Win32HidHideTransport>::new().is_available();
    let uninstall = find_uninstall_entry(matches_hidhide_display_name);

    let (display_name, version) = match uninstall {
        Some((name, ver)) => (Some(name), ver),
        None => (None, None),
    };

    let installed = service_present || device_link_present || display_name.is_some();

    DriverStatus {
        installed,
        version,
        display_name,
        service_present,
        device_link_present,
    }
}

/// Probes both `ViGEmBus` and `HidHide` natively without launching any subprocesses.
pub fn probe_drivers() -> DriverProbeReport {
    DriverProbeReport {
        vigem: probe_vigembus(),
        hidhide: probe_hidhide(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vigem_and_hidhide_display_name_matching() {
        assert!(matches_vigem_display_name("Nefarius ViGEm Bus Driver"));
        assert!(matches_vigem_display_name("ViGEm Bus Driver 1.22.0"));
        assert!(matches_vigem_display_name(
            "Nefarius Virtual Gamepad Emulation Bus"
        ));
        assert!(!matches_vigem_display_name("Microsoft Xbox Accessories"));

        assert!(matches_hidhide_display_name("Nefarius HidHide"));
        assert!(matches_hidhide_display_name("HidHide 1.5.230"));
        assert!(!matches_hidhide_display_name("ViGEm Bus Driver"));
    }

    #[test]
    fn parse_version_and_ordering() {
        assert_eq!(parse_version("1.22.0"), Some((1, 22, 0, 0)));
        assert_eq!(parse_version("v1.5.230.0"), Some((1, 5, 230, 0)));
        assert_eq!(parse_version("1.22.0-rc1"), Some((1, 22, 0, 0)));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("abc"), None);

        assert!(is_version_older("1.17.333", "1.22.0"));
        assert!(is_version_older("1.2.128", "1.5.230"));
        assert!(!is_version_older("1.22.0", "1.22.0"));
        assert!(!is_version_older("1.23.0", "1.22.0"));
    }

    #[test]
    fn decide_driver_action_handles_install_upgrade_and_uptodate() {
        let missing = DriverStatus::default();
        assert_eq!(
            decide_driver_action(&missing, "1.22.0"),
            DriverAction::Install {
                required: "1.22.0".to_string()
            }
        );

        let old = DriverStatus {
            installed: true,
            version: Some("1.17.333".to_string()),
            ..Default::default()
        };
        assert_eq!(
            decide_driver_action(&old, "1.22.0"),
            DriverAction::Upgrade {
                installed: "1.17.333".to_string(),
                required: "1.22.0".to_string(),
            }
        );

        let current = DriverStatus {
            installed: true,
            version: Some("1.22.0".to_string()),
            ..Default::default()
        };
        assert_eq!(
            decide_driver_action(&current, "1.22.0"),
            DriverAction::UpToDate
        );

        // Installed via service key with unknown version string -> assume up to date rather than forcing reinstall.
        let unknown_ver = DriverStatus {
            installed: true,
            version: None,
            service_present: true,
            ..Default::default()
        };
        assert_eq!(
            decide_driver_action(&unknown_ver, "1.22.0"),
            DriverAction::UpToDate
        );
    }

    #[test]
    fn driver_manifest_json_parsing_and_validation() {
        let valid_json = r#"{
            "vigembus": {
                "name": "ViGEmBus",
                "version": "1.22.0",
                "url": "https://example.invalid/ViGEmBus_1.22.0_x64_x86_arm64.exe",
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "silent_args": ["/qn", "/norestart"]
            },
            "hidhide": {
                "name": "HidHide",
                "version": "1.5.230",
                "url": "https://example.invalid/HidHide_1.5.230_x64.exe",
                "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
                "silent_args": ["/quiet", "/norestart"]
            }
        }"#;
        let manifest = DriverManifest::from_json_str(valid_json).expect("valid manifest");
        assert_eq!(manifest.vigembus.version, "1.22.0");
        assert_eq!(manifest.hidhide.version, "1.5.230");

        let bad_sha = valid_json.replace(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "short",
        );
        assert!(DriverManifest::from_json_str(&bad_sha).is_err());
    }

    #[test]
    fn live_probe_drivers_succeeds_without_panicking() {
        let _report = probe_drivers();
    }
}
