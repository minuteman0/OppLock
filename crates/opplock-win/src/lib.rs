//! Native Windows hardware, input, timer, driver, and privilege layer (`opplock-win`).
//!
//! All Win32 / kernel FFI `unsafe` in `OppLock` is strictly isolated within this crate.
//! Runtime subprocesses (`HidHideCLI.exe`, `pnputil.exe`, `powershell.exe`, `cmd.exe`) are
//! strictly forbidden: every hardware and driver interaction uses native Win32/kernel APIs.

pub mod devnode;
pub mod drivers;
pub mod error;
pub mod hidhide;
pub mod input;
pub mod process;
pub mod timer;
pub mod vigem;

pub use devnode::{
    DeviceBusKind, HealSummary, IOCTL_USB_HUB_CYCLE_PORT, UsbPortTarget, classify_ancestor_chain,
    classify_device_bus, cycle_usb_port, dedup_usb_targets, enumerate_all_hid_gamepad_instances,
    enumerate_physical_gamepad_instances, find_usb_hub_and_port, heal_connected_pads_usb_only,
    hid_path_to_instance_id, is_virtual_bus_marker, parse_port_number_from_location,
    restart_devnode,
};
pub use drivers::{
    DriverAction, DriverManifest, DriverManifestEntry, DriverProbeReport, DriverStatus,
    decide_driver_action, is_version_older, matches_hidhide_display_name,
    matches_vigem_display_name, parse_version, probe_drivers, probe_hidhide, probe_vigembus,
};
pub use error::{WinError, WinResult};
pub use hidhide::{
    CLOAK_JOURNAL_FILE, CLOAK_JOURNAL_SCHEMA, CloakJournal, HIDHIDE_DEVICE_PATH, HidHideController,
    HidHideGuard, HidHideTransport, IOCTL_GET_ACTIVE, IOCTL_GET_BLACKLIST, IOCTL_GET_WHITELIST,
    IOCTL_GET_WLINV, IOCTL_SET_ACTIVE, IOCTL_SET_BLACKLIST, IOCTL_SET_WHITELIST, IOCTL_SET_WLINV,
    InMemoryHidHideState, InMemoryHidHideTransport, Win32HidHideTransport, decode_multi_sz_utf16,
    default_state_dir, dos_path_to_nt_device_path, encode_multi_sz_utf16, filter_cloakable_devices,
    install_emergency_cleanup_hooks, recover_abandoned_journal,
};
pub use input::PadSource;
pub use input::hid::{
    DUALSENSE_TRIGGER_MODE_CONTINUOUS, DUALSENSE_TRIGGER_MODE_OFF,
    DUALSENSE_TRIGGER_MODE_VIBRATION, HidDeviceSummary, HidProtocol, NativeHidPad,
    build_dualsense_haptics_report, build_xbox_hid_haptics_report, encode_dualsense_brake_trigger,
    encode_dualsense_throttle_trigger, enumerate_hid_gamepads,
};
pub use input::wgi::{
    PID_XBOX_360_CONTROLLER, WgiGamepadSink, clamp_wgi_motor, is_vigem_xbox360_vid_pid,
    is_xbox_impulse_trigger_vid_pid,
};
pub use input::xinput::{
    MAX_XINPUT_SLOTS, connected_slots, enumerate_xinput_slots, is_slot_connected, poll_slot,
    set_rumble_slot,
};
pub use process::{
    DetectedGame, ForzaTitle, ProcessInfo, QUIT_EVENT_NAME, SINGLETON_MUTEX_NAME, SingletonGuard,
    attach_parent_console, detect_running_game, enumerate_processes, find_forza_in_processes,
    format_windows_arg, is_admin, is_process_alive, join_windows_args, launch_elevated_executable,
    match_forza_exe, relaunch_elevated, signal_existing_to_quit, signal_named_to_quit,
};
pub use timer::{HighResPacer, QpcClock, ThreadPriority, TickTiming, set_current_thread_priority};
pub use vigem::{VirtualXboxPad, pack_rumble, report_to_xgamepad, unpack_rumble};
