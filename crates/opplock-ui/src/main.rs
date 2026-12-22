#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]
//! `opplock.exe` native desktop entry point with CLI diagnostic flags (`--dry-run`,
//! `--synthetic`, `--hz`, `--pacing`, `--port`, `--check-drivers`, `--heal-usb-only`,
//! `--auto-heal`) and seamless `SingletonGuard` elevation handover.

use std::net::{IpAddr, Ipv4Addr};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use opplock_core::AppConfig;
use opplock_engine::{
    EngineHandle, EngineOptions, SingletonGuard, WinError, attach_parent_console,
    default_state_dir, is_process_elevated, load_settings, probe_drivers, run_usb_heal_only,
    signal_existing_to_quit,
};
use opplock_ui::{LaunchFlags, OppLockApp, build_app_icon, parse_cli_args};

fn print_help() {
    println!(
        "OppLock v{} — Real-Time Virtual Force-Feedback Countersteer Engine\n\n\
         USAGE:\n\
         \topplock.exe [OPTIONS]\n\n\
         OPTIONS:\n\
         \t--dry-run                Run UI & engine without ViGEmBus, HidHide, or physical pad\n\
         \t--synthetic              Generate 60 Hz synthetic Forza UDP telemetry for live preview\n\
         \t--hz <60|125|250|500>    Override control loop rate (Hz)\n\
         \t--pacing <mode>          Override timer precision (eco | balanced | ultra)\n\
         \t--port <u16>             Override Forza UDP telemetry port\n\
         \t--check-drivers          Probe ViGEmBus & HidHide installation and exit\n\
         \t--heal-usb-only          Cycle physical USB gamepad ports and exit (Admin)\n\
         \t--auto-heal              Take over from existing instance and run USB heal on startup\n\
         \t-h, --help               Show this help text",
        env!("CARGO_PKG_VERSION")
    );
}

fn acquire_singleton_with_handover(allow_handover: bool) -> Result<SingletonGuard, WinError> {
    match SingletonGuard::acquire() {
        Ok(guard) => Ok(guard),
        Err(WinError::AlreadyRunning) if allow_handover => {
            let _ = signal_existing_to_quit();
            let deadline = Instant::now() + Duration::from_millis(2500);
            while Instant::now() < deadline {
                thread::sleep(Duration::from_millis(50));
                if let Ok(guard) = SingletonGuard::acquire() {
                    return Ok(guard);
                }
            }
            Err(WinError::AlreadyRunning)
        }
        Err(e) => Err(e),
    }
}

fn run_cli_only(flags: &LaunchFlags) -> Option<ExitCode> {
    if flags.help {
        let _ = attach_parent_console();
        print_help();
        return Some(ExitCode::SUCCESS);
    }

    if flags.check_drivers {
        let _ = attach_parent_console();
        let report = probe_drivers();
        println!(
            "Elevated (Admin): {}",
            if is_process_elevated() { "yes" } else { "no" }
        );
        println!(
            "ViGEmBus: installed={} version={} service={}",
            report.vigem.installed,
            report.vigem.version.as_deref().unwrap_or("unknown"),
            report.vigem.service_present
        );
        println!(
            "HidHide:  installed={} version={} device_link={}",
            report.hidhide.installed,
            report.hidhide.version.as_deref().unwrap_or("unknown"),
            report.hidhide.device_link_present
        );
        return Some(ExitCode::SUCCESS);
    }

    if flags.heal_usb_only {
        let _ = attach_parent_console();
        return match run_usb_heal_only(None) {
            Ok(summary) => {
                println!(
                    "USB heal complete: cycled={} skipped_non_usb={} failed={}",
                    summary.cycled, summary.skipped_non_usb, summary.failed
                );
                for err in &summary.errors {
                    eprintln!("  warn: {err}");
                }
                Some(if summary.failed == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                })
            }
            Err(err) => {
                eprintln!("USB heal failed: {err}");
                Some(ExitCode::FAILURE)
            }
        };
    }

    None
}

fn main() -> ExitCode {
    let flags = match parse_cli_args(std::env::args().skip(1)) {
        Ok(f) => f,
        Err(msg) => {
            let _ = attach_parent_console();
            eprintln!("error: {msg}");
            return ExitCode::from(2);
        }
    };

    if let Some(code) = run_cli_only(&flags) {
        return code;
    }

    let allow_handover = flags.auto_heal || is_process_elevated();
    let singleton = if flags.dry_run {
        None
    } else {
        match acquire_singleton_with_handover(allow_handover) {
            Ok(guard) => Some(guard),
            Err(WinError::AlreadyRunning) => {
                let _ = attach_parent_console();
                eprintln!("OppLock is already running.");
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                let _ = attach_parent_console();
                eprintln!("Warning: could not acquire singleton mutex ({err}); continuing.");
                None
            }
        }
    };

    let state_dir = default_state_dir();
    let mut cfg: AppConfig = if flags.dry_run {
        AppConfig::default()
    } else {
        load_settings(&state_dir)
    };
    if let Some(hz) = flags.hz {
        cfg.control_hz = hz;
    }
    if let Some(pacing) = flags.pacing {
        cfg.pacing_mode = pacing;
    }
    if let Some(port) = flags.port {
        cfg.udp_port = port;
    }
    cfg.sanitize();

    let engine = match EngineHandle::start(EngineOptions {
        config: cfg.clone(),
        state_dir: Some(state_dir),
        dry_run: flags.dry_run,
        synthetic: flags.synthetic,
        udp_bind_ip: if flags.synthetic && flags.dry_run {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        },
        udp_port_override: None,
        debug_csv_path: None,
        auto_heal: flags.auto_heal,
    }) {
        Ok(handle) => handle,
        Err(err) => {
            let _ = attach_parent_console();
            eprintln!("Failed to start OppLock engine: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("OppLock — Virtual FFB Countersteer")
        .with_inner_size([cfg.window.width, cfg.window.height])
        .with_min_inner_size([460.0, 560.0])
        .with_icon(Arc::new(build_app_icon()));

    if let (Some(x), Some(y)) = (cfg.window.x, cfg.window.y) {
        viewport = viewport.with_position([x, y]);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let dry_run = flags.dry_run;
    let synthetic = flags.synthetic;
    let run_result = eframe::run_native(
        "OppLock",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(OppLockApp::new(
                cc, engine, singleton, cfg, dry_run, synthetic,
            )))
        }),
    );

    if let Err(err) = run_result {
        let _ = attach_parent_console();
        eprintln!("OppLock UI exited with error: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
