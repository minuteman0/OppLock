//! Native `CfgMgr32` positive `PnP` bus-tree classification, `IOCTL_USB_HUB_CYCLE_PORT`
//! port cycling, and safe physical gamepad USB recovery (zero runtime subprocesses).

#![allow(unsafe_code)]

use std::collections::{BTreeSet, HashSet};
use std::mem::size_of;
use std::time::Duration;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DISABLE_UI_NOT_OK, CM_Disable_DevNode, CM_Enable_DevNode,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_DevNode_PropertyW, CM_Get_Device_IDW,
    CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CM_Get_Parent,
    CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_Address, DEVPKEY_Device_Class, DEVPKEY_Device_LocationInfo,
    DEVPKEY_Device_Service, DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT32, DEVPROPTYPE,
};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::{GUID, PCWSTR};

use crate::error::{WinError, WinResult};
use crate::input::hid::{HID_USAGE_GAMEPAD, HID_USAGE_JOYSTICK, HID_USAGE_PAGE_GENERIC_DESKTOP};
use crate::process::to_wide_null;

/// Public Windows WDK `IOCTL_USB_HUB_CYCLE_PORT` (`CTL_CODE(FILE_DEVICE_USB, 273, METHOD_BUFFERED, FILE_ANY_ACCESS)`).
pub const IOCTL_USB_HUB_CYCLE_PORT: u32 = 0x0022_0444;

/// Standard Windows USB Hub device interface class GUID (`{F18A0E88-C30C-11D0-8815-00A0C906BED8}`).
pub const GUID_DEVINTERFACE_USB_HUB: GUID =
    GUID::from_u128(0xF18A_0E88_C30C_11D0_8815_00A0_C906_BED8);

/// Public WDK `USB_CYCLE_PORT_PARAMS` layout for `IOCTL_USB_HUB_CYCLE_PORT`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct UsbCyclePortParams {
    connection_index: u32,
    status: u32,
}

/// Positive hardware-bus classification derived from a device's live `CfgMgr32` ancestor chain.
///
/// Using positive allowlist classification (requiring a verified physical hardware bus anchor
/// under `PCI\` or `ACPI\` and rejecting any virtual/software bus ancestor) is strictly safer
/// than maintaining a string blacklist, and cleanly distinguishes Bluetooth gamepads (cloakable
/// via `HidHide`) from wired/dongle USB gamepads (cloakable AND eligible for USB port cycling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceBusKind {
    /// Physically connected through a real USB hub anchored on a `PCI\` or `ACPI\` host controller.
    PhysicalUsb,
    /// Physically paired over a real Bluetooth radio anchored on a hardware host controller.
    PhysicalBluetooth,
    /// Virtual bus (`ViGEmBus`, `vJoy`, root-enumerated, software, or unrecognized tree).
    VirtualOrSystem,
}

impl DeviceBusKind {
    /// Returns `true` when this device is a genuine physical controller safe to cloak via `HidHide`.
    #[inline]
    pub const fn is_physical_controller(self) -> bool {
        matches!(self, Self::PhysicalUsb | Self::PhysicalBluetooth)
    }

    /// Returns `true` when this device sits on a physical USB hub port safe for `IOCTL_USB_HUB_CYCLE_PORT`.
    #[inline]
    pub const fn is_usb_cyclable(self) -> bool {
        matches!(self, Self::PhysicalUsb)
    }
}

/// Resolved physical USB hub symlink and 1-based port index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UsbPortTarget {
    pub hub_path: String,
    pub port_number: u32,
}

/// Summary returned by [`heal_connected_pads_usb_only`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HealSummary {
    pub cycled: usize,
    pub skipped_non_usb: usize,
    pub failed: usize,
    pub errors: Vec<String>,
}

/// Returns `true` if a device instance ID or Windows driver service name belongs to a known
/// virtual gamepad bus or software device enumerator.
pub fn is_virtual_bus_marker(id_or_service: &str) -> bool {
    let upper = id_or_service.trim().to_ascii_uppercase();
    if upper.is_empty() {
        return true;
    }
    upper.contains("VIGEM")
        || upper.contains("NEFARIUS")
        || upper.contains("VJOY")
        || upper.contains("HIDGUARDIAN")
        || upper.starts_with("ROOT\\")
        || upper.starts_with("SWD\\")
        || upper == "VIGEMBUS"
}

/// Pure positive bus-tree classifier over an ordered ancestor chain `[leaf, parent, ..., root]`.
///
/// Rules:
/// 1. Any virtual/software bus marker anywhere in the chain immediately yields [`DeviceBusKind::VirtualOrSystem`].
/// 2. The chain MUST terminate on a genuine hardware host controller (`PCI\` or `ACPI\`) before
///    the `PnP` tree sentinel (`HTREE\ROOT\0`).
/// 3. If a Bluetooth enumerator (`BTHENUM\`, `BTHLE`, `BTH\`) is present under a real host bus,
///    returns [`DeviceBusKind::PhysicalBluetooth`].
/// 4. Otherwise, if a `USB\` node is present under a real host bus, returns [`DeviceBusKind::PhysicalUsb`].
/// 5. Any unrecognized or unanchored topology fails closed to [`DeviceBusKind::VirtualOrSystem`].
pub fn classify_ancestor_chain(ancestors: &[&str]) -> DeviceBusKind {
    if ancestors.is_empty() {
        return DeviceBusKind::VirtualOrSystem;
    }

    let mut saw_usb = false;
    let mut saw_bluetooth = false;
    let mut anchored_to_hardware = false;

    for raw in ancestors {
        let upper = raw.trim().to_ascii_uppercase();
        if upper.is_empty() {
            return DeviceBusKind::VirtualOrSystem;
        }
        // Windows PnP root sentinel and the standard ACPI HAL root terminate every real
        // hardware branch (e.g. `PCI\... -> ACPI\PNP0A08\0 -> ACPI_HAL\PNP0C08\0 -> ROOT\ACPI_HAL\0000 -> HTREE\ROOT\0`).
        if upper.starts_with("HTREE\\") || upper.starts_with("ROOT\\ACPI_HAL\\") {
            break;
        }
        if is_virtual_bus_marker(&upper) {
            return DeviceBusKind::VirtualOrSystem;
        }
        if upper.starts_with("BTHENUM\\")
            || upper.starts_with("BTHLE")
            || upper.starts_with("BTH\\")
        {
            saw_bluetooth = true;
        }
        if upper.starts_with("USB\\") {
            saw_usb = true;
        }
        if upper.starts_with("PCI\\") || upper.starts_with("ACPI\\") {
            anchored_to_hardware = true;
        }
    }

    if !anchored_to_hardware {
        return DeviceBusKind::VirtualOrSystem;
    }
    if saw_bluetooth {
        DeviceBusKind::PhysicalBluetooth
    } else if saw_usb {
        DeviceBusKind::PhysicalUsb
    } else {
        DeviceBusKind::VirtualOrSystem
    }
}

/// Converts a Windows HID device interface path (e.g., `\\?\hid#vid_045e&pid_0b12#...#{guid}`)
/// into a canonical `PnP` device instance ID (`HID\VID_045E&PID_0B12\...`).
pub fn hid_path_to_instance_id(path: &str) -> Option<String> {
    let trimmed = path.trim();
    let body = trimmed
        .strip_prefix("\\\\?\\")
        .or_else(|| trimmed.strip_prefix("\\\\.\\"))
        .unwrap_or(trimmed);

    // Strip trailing `#{interface-guid}` if present.
    let without_guid = match body.rfind("#{") {
        Some(idx) => &body[..idx],
        None => body,
    };

    if without_guid.is_empty() {
        return None;
    }

    let instance = without_guid.replace('#', "\\").to_ascii_uppercase();
    if instance.contains('\\') {
        Some(instance)
    } else {
        None
    }
}

/// Parses a 1-based USB port number from a Windows `LocationInfo` string (e.g. `"Port_#0003.Hub_#0002"`).
pub fn parse_port_number_from_location(location_info: &str) -> Option<u32> {
    let lower = location_info.to_ascii_lowercase();
    let idx = lower.find("port_#")?;
    let rest = &lower[idx + 6..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    let port = digits.parse::<u32>().ok()?;
    if port > 0 { Some(port) } else { None }
}

/// Deduplicates [`UsbPortTarget`] entries canonically by `(hub_path_lowercase, port_number)`,
/// dropping invalid `port_number == 0` entries and returning a deterministic order.
pub fn dedup_usb_targets(targets: Vec<UsbPortTarget>) -> Vec<UsbPortTarget> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(targets.len());
    for target in targets {
        if target.port_number == 0 || target.hub_path.is_empty() {
            continue;
        }
        let key = (target.hub_path.to_ascii_lowercase(), target.port_number);
        if seen.insert(key) {
            out.push(target);
        }
    }
    out
}

/// Reads the `PnP` Device Instance ID for a `CfgMgr32` devnode handle.
fn cm_get_device_id(devinst: u32) -> WinResult<String> {
    let mut buf = [0u16; 512];
    // SAFETY: `buf` is a valid mutable wide-char buffer of `buf.len()` elements.
    let cr = unsafe { CM_Get_Device_IDW(devinst, &mut buf, 0) };
    if cr != CR_SUCCESS {
        return Err(WinError::CfgMgr {
            api: "CM_Get_Device_IDW",
            code: cr.0,
        });
    }
    let nul = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(String::from_utf16_lossy(&buf[..nul]))
}

/// Queries a `u32` device property (such as `DEVPKEY_Device_Address`) on a devnode.
fn cm_get_u32_property(
    devinst: u32,
    key: &windows::Win32::Devices::Properties::DEVPROPKEY,
) -> Option<u32> {
    let mut prop_type = DEVPROPTYPE(0);
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: Stack pointers match the requested size.
    let cr = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &raw mut prop_type,
            Some((&raw mut value).cast::<u8>()),
            &raw mut size,
            0,
        )
    };
    if cr == CR_SUCCESS && prop_type == DEVPROP_TYPE_UINT32 {
        Some(value)
    } else {
        None
    }
}

/// Queries a UTF-16 string device property (such as `DEVPKEY_Device_LocationInfo` or `DEVPKEY_Device_Service`).
fn cm_get_string_property(
    devinst: u32,
    key: &windows::Win32::Devices::Properties::DEVPROPKEY,
) -> Option<String> {
    let mut prop_type = DEVPROPTYPE(0);
    let mut size_bytes = 0u32;
    // SAFETY: First call queries required buffer size in bytes.
    let _ = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &raw mut prop_type,
            None,
            &raw mut size_bytes,
            0,
        )
    };
    if size_bytes < 2 {
        return None;
    }

    let mut buf = vec![0u8; size_bytes as usize];
    // SAFETY: `buf` is sized to `size_bytes`.
    let cr = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &raw mut prop_type,
            Some(buf.as_mut_ptr()),
            &raw mut size_bytes,
            0,
        )
    };
    if cr != CR_SUCCESS || prop_type != DEVPROP_TYPE_STRING {
        return None;
    }

    let u16s: Vec<u16> = buf
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&c| c != 0)
        .collect();
    Some(String::from_utf16_lossy(&u16s))
}

/// Resolves the first present `GUID_DEVINTERFACE_USB_HUB` symlink for a given hub device instance ID.
fn get_usb_hub_interface_path(hub_instance_id: &str) -> Option<String> {
    let wide_id = to_wide_null(hub_instance_id);
    let hub_guid = GUID_DEVINTERFACE_USB_HUB;
    let mut list_len = 0u32;
    // SAFETY: Queries required UTF-16 character count for the multi-sz interface list.
    let cr = unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &raw mut list_len,
            &raw const hub_guid,
            PCWSTR(wide_id.as_ptr()),
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if cr != CR_SUCCESS || list_len <= 1 {
        return None;
    }

    let mut buf = vec![0u16; list_len as usize];
    // SAFETY: `buf` is sized to `list_len` UTF-16 code units.
    let cr = unsafe {
        CM_Get_Device_Interface_ListW(
            &raw const hub_guid,
            PCWSTR(wide_id.as_ptr()),
            &mut buf,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if cr != CR_SUCCESS {
        return None;
    }

    let first_nul = buf.iter().position(|&c| c == 0)?;
    if first_nul == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..first_nul]))
}

/// Walks the live `CfgMgr32` ancestor chain of `instance_id` to classify its physical hardware bus.
///
/// Inspects both instance IDs and kernel driver service names (`DEVPKEY_Device_Service`) along
/// the path up to the `PnP` root, guaranteeing that `ViGEmBus` virtual pads and software devices
/// are deterministically classified as [`DeviceBusKind::VirtualOrSystem`] with zero settle delay.
pub fn classify_device_bus(instance_id: &str) -> DeviceBusKind {
    if is_virtual_bus_marker(instance_id) {
        return DeviceBusKind::VirtualOrSystem;
    }

    let wide_id = to_wide_null(instance_id);
    let mut current_dn = 0u32;
    // SAFETY: Locates live devnode by NUL-terminated UTF-16 instance ID.
    let cr = unsafe {
        CM_Locate_DevNodeW(
            &raw mut current_dn,
            PCWSTR(wide_id.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if cr != CR_SUCCESS {
        return DeviceBusKind::VirtualOrSystem;
    }

    let mut chain = Vec::with_capacity(16);
    for _ in 0..32 {
        let Ok(id) = cm_get_device_id(current_dn) else {
            break;
        };
        if let Some(svc) = cm_get_string_property(current_dn, &DEVPKEY_Device_Service)
            && is_virtual_bus_marker(&svc)
        {
            return DeviceBusKind::VirtualOrSystem;
        }
        let upper = id.to_ascii_uppercase();
        let is_root = upper.starts_with("HTREE\\") || upper.starts_with("ROOT\\ACPI_HAL\\");
        chain.push(id);
        if is_root {
            break;
        }

        let mut parent_dn = 0u32;
        // SAFETY: Queries parent devnode handle.
        let cr = unsafe { CM_Get_Parent(&raw mut parent_dn, current_dn, 0) };
        if cr != CR_SUCCESS {
            break;
        }
        current_dn = parent_dn;
    }

    let refs: Vec<&str> = chain.iter().map(String::as_str).collect();
    classify_ancestor_chain(&refs)
}

/// Walks the `CfgMgr32` ancestor chain of a verified [`DeviceBusKind::PhysicalUsb`] device
/// to find its immediate parent USB Hub interface and 1-based port number.
pub fn find_usb_hub_and_port(instance_id: &str) -> WinResult<Option<UsbPortTarget>> {
    if !classify_device_bus(instance_id).is_usb_cyclable() {
        return Ok(None);
    }

    let wide_id = to_wide_null(instance_id);
    let mut current_dn = 0u32;
    // SAFETY: Locates live devnode by NUL-terminated UTF-16 instance ID.
    let cr = unsafe {
        CM_Locate_DevNodeW(
            &raw mut current_dn,
            PCWSTR(wide_id.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if cr != CR_SUCCESS {
        return Err(WinError::CfgMgr {
            api: "CM_Locate_DevNodeW",
            code: cr.0,
        });
    }

    for _ in 0..32 {
        let mut parent_dn = 0u32;
        // SAFETY: Queries parent devnode handle.
        let cr = unsafe { CM_Get_Parent(&raw mut parent_dn, current_dn, 0) };
        if cr != CR_SUCCESS {
            return Ok(None);
        }

        let parent_id = cm_get_device_id(parent_dn)?;
        if parent_id.to_ascii_uppercase().starts_with("HTREE\\") {
            return Ok(None);
        }

        if let Some(hub_path) = get_usb_hub_interface_path(&parent_id) {
            let port_number = cm_get_u32_property(current_dn, &DEVPKEY_Device_Address)
                .filter(|&p| p > 0)
                .or_else(|| {
                    cm_get_string_property(current_dn, &DEVPKEY_Device_LocationInfo)
                        .as_deref()
                        .and_then(parse_port_number_from_location)
                });

            if let Some(port) = port_number {
                return Ok(Some(UsbPortTarget {
                    hub_path,
                    port_number: port,
                }));
            }
            return Ok(None);
        }

        current_dn = parent_dn;
    }

    Ok(None)
}

/// Issues `IOCTL_USB_HUB_CYCLE_PORT` to cleanly re-enumerate a single physical USB hub port.
///
/// Requires Administrator privileges on Windows (`ERROR_ACCESS_DENIED` maps to [`WinError::PrivilegeRequired`]).
pub fn cycle_usb_port(target: &UsbPortTarget) -> WinResult<()> {
    if target.port_number == 0 || target.hub_path.is_empty() {
        return Err(WinError::Invalid("invalid USB port target".to_string()));
    }

    let wide_hub = to_wide_null(&target.hub_path);
    // SAFETY: Opens the USB hub device interface handle and closes it before returning.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide_hub.as_ptr()),
            GENERIC_WRITE.0 | GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|e| {
        let code = (e.code().0 as u32) & 0xFFFF;
        if code == ERROR_ACCESS_DENIED.0 {
            WinError::PrivilegeRequired("USB port cycling (IOCTL_USB_HUB_CYCLE_PORT)")
        } else {
            WinError::from_windows_error("CreateFileW(USB Hub)", &e)
        }
    })?;

    let mut params = UsbCyclePortParams {
        connection_index: target.port_number,
        status: 0,
    };
    let mut bytes_returned = 0u32;

    // SAFETY: `params` is a valid `repr(C)` struct matching `USB_CYCLE_PORT_PARAMS`.
    let ioctl_res = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_USB_HUB_CYCLE_PORT,
            Some((&raw const params).cast()),
            size_of::<UsbCyclePortParams>() as u32,
            Some((&raw mut params).cast()),
            size_of::<UsbCyclePortParams>() as u32,
            Some(&raw mut bytes_returned),
            None,
        )
    };

    // SAFETY: Closes uniquely owned hub handle.
    unsafe {
        let _ = CloseHandle(handle);
    }

    ioctl_res.map_err(|e| {
        let code = (e.code().0 as u32) & 0xFFFF;
        if code == ERROR_ACCESS_DENIED.0 {
            WinError::PrivilegeRequired("USB port cycling (IOCTL_USB_HUB_CYCLE_PORT)")
        } else {
            WinError::from_windows_error("DeviceIoControl(IOCTL_USB_HUB_CYCLE_PORT)", &e)
        }
    })
}

/// Restarts a verified physical `PnP` device node via `CM_Disable_DevNode` / `CM_Enable_DevNode`.
pub fn restart_devnode(instance_id: &str) -> WinResult<()> {
    if !classify_device_bus(instance_id).is_physical_controller() {
        return Err(WinError::Invalid(format!(
            "refusing to restart non-physical device node: {instance_id}"
        )));
    }

    let wide_id = to_wide_null(instance_id);
    let mut devinst = 0u32;
    // SAFETY: Locates live devnode.
    let cr = unsafe {
        CM_Locate_DevNodeW(
            &raw mut devinst,
            PCWSTR(wide_id.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if cr != CR_SUCCESS {
        return Err(WinError::CfgMgr {
            api: "CM_Locate_DevNodeW",
            code: cr.0,
        });
    }

    // SAFETY: Disables and then re-enables the validated physical controller devnode.
    let cr_dis = unsafe { CM_Disable_DevNode(devinst, CM_DISABLE_UI_NOT_OK) };
    if cr_dis != CR_SUCCESS {
        return Err(WinError::CfgMgr {
            api: "CM_Disable_DevNode",
            code: cr_dis.0,
        });
    }

    std::thread::sleep(Duration::from_millis(120));

    // SAFETY: Re-enables the devnode.
    let cr_en = unsafe { CM_Enable_DevNode(devinst, 0) };
    if cr_en != CR_SUCCESS {
        return Err(WinError::CfgMgr {
            api: "CM_Enable_DevNode",
            code: cr_en.0,
        });
    }

    Ok(())
}

/// Enumerates all currently present HID gamepad/joystick `PnP` instance IDs (including virtual pads).
///
/// Used around `VirtualXboxPad::connect()` to capture our own newly spawned virtual controller's
/// exact instance IDs synchronously as defense-in-depth alongside [`classify_device_bus`].
pub fn enumerate_all_hid_gamepad_instances() -> WinResult<Vec<String>> {
    let api = hidapi::HidApi::new()?;
    let mut seen = HashSet::new();
    let mut instances = Vec::new();

    for info in api.device_list() {
        if info.usage_page() != HID_USAGE_PAGE_GENERIC_DESKTOP
            || (info.usage() != HID_USAGE_GAMEPAD && info.usage() != HID_USAGE_JOYSTICK)
        {
            continue;
        }
        let path = info.path().to_string_lossy();
        let Some(instance_id) = hid_path_to_instance_id(&path) else {
            continue;
        };
        if seen.insert(instance_id.clone()) {
            instances.push(instance_id);
        }
    }

    Ok(instances)
}

/// Returns `true` if a `PnP` device class or driver service corresponds to an Xbox / `XInput`
/// composite device node (`XnaComposite` / `XboxComposite`) that `HidHide` filters separately
/// from its child `HID\` leaf so `XInput` games cannot read the physical controller directly.
pub(crate) fn is_xinput_cloak_node(class: Option<&str>, service: Option<&str>) -> bool {
    if let Some(cls) = class {
        let upper = cls.trim().to_ascii_uppercase();
        if upper == "XNACOMPOSITE" || upper == "XBOXCOMPOSITE" {
            return true;
        }
    }
    if let Some(svc) = service {
        let upper = svc.trim().to_ascii_uppercase();
        if matches!(
            upper.as_str(),
            "XUSB22" | "XUSB21" | "XBOXGIP" | "DC1-CONTROLLER"
        ) {
            return true;
        }
    }
    false
}

/// Walks immediate ancestors of a verified physical `HID\` gamepad to locate any backing
/// `XnaComposite` (`xusb22`) or `XboxComposite` (`xboxgip`) controller devnode so `HidHide`
/// hides both the HID interface and the `XInput` interface from games.
fn find_xinput_cloak_ancestors(instance_id: &str) -> Vec<String> {
    let wide_id = to_wide_null(instance_id);
    let mut current_dn = 0u32;
    // SAFETY: Locates live devnode by NUL-terminated UTF-16 instance ID.
    let cr = unsafe {
        CM_Locate_DevNodeW(
            &raw mut current_dn,
            PCWSTR(wide_id.as_ptr()),
            CM_LOCATE_DEVNODE_NORMAL,
        )
    };
    if cr != CR_SUCCESS {
        return Vec::new();
    }

    let mut ancestors = Vec::new();
    for _ in 0..8 {
        let mut parent_dn = 0u32;
        // SAFETY: Queries parent devnode handle.
        let cr = unsafe { CM_Get_Parent(&raw mut parent_dn, current_dn, 0) };
        if cr != CR_SUCCESS {
            break;
        }
        let Ok(parent_id) = cm_get_device_id(parent_dn) else {
            break;
        };
        let upper = parent_id.trim().to_ascii_uppercase();
        if upper.is_empty()
            || upper.starts_with("HTREE\\")
            || upper.starts_with("PCI\\")
            || upper.starts_with("ACPI")
            || upper.starts_with("ROOT\\")
            || upper.starts_with("USB\\ROOT_HUB")
            || is_virtual_bus_marker(&upper)
        {
            break;
        }

        let cls = cm_get_string_property(parent_dn, &DEVPKEY_Device_Class);
        let svc = cm_get_string_property(parent_dn, &DEVPKEY_Device_Service);
        if is_xinput_cloak_node(cls.as_deref(), svc.as_deref())
            && classify_device_bus(&upper).is_physical_controller()
        {
            ancestors.push(upper);
        }

        current_dn = parent_dn;
    }

    ancestors
}

/// Enumerates `PnP` device instance IDs of all currently connected **physical** HID gamepads
/// (both wired/dongle USB and Bluetooth) plus their backing `XnaComposite`/`XboxComposite`
/// `XInput` device nodes, excluding `ViGEmBus` and all virtual/system devnodes.
pub fn enumerate_physical_gamepad_instances() -> WinResult<Vec<String>> {
    let all = enumerate_all_hid_gamepad_instances()?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for id in all {
        if !classify_device_bus(&id).is_physical_controller() {
            continue;
        }
        if seen.insert(id.clone()) {
            out.push(id.clone());
        }
        for xinput_parent in find_xinput_cloak_ancestors(&id) {
            if seen.insert(xinput_parent.clone()) {
                out.push(xinput_parent);
            }
        }
    }

    Ok(out)
}

/// Cycles the unique physical USB ports backing the given gamepad device instance IDs.
///
/// If `instance_ids` is `None`, automatically enumerates all connected physical HID gamepads.
/// Deduplicates by `(hub, port)` and skips all non-USB / Bluetooth / virtual devices.
pub fn heal_connected_pads_usb_only(instance_ids: Option<&[String]>) -> WinResult<HealSummary> {
    let discovered;
    let ids: &[String] = if let Some(slice) = instance_ids {
        slice
    } else {
        discovered = enumerate_physical_gamepad_instances()?;
        &discovered
    };

    let mut summary = HealSummary::default();
    let mut targets = Vec::new();

    for id in ids {
        match find_usb_hub_and_port(id) {
            Ok(Some(target)) => targets.push(target),
            Ok(None) => summary.skipped_non_usb += 1,
            Err(err) => {
                summary.failed += 1;
                summary.errors.push(format!("{id}: {err}"));
            }
        }
    }

    let unique_targets = dedup_usb_targets(targets);
    for target in unique_targets {
        match cycle_usb_port(&target) {
            Ok(()) => summary.cycled += 1,
            Err(err) => {
                summary.failed += 1;
                summary.errors.push(format!(
                    "{} port {}: {err}",
                    target.hub_path, target.port_number
                ));
            }
        }
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_bus_classifier_distinguishes_usb_bluetooth_and_virtual() {
        // Real USB controller anchored under PCI -> ACPI -> ACPI_HAL -> ROOT\ACPI_HAL\0000
        // (matching actual Windows 10/11 PnP trees) -> PhysicalUsb.
        let usb_chain = [
            "HID\\VID_045E&PID_0B12\\8&1A2B3C&0&0000",
            "USB\\VID_045E&PID_0B12\\303338343033",
            "USB\\ROOT_HUB30\\4&123456&0&0",
            "PCI\\VEN_8086&DEV_A36D\\3&11583659&0&A0",
            "ACPI\\PNP0A08\\0",
            "ACPI_HAL\\PNP0C08\\0",
            "ROOT\\ACPI_HAL\\0000",
            "HTREE\\ROOT\\0",
        ];
        assert_eq!(
            classify_ancestor_chain(&usb_chain),
            DeviceBusKind::PhysicalUsb
        );
        assert!(DeviceBusKind::PhysicalUsb.is_physical_controller());
        assert!(DeviceBusKind::PhysicalUsb.is_usb_cyclable());

        // Real Bluetooth DualSense anchored under USB BT adapter + PCI + ROOT\ACPI_HAL -> PhysicalBluetooth
        // (safe to cloak via HidHide, skipped by USB port cycling!).
        let bt_chain = [
            "HID\\{00001124-0000-1000-8000-00805F9B34FB}\\9&ABCD",
            "BTHENUM\\DEV_AABBCCDDEEFF\\8&1234",
            "USB\\VID_8087&PID_0029\\5&2222",
            "PCI\\VEN_8086&DEV_A36D\\3&11583659&0&A0",
            "ACPI\\PNP0A08\\0",
            "ACPI_HAL\\PNP0C08\\0",
            "ROOT\\ACPI_HAL\\0000",
            "HTREE\\ROOT\\0",
        ];
        assert_eq!(
            classify_ancestor_chain(&bt_chain),
            DeviceBusKind::PhysicalBluetooth
        );
        assert!(DeviceBusKind::PhysicalBluetooth.is_physical_controller());
        assert!(!DeviceBusKind::PhysicalBluetooth.is_usb_cyclable());

        // Bare ROOT\ACPI_HAL\0000 with no PCI/ACPI hardware bus still fails closed.
        assert_eq!(
            classify_ancestor_chain(&["ROOT\\ACPI_HAL\\0000", "HTREE\\ROOT\\0"]),
            DeviceBusKind::VirtualOrSystem
        );

        // XInput composite helper matches XnaComposite / XboxComposite / xusb22 / xboxgip only.
        assert!(is_xinput_cloak_node(Some("XnaComposite"), Some("xusb22")));
        assert!(is_xinput_cloak_node(Some("XboxComposite"), Some("xboxgip")));
        assert!(is_xinput_cloak_node(None, Some("xusb22")));
        assert!(!is_xinput_cloak_node(Some("USB"), Some("usbccgp")));
        assert!(!is_xinput_cloak_node(Some("HIDClass"), Some("HidUsb")));

        // ViGEmBus virtual Xbox 360 pad under ROOT\ -> VirtualOrSystem (never cloaked, never cycled).
        let vigem_chain = [
            "HID\\VID_045E&PID_028E&IG_00\\2&1234",
            "USB\\VID_045E&PID_028E\\0001",
            "ROOT\\SYSTEM\\0002",
            "HTREE\\ROOT\\0",
        ];
        assert_eq!(
            classify_ancestor_chain(&vigem_chain),
            DeviceBusKind::VirtualOrSystem
        );

        // Software / unanchored device fails closed to VirtualOrSystem.
        assert_eq!(
            classify_ancestor_chain(&["SWD\\MMDEVAPI\\{1234}", "HTREE\\ROOT\\0"]),
            DeviceBusKind::VirtualOrSystem
        );
        assert_eq!(
            classify_ancestor_chain(&["HID\\VID_045E&PID_0B12\\ORPHAN"]),
            DeviceBusKind::VirtualOrSystem
        );
        assert_eq!(classify_ancestor_chain(&[]), DeviceBusKind::VirtualOrSystem);
    }

    #[test]
    fn hid_path_to_instance_id_normalizes_windows_paths() {
        assert_eq!(
            hid_path_to_instance_id(
                "\\\\?\\hid#vid_054c&pid_0ce6&mi_03#8&1a2b3c4d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
            ),
            Some("HID\\VID_054C&PID_0CE6&MI_03\\8&1A2B3C4D&0&0000".to_string())
        );
        assert_eq!(hid_path_to_instance_id(""), None);
        assert_eq!(hid_path_to_instance_id("no_separators"), None);
    }

    #[test]
    fn parse_port_number_from_location_extracts_port() {
        assert_eq!(
            parse_port_number_from_location("Port_#0003.Hub_#0002"),
            Some(3)
        );
        assert_eq!(
            parse_port_number_from_location("port_#0012.hub_#0001"),
            Some(12)
        );
        assert_eq!(
            parse_port_number_from_location("Port_#0000.Hub_#0001"),
            None
        );
        assert_eq!(parse_port_number_from_location("PCI bus 0"), None);
    }

    #[test]
    fn dedup_usb_targets_removes_case_insensitive_duplicates_and_port_zero() {
        let targets = vec![
            UsbPortTarget {
                hub_path: "\\\\?\\USB#ROOT_HUB30#1".to_string(),
                port_number: 3,
            },
            UsbPortTarget {
                hub_path: "\\\\?\\usb#root_hub30#1".to_string(),
                port_number: 3,
            },
            UsbPortTarget {
                hub_path: "\\\\?\\USB#ROOT_HUB30#1".to_string(),
                port_number: 4,
            },
            UsbPortTarget {
                hub_path: "\\\\?\\USB#ROOT_HUB30#1".to_string(),
                port_number: 0,
            },
        ];

        let deduped = dedup_usb_targets(targets);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].port_number, 3);
        assert_eq!(deduped[1].port_number, 4);
    }

    #[test]
    fn find_usb_hub_rejects_virtual_ids_without_win32_failure() {
        assert_eq!(find_usb_hub_and_port("ROOT\\SYSTEM\\0000").unwrap(), None);
        assert_eq!(find_usb_hub_and_port("SWD\\PRINTENUM\\1").unwrap(), None);
    }
}
