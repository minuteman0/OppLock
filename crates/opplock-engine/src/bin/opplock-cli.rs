#![forbid(unsafe_code)]
//! Headless CLI runner and real-time pacing/jitter profiler for `OppLock` (`opplock-cli`).

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use opplock_core::{AppConfig, PacingMode, snap_control_hz};
use opplock_engine::{
    EngineHandle, EngineOptions, is_process_elevated, load_settings, probe_drivers,
    run_usb_heal_only,
};
use opplock_win::default_state_dir;

struct CliArgs {
    dry_run: bool,
    synthetic: bool,
    hz: Option<u16>,
    pacing: Option<PacingMode>,
    port: Option<u16>,
    duration_s: Option<f64>,
    debug_dump: Option<PathBuf>,
    check_drivers: bool,
    heal_usb_only: bool,
    help: bool,
}

fn parse_pacing(s: &str) -> Result<PacingMode, String> {
    match s.to_ascii_lowercase().as_str() {
        "eco" => Ok(PacingMode::Eco),
        "balanced" => Ok(PacingMode::Balanced),
        "ultra" => Ok(PacingMode::Ultra),
        other => Err(format!(
            "invalid --pacing value `{other}` (expected: eco | balanced | ultra)"
        )),
    }
}

fn parse_args() -> Result<CliArgs, String> {
    let mut parsed = CliArgs {
        dry_run: false,
        synthetic: false,
        hz: None,
        pacing: None,
        port: None,
        duration_s: None,
        debug_dump: None,
        check_drivers: false,
        heal_usb_only: false,
        help: false,
    };

    let mut args = std::env::args().skip(1).peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => parsed.help = true,
            "--dry-run" => parsed.dry_run = true,
            "--synthetic" => parsed.synthetic = true,
            "--check-drivers" => parsed.check_drivers = true,
            "--heal-usb-only" => parsed.heal_usb_only = true,
            "--hz" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--hz requires a value (60|125|250|500)".to_string())?;
                let raw = val
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --hz value `{val}`"))?;
                parsed.hz = Some(snap_control_hz(raw));
            }
            "--pacing" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--pacing requires a value (eco|balanced|ultra)".to_string())?;
                parsed.pacing = Some(parse_pacing(&val)?);
            }
            "--port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--port requires a UDP port number".to_string())?;
                let port = val
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port value `{val}`"))?;
                parsed.port = Some(port);
            }
            "--duration" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--duration requires seconds (e.g. 5)".to_string())?;
                let secs = val
                    .parse::<f64>()
                    .map_err(|_| format!("invalid --duration value `{val}`"))?;
                if !secs.is_finite() || secs <= 0.0 {
                    return Err("--duration must be > 0".to_string());
                }
                parsed.duration_s = Some(secs);
            }
            "--debug-dump" => {
                if let Some(next) = args.peek()
                    && !next.starts_with('-')
                {
                    parsed.debug_dump = Some(PathBuf::from(args.next().unwrap()));
                } else {
                    parsed.debug_dump = Some(PathBuf::from("opplock_debug.csv"));
                }
            }
            unknown => return Err(format!("unknown argument `{unknown}` (use --help)")),
        }
    }

    Ok(parsed)
}

fn print_help() {
    println!(
        "opplock-cli v{}\n\
         Headless real-time runner & pacing profiler for OppLock\n\n\
         USAGE:\n\
         \topplock-cli [OPTIONS]\n\n\
         OPTIONS:\n\
         \t--dry-run                Skip ViGEmBus, HidHide, and physical pad access\n\
         \t--synthetic              Generate 60 Hz synthetic Forza UDP drift telemetry\n\
         \t--hz <60|125|250|500>    Control loop rate in Hz (default: 250)\n\
         \t--pacing <mode>          Timer precision: eco | balanced | ultra (default: ultra)\n\
         \t--port <u16>             UDP telemetry listening port (default: 21337)\n\
         \t--duration <seconds>     Run for N seconds and print jitter summary\n\
         \t--debug-dump [path]      Write per-tick FFB telemetry CSV (default: opplock_debug.csv)\n\
         \t--check-drivers          Probe ViGEmBus & HidHide installation and exit\n\
         \t--heal-usb-only          Cycle physical USB gamepad ports and exit (Admin)\n\
         \t-h, --help               Print this help text",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::from(2);
        }
    };

    if args.help {
        print_help();
        return ExitCode::SUCCESS;
    }

    if args.check_drivers {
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
        return ExitCode::SUCCESS;
    }

    if args.heal_usb_only {
        match run_usb_heal_only(None) {
            Ok(summary) => {
                println!(
                    "USB heal complete: cycled={} skipped_non_usb={} failed={}",
                    summary.cycled, summary.skipped_non_usb, summary.failed
                );
                for err in &summary.errors {
                    eprintln!("  warn: {err}");
                }
                return if summary.failed == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            Err(err) => {
                eprintln!("USB heal failed: {err}");
                return ExitCode::FAILURE;
            }
        }
    }

    let state_dir = default_state_dir();
    let mut cfg: AppConfig = if args.dry_run {
        AppConfig::default()
    } else {
        load_settings(&state_dir)
    };
    if let Some(hz) = args.hz {
        cfg.control_hz = hz;
    }
    if let Some(pacing) = args.pacing {
        cfg.pacing_mode = pacing;
    }
    if let Some(port) = args.port {
        cfg.udp_port = port;
    }
    if args.debug_dump.is_some() {
        cfg.debug_csv = true;
    }
    cfg.sanitize();

    let mut engine = match EngineHandle::start(EngineOptions {
        config: cfg.clone(),
        state_dir: Some(state_dir),
        dry_run: args.dry_run,
        synthetic: args.synthetic,
        udp_bind_ip: if args.synthetic && args.dry_run {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        },
        udp_port_override: None,
        debug_csv_path: args.debug_dump.clone(),
        auto_heal: false,
    }) {
        Ok(h) => h,
        Err(err) => {
            eprintln!("failed to start OppLock engine: {err}");
            return ExitCode::FAILURE;
        }
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    {
        let flag = Arc::clone(&stop_flag);
        let shared = Arc::clone(engine.shared());
        let _ = ctrlc::set_handler(move || {
            flag.store(true, Ordering::Relaxed);
            shared.stop();
        });
    }

    println!(
        "opplock-cli v{} running | {} Hz | pacing={} | udp_port={} | dry_run={} | synthetic={}",
        env!("CARGO_PKG_VERSION"),
        cfg.control_hz,
        cfg.pacing_mode.label(),
        engine.active_udp_port(),
        args.dry_run,
        args.synthetic,
    );

    let started = Instant::now();
    let deadline = args.duration_s.map(Duration::from_secs_f64);

    while !stop_flag.load(Ordering::Relaxed) && engine.shared().is_running() {
        if let Some(limit) = deadline
            && started.elapsed() >= limit
        {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    let snap = engine.snapshot();
    engine.shutdown();

    let elapsed_s = started.elapsed().as_secs_f64();
    let compute = snap.compute_hist;
    let jitter = snap.jitter_hist;

    println!("\n--- OppLock Real-Time Pacing Summary ({elapsed_s:.2} s) ---");
    println!(
        "Ticks: {} (target {} Hz, actual {:.1} Hz) | Dropped: {} | UDP pkts: {} | Dropped events: {}",
        snap.tick_count,
        snap.target_hz,
        snap.actual_hz,
        snap.dropped_ticks,
        snap.udp_packets,
        snap.dropped_events,
    );
    println!(
        "Compute (us): p50={:.1}  p99={:.1}  p99.9={:.1}  max={:.1}",
        compute.p50_ns() as f64 / 1_000.0,
        compute.p99_ns() as f64 / 1_000.0,
        compute.p999_ns() as f64 / 1_000.0,
        compute.max_ns() as f64 / 1_000.0,
    );
    println!(
        "Jitter  (us): p50={:.1}  p99={:.1}  p99.9={:.1}  max={:.1}",
        jitter.p50_ns() as f64 / 1_000.0,
        jitter.p99_ns() as f64 / 1_000.0,
        jitter.p999_ns() as f64 / 1_000.0,
        jitter.max_ns() as f64 / 1_000.0,
    );
    if !snap.car_name.is_empty() {
        println!(
            "Telemetry: car=\"{}\" speed={:.1} km/h wheel_theta={:.3} tau_caster={:.2}",
            snap.car_name.as_str(),
            snap.speed_kmh,
            snap.wheel_theta,
            snap.tau_caster
        );
    }

    ExitCode::SUCCESS
}
