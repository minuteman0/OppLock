//! Integration tests for `opplock-win` (zero-subprocess audit, `HidHide` sync lifecycle,
//! and `#[ignore]` live hardware smoke tests).

use std::path::PathBuf;

use opplock_win::hidhide::{
    HidHideController, HidHideGuard, InMemoryHidHideState, InMemoryHidHideTransport,
};
use opplock_win::{
    enumerate_hid_gamepads, enumerate_physical_gamepad_instances, is_process_alive, probe_drivers,
};

#[test]
fn opplock_win_src_contains_zero_subprocess_spawns() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    assert_ne!(files, Vec::<PathBuf>::new());

    let forbidden = [
        "std::process::Command",
        "process::Command",
        "HidHideCLI.exe",
        "pnputil.exe",
        "powershell.exe",
        "cmd.exe",
    ];

    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source file");
        let code_only: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        for pat in forbidden {
            assert!(
                !code_only.contains(pat),
                "forbidden runtime subprocess pattern `{pat}` found in {}",
                file.display()
            );
        }
    }
}

fn collect_rs_files(dir: &PathBuf, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read_dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn process_liveness_check_identifies_self_and_rejects_pid_zero() {
    assert!(is_process_alive(std::process::id()));
    assert!(!is_process_alive(0));
}

#[test]
fn hidhide_guard_sync_devices_tracks_and_restores_hotplugged_pads() {
    let dir = std::env::temp_dir().join(format!("opplock_win_sync_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");

    let transport = InMemoryHidHideTransport::with_state(InMemoryHidHideState {
        available: true,
        active: false,
        inverse: false,
        whitelist: vec!["\\Device\\HarddiskVolume3\\Existing.exe".to_string()],
        blacklist: vec!["HID\\KEEP_ME\\0".to_string()],
    });
    let ctrl = HidHideController::with_transport(transport.clone());
    let excluded_virtual = vec!["HID\\VID_045E&PID_028E\\VIGEM_VIRTUAL".to_string()];

    {
        let mut guard = HidHideGuard::activate_with_transport(
            ctrl,
            dir.clone(),
            &["\\Device\\HarddiskVolume3\\OppLock\\opplock.exe".to_string()],
            &["HID\\VID_045E&PID_0B12\\PAD_A".to_string()],
            &excluded_virtual,
            false,
        )
        .expect("activate");

        let added = guard
            .sync_devices(
                &[
                    "HID\\VID_045E&PID_0B12\\PAD_A".to_string(),
                    "HID\\VID_054C&PID_0CE6\\PAD_B".to_string(),
                    "HID\\VID_045E&PID_028E\\VIGEM_VIRTUAL".to_string(),
                ],
                &excluded_virtual,
            )
            .expect("sync");
        assert_eq!(added, 1);

        let st = transport.snapshot();
        assert!(st.active);
        assert!(
            st.blacklist
                .contains(&"HID\\VID_045E&PID_0B12\\PAD_A".to_string())
        );
        assert!(
            st.blacklist
                .contains(&"HID\\VID_054C&PID_0CE6\\PAD_B".to_string())
        );
        assert!(
            !st.blacklist
                .contains(&"HID\\VID_045E&PID_028E\\VIGEM_VIRTUAL".to_string())
        );
    }

    let st = transport.snapshot();
    assert!(!st.active);
    assert_eq!(st.blacklist, vec!["HID\\KEEP_ME\\0".to_string()]);
    assert_eq!(
        st.whitelist,
        vec!["\\Device\\HarddiskVolume3\\Existing.exe".to_string()]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "live hardware smoke test: inspects installed drivers and connected gamepads"]
fn live_hardware_probe_smoke_test() {
    let report = probe_drivers();
    println!("Driver probe: {report:#?}");
    let hid_pads = enumerate_hid_gamepads().expect("enumerate hid gamepads");
    println!("HID gamepads: {hid_pads:#?}");
    let instances =
        enumerate_physical_gamepad_instances().expect("enumerate physical gamepad instances");
    println!("Physical gamepad instances: {instances:#?}");
}
