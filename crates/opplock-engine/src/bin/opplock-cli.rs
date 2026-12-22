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
            "valor inválido para --pacing `{other}` (esperado: eco | balanced | ultra)"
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
                    .ok_or_else(|| "--hz requer um valor (60|125|250|500)".to_string())?;
                let raw = val
                    .parse::<u16>()
                    .map_err(|_| format!("valor inválido para --hz `{val}`"))?;
                parsed.hz = Some(snap_control_hz(raw));
            }
            "--pacing" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--pacing requer um valor (eco|balanced|ultra)".to_string())?;
                parsed.pacing = Some(parse_pacing(&val)?);
            }
            "--port" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--port requer um número de porta UDP".to_string())?;
                let port = val
                    .parse::<u16>()
                    .map_err(|_| format!("valor inválido para --port `{val}`"))?;
                parsed.port = Some(port);
            }
            "--duration" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--duration requer segundos (ex.: 5)".to_string())?;
                let secs = val
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --duration `{val}`"))?;
                if !secs.is_finite() || secs <= 0.0 {
                    return Err("--duration deve ser > 0".to_string());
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
            unknown => return Err(format!("argumento desconhecido `{unknown}` (use --help)")),
        }
    }

    Ok(parsed)
}

fn print_help() {
    println!(
        "opplock-cli v{}\n\
         Executor em tempo real e criador de perfil de pacing do OppLock\n\n\
         USO:\n\
         \topplock-cli [OPÇÕES]\n\n\
         OPÇÕES:\n\
         \t--dry-run                Ignora ViGEmBus, HidHide e o controle físico\n\
         \t--synthetic              Gera telemetria UDP sintética de drift a 60 Hz\n\
         \t--hz <60|125|250|500>    Taxa do loop de controle em Hz (padrão: 250)\n\
         \t--pacing <modo>          Precisão do timer: eco | balanced | ultra (padrão: ultra)\n\
         \t--port <u16>             Porta UDP da telemetria (padrão: 20777)\n\
         \t--duration <segundos>    Executa por N segundos e imprime o resumo de jitter\n\
         \t--debug-dump [caminho]   Grava CSV de telemetria FFB por tick (padrão: opplock_debug.csv)\n\
         \t--check-drivers          Verifica a instalação do ViGEmBus e HidHide e sai\n\
         \t--heal-usb-only          Cicla as portas USB dos controles e sai (Admin)\n\
         \t-h, --help               Mostra esta ajuda",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("erro: {msg}");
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
            "Elevado (Admin): {}",
            if is_process_elevated() { "sim" } else { "não" }
        );
        println!(
            "ViGEmBus: instalado={} versão={} serviço={}",
            report.vigem.installed,
            report.vigem.version.as_deref().unwrap_or("desconhecida"),
            report.vigem.service_present
        );
        println!(
            "HidHide:  instalado={} versão={} device_link={}",
            report.hidhide.installed,
            report.hidhide.version.as_deref().unwrap_or("desconhecida"),
            report.hidhide.device_link_present
        );
        return ExitCode::SUCCESS;
    }

    if args.heal_usb_only {
        match run_usb_heal_only(None) {
            Ok(summary) => {
                println!(
                    "Ciclagem USB concluída: ciclados={} ignorados_não_usb={} falhas={}",
                    summary.cycled, summary.skipped_non_usb, summary.failed
                );
                for err in &summary.errors {
                    eprintln!("  aviso: {err}");
                }
                return if summary.failed == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            Err(err) => {
                eprintln!("Falha na ciclagem USB: {err}");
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
    if let Some(port) = args.port {
        cfg.udp_port = port;
    }
    cfg.sanitize();

    let effective_hz = args
        .hz
        .unwrap_or(opplock_core::constants::DEFAULT_CONTROL_HZ);
    let effective_pacing = args.pacing.unwrap_or(PacingMode::Ultra);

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
        control_hz: args.hz,
        pacing_mode: args.pacing,
    }) {
        Ok(h) => h,
        Err(err) => {
            eprintln!("falha ao iniciar o motor do OppLock: {err}");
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
        "opplock-cli v{} em execução | {} Hz | pacing={} | porta_udp={} | dry_run={} | synthetic={}",
        env!("CARGO_PKG_VERSION"),
        effective_hz,
        effective_pacing.label(),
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

    println!("\n--- Resumo de Pacing em Tempo Real do OppLock ({elapsed_s:.2} s) ---");
    println!(
        "Ticks: {} (alvo {} Hz, real {:.1} Hz) | Perdidos: {} | Pacotes UDP: {} | Eventos perdidos: {}",
        snap.tick_count,
        snap.target_hz,
        snap.actual_hz,
        snap.dropped_ticks,
        snap.udp_packets,
        snap.dropped_events,
    );
    println!(
        "Cálculo (us): p50={:.1}  p99={:.1}  p99.9={:.1}  max={:.1}",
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
            "Telemetria: carro=\"{}\" velocidade={:.1} km/h wheel_theta={:.3} tau_caster={:.2}",
            snap.car_name.as_str(),
            snap.speed_kmh,
            snap.wheel_theta,
            snap.tau_caster
        );
    }

    ExitCode::SUCCESS
}
