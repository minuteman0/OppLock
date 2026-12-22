//! Testes da interface minimalista do `opplock-ui`:
//! - Estado frio, modos (Ajuste automático por carro / Contra-esterço soberano), porta UDP
//! - Geometria da janela, parser de CLI, status vermelho/amarelo/verde
//! - Repaint adaptativo 60 Hz / 10 Hz e persistência com debounce
//! - Renderização headless do painel principal, menu, Configurações (Telemetria/Vibração) e Sobre
//! - Arraste contínuo a 60 Hz sem degradar o loop de controle de 250 Hz

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use eframe::egui;
use opplock_core::{AppConfig, CarKind, CarStrength, FfbTuning, ThemeMode};
use opplock_engine::{EngineHandle, EngineOptions, FixedStr, ForzaTitle, UiSnapshot};
use opplock_ui::theme::apply_theme;
use opplock_ui::widgets::{about, controls, header, settings};
use opplock_ui::{
    AssistStatus, COLD_SAVE_DEBOUNCE, INTERACTION_ACTIVE_WINDOW, Overlay, REPAINT_ACTIVE,
    REPAINT_IDLE, SettingsSection, UiActions, UiState, build_app_icon, parse_cli_args,
};

#[test]
fn config_modes_compile_into_active_config() {
    let mut state = UiState::new(AppConfig::default(), true, false);
    assert_eq!(state.config.udp_port, 20777);
    assert!(!state.config.auto_car_adjust);
    assert!(state.config.carx_override);
    assert_eq!(state.config.tuning.counter_gain, 0.0);
    assert_eq!(state.config.tuning.gyro, 0.75);
    assert_eq!(state.config.tuning.steer_curve, 2.0);
    assert_eq!(state.config.tuning.reaction, 1.0);
    assert_eq!(state.config.tuning.min_speed, 0.0);

    let snap = UiSnapshot {
        physical_pad_cloaked: true,
        ..UiSnapshot::default()
    };
    let active = state.compile_active_config(&snap);
    assert!(active.physical_pad_cloaked);
    assert!(!active.auto_car_adjust());
    assert!(active.carx_override());
    assert!(!active.trigger_haptics_enabled);
    assert_eq!(active.trigger_haptics_scale, 0.0);
    assert_eq!(active.game_dz_frac, 0.25);
    assert_eq!(active.car_rwd, 45.0);
    assert_eq!(active.car_fwd, 40.0);
    assert_eq!(active.car_awd, 40.0);
    assert_eq!(active.car_fd, 30.0);

    // Status dot: red (off) / yellow (waiting) / green (connected).
    let mut status_snap = UiSnapshot::default();
    state.config.enabled = false;
    assert_eq!(state.status(&status_snap), AssistStatus::Off);
    state.config.enabled = true;
    assert_eq!(state.status(&status_snap), AssistStatus::Waiting);
    status_snap.telemetry_receiving = true;
    assert_eq!(state.status(&status_snap), AssistStatus::Connected);

    // Toggle modes and verify they reach the hot config.
    state.config.auto_car_adjust = true;
    state.config.carx_override = false;
    state.config.rumble = false;
    state.config.rumble_strength = 35.0;
    state.config.sanitize();
    let active = state.compile_active_config(&snap);
    assert!(active.auto_car_adjust());
    assert!(!active.carx_override());
    assert!(!active.rumble_enabled);
    assert_eq!(active.rumble_scale, 0.0);

    // The 5 visible tuning fields survive; per-kind strengths clamp to base ± 5.
    let mut cfg = AppConfig::default();
    cfg.tuning.counter_gain = 90.0;
    cfg.tuning.gyro = 0.8;
    cfg.tuning.steer_curve = 3.0;
    cfg.tuning.reaction = 0.2;
    cfg.tuning.min_speed = 25.0;
    cfg.car_strength.rwd = 48.0;
    cfg.car_strength.fwd = 100.0;
    cfg.car_strength.fd = 0.0;
    cfg.car_last_kind = CarKind::Unknown;
    cfg.sanitize();
    assert_eq!(cfg.tuning.counter_gain, 90.0);
    assert_eq!(cfg.tuning.gyro, 0.8);
    assert_eq!(cfg.tuning.steer_curve, 3.0);
    assert_eq!(cfg.tuning.reaction, 0.2);
    assert_eq!(cfg.tuning.min_speed, 25.0);
    assert_eq!(cfg.car_strength.rwd, 48.0);
    assert_eq!(cfg.car_strength.fwd, 45.0);
    assert_eq!(cfg.car_strength.fd, 25.0);
    assert_eq!(cfg.car_last_kind, CarKind::Rwd);
}

#[test]
fn preset_save_and_load_roundtrip_preserves_infrastructure() {
    let dir = std::env::temp_dir().join(format!("opplock_ui_preset_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("meu-preset.json");

    let mut state = UiState::new(
        AppConfig {
            udp_port: 20778,
            rumble: false,
            rumble_strength: 35.0,
            odometer_m: 999.0,
            ..AppConfig::default()
        },
        true,
        false,
    );
    state.config.enabled = false;
    state.config.auto_car_adjust = true;
    state.config.carx_override = false;
    state.config.tuning.counter_gain = 90.0;
    state.config.tuning.gyro = 0.8;
    state.config.tuning.steer_curve = 3.0;
    state.config.tuning.reaction = 0.2;
    state.config.tuning.min_speed = 25.0;
    state.config.car_strength.rwd = 48.0;
    state.config.car_last_kind = CarKind::Awd;
    state.config.sanitize();

    state.save_preset_to_path(&path).expect("save preset");
    assert!(path.is_file());

    // Change every visible setting, then load the preset back.
    state.config.enabled = true;
    state.config.auto_car_adjust = false;
    state.config.carx_override = true;
    state.config.tuning = FfbTuning::default();
    state.config.car_strength = CarStrength::default();
    state.config.car_last_kind = CarKind::Rwd;
    state.load_preset_from_path(&path).expect("load preset");

    assert!(!state.config.enabled);
    assert!(state.config.auto_car_adjust);
    assert!(!state.config.carx_override);
    assert_eq!(state.config.tuning.counter_gain, 90.0);
    assert_eq!(state.config.tuning.gyro, 0.8);
    assert_eq!(state.config.tuning.steer_curve, 3.0);
    assert_eq!(state.config.tuning.reaction, 0.2);
    assert_eq!(state.config.tuning.min_speed, 25.0);
    assert_eq!(state.config.car_strength.rwd, 48.0);
    assert_eq!(state.config.car_last_kind, CarKind::Awd);
    // Infrastructure settings are preserved.
    assert_eq!(state.config.udp_port, 20778);
    assert!(!state.config.rumble);
    assert_eq!(state.config.rumble_strength, 35.0);
    assert_eq!(state.config.odometer_m, 999.0);

    // Invalid preset leaves the config untouched and returns an error.
    let bad_path = dir.join("invalido.json");
    std::fs::write(&bad_path, "{isso não é json").unwrap();
    let before = state.config.clone();
    assert!(state.load_preset_from_path(&bad_path).is_err());
    assert_eq!(state.config, before);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn udp_port_and_window_geometry_validate_cleanly() {
    let mut state = UiState::new(AppConfig::default(), true, false);

    state.udp_port_draft = "20888".to_string();
    assert_eq!(state.apply_udp_port_draft(), Ok(20888));
    assert_eq!(state.config.udp_port, 20888);

    state.udp_port_draft = "80".to_string();
    let err = state.apply_udp_port_draft().unwrap_err();
    assert!(err.contains("1024"));
    state.udp_port_draft = "nãoéporta".to_string();
    assert!(state.apply_udp_port_draft().is_err());
    assert_eq!(state.config.udp_port, 20888);

    // Window geometry clamping & change detection
    assert!(state.update_window_geometry(Some(120.4), Some(80.6), 600.2, 820.1));
    assert_eq!(state.config.window.x, Some(120.0));
    assert_eq!(state.config.window.y, Some(81.0));
    assert_eq!(state.config.window.width, 600.0);
    assert_eq!(state.config.window.height, 820.0);
    assert!(!state.update_window_geometry(Some(120.0), Some(81.0), 600.5, 820.4));
    assert!(!state.update_window_geometry(Some(f32::NAN), None, f32::NAN, 700.0));
}

#[test]
fn cli_flag_parser_status_and_icon_work() {
    let flags = parse_cli_args([
        "--dry-run",
        "--synthetic",
        "--hz",
        "240",
        "--pacing",
        "balanced",
        "--port",
        "20778",
        "--auto-heal",
    ])
    .expect("parse valid args");
    assert!(flags.dry_run);
    assert!(flags.synthetic);
    assert_eq!(flags.hz, Some(250));
    assert_eq!(flags.pacing, Some(opplock_core::PacingMode::Balanced));
    assert_eq!(flags.port, Some(20778));
    assert!(flags.auto_heal);

    assert!(parse_cli_args(["--unknown-flag"]).is_err());
    assert!(parse_cli_args(["--pacing", "turbo"]).is_err());

    // Status dot semantics: red = off, yellow = on without telemetry, green = connected.
    assert_eq!(AssistStatus::from_state(false, true), AssistStatus::Off);
    assert_eq!(AssistStatus::from_state(true, false), AssistStatus::Waiting);
    assert_eq!(
        AssistStatus::from_state(true, true),
        AssistStatus::Connected
    );
    assert_ne!(AssistStatus::Off.tooltip(), "");
    assert_ne!(AssistStatus::Waiting.tooltip(), "");
    assert_ne!(AssistStatus::Connected.tooltip(), "");

    let icon = build_app_icon();
    assert_eq!(icon.width, 32);
    assert_eq!(icon.height, 32);
    assert_eq!(icon.rgba.len(), 32 * 32 * 4);
}

#[test]
fn adaptive_repaint_switches_between_60hz_active_and_10hz_idle() {
    let mut state = UiState::new(AppConfig::default(), true, false);
    let base = Instant::now();
    state.last_interaction = base;

    let idle_snap = UiSnapshot::default();
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, base + Duration::from_millis(100)),
        REPAINT_ACTIVE
    );
    let later = base + INTERACTION_ACTIVE_WINDOW + Duration::from_millis(50);
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, later),
        REPAINT_IDLE
    );

    let active_snap = UiSnapshot {
        telemetry_receiving: true,
        ..UiSnapshot::default()
    };
    assert_eq!(
        state.desired_repaint_interval(&active_snap, later),
        REPAINT_ACTIVE
    );

    // Open overlays keep 60 Hz while visible.
    state.overlay = Some(Overlay::Settings);
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, later),
        REPAINT_ACTIVE
    );
    state.overlay = None;
    state.menu_open = true;
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, later),
        REPAINT_ACTIVE
    );
    state.menu_open = false;

    // Cold persistence debounce
    state.mark_cold_dirty(base);
    assert!(!state.should_flush_cold_config(base + Duration::from_millis(100)));
    assert!(state.should_flush_cold_config(base + COLD_SAVE_DEBOUNCE + Duration::from_millis(10)));
}

fn render_frame(
    ctx: &egui::Context,
    state: &mut UiState,
    snap: &UiSnapshot,
    width: f32,
    height: f32,
) -> (usize, f32, f32) {
    let mut actions = UiActions::default();
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(width, height),
        )),
        ..Default::default()
    };
    let mut header_h = 0.0_f32;
    let mut central_h = 0.0_f32;
    let output = ctx.run(raw_input, |ctx| {
        let p = apply_theme(ctx, ThemeMode::Dark, 1.0);
        let hdr = egui::TopBottomPanel::top("hdr").show(ctx, |ui| {
            header::show_header(ui, &p, state, snap, &mut actions);
        });
        header_h = hdr.response.rect.height();
        let body = egui::CentralPanel::default().show(ctx, |ui| {
            controls::show_main_panel(ui, &p, state, snap, &mut actions);
        });
        central_h = body.response.rect.height();
        match state.overlay {
            Some(Overlay::Settings) => {
                settings::show_settings_window(ctx, &p, state, snap, &mut actions);
            }
            Some(Overlay::About) => {
                about::show_about_window(ctx, &p, state, &mut actions);
            }
            None => {}
        }
        header::show_toast(ctx, &p, state);
    });
    (output.shapes.len(), header_h, central_h)
}

#[test]
fn headless_egui_renders_minimal_ui_settings_about_and_menu() {
    let ctx = egui::Context::default();
    let mut state = UiState::new(AppConfig::default(), true, true);

    let snap = UiSnapshot {
        telemetry_receiving: true,
        telemetry_alive: true,
        udp_port: 20777,
        car_name: FixedStr::from_str_trunc("Synthetic RWD Drift Chassis"),
        car_kind: CarKind::Rwd,
        game_running: true,
        game_title: Some(ForzaTitle::ForzaHorizon5),
        ..UiSnapshot::default()
    };

    // Main window: connected (green), waiting (yellow), off (red).
    for (enabled, receiving) in [(true, true), (true, false), (false, true)] {
        state.config.enabled = enabled;
        let mut snap_case = snap;
        snap_case.telemetry_receiving = receiving;
        let (shapes, header_h, central_h) =
            render_frame(&ctx, &mut state, &snap_case, 520.0, 760.0);
        assert_ne!(shapes, 0);
        assert!(header_h < 120.0, "header grew to {header_h} px");
        assert!(central_h > 500.0, "central panel starved to {central_h} px");
    }

    // Auto car adjust slider branch for other kinds and global-gain branch when off.
    state.config.auto_car_adjust = true;
    for kind in [
        CarKind::Rwd,
        CarKind::Fwd,
        CarKind::Awd,
        CarKind::FormulaDrift,
        CarKind::Unknown,
    ] {
        let mut snap_kind = snap;
        snap_kind.car_kind = kind;
        let (shapes, _, _) = render_frame(&ctx, &mut state, &snap_kind, 520.0, 760.0);
        assert_ne!(shapes, 0);
    }
    state.config.auto_car_adjust = false;
    let (shapes, _, _) = render_frame(&ctx, &mut state, &snap, 520.0, 760.0);
    assert_ne!(shapes, 0);
    state.config.auto_car_adjust = true;

    // Gear dropdown open.
    state.config.enabled = true;
    state.menu_open = true;
    let (shapes, _, _) = render_frame(&ctx, &mut state, &snap, 520.0, 760.0);
    assert_ne!(shapes, 0);
    state.menu_open = false;

    // Settings overlay: Telemetry + Vibration.
    for section in [SettingsSection::Telemetry, SettingsSection::Vibration] {
        state.overlay = Some(Overlay::Settings);
        state.settings_section = section;
        let (shapes, _, _) = render_frame(&ctx, &mut state, &snap, 760.0, 760.0);
        assert_ne!(shapes, 0);
    }

    // About overlay.
    state.overlay = Some(Overlay::About);
    let (shapes, _, _) = render_frame(&ctx, &mut state, &snap, 520.0, 760.0);
    assert_ne!(shapes, 0);

    // Toast over modal.
    state.set_toast("Porta da telemetria alterada para 20777", false);
    let (shapes, _, _) = render_frame(&ctx, &mut state, &snap, 520.0, 760.0);
    assert_ne!(shapes, 0);

    // Future light palette still applies cleanly.
    let _ = apply_theme(&ctx, ThemeMode::Light, 1.0);
}

#[test]
fn ui_60hz_slider_drag_does_not_degrade_250hz_control_jitter() {
    let temp_dir = std::env::temp_dir().join(format!("opplock_ui_jitter_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let cfg = AppConfig::default();
    let mut engine = EngineHandle::start(EngineOptions {
        config: cfg.clone(),
        state_dir: Some(temp_dir.clone()),
        dry_run: true,
        synthetic: true,
        udp_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        udp_port_override: Some(0),
        debug_csv_path: None,
        auto_heal: false,
        control_hz: None,
        pacing_mode: None,
    })
    .expect("start engine for UI jitter test");

    let ctx = egui::Context::default();
    let mut state = UiState::new(cfg, true, true);

    let warmup_snap = engine.snapshot();
    let _ = render_frame(&ctx, &mut state, &warmup_snap, 520.0, 760.0);
    std::thread::sleep(Duration::from_millis(150));
    engine.reset_histograms().expect("reset histograms");
    std::thread::sleep(Duration::from_millis(40));

    let started = Instant::now();
    let mut frame_idx = 0u32;

    // 1.2 s of continuous 60 Hz UI frames + live lock-free slider dragging.
    while started.elapsed() < Duration::from_millis(1200) {
        let frame_start = Instant::now();
        let snap = engine.snapshot();

        let phase = (frame_idx as f32 * 0.15).sin();
        state.config.tuning.counter_gain = 90.0 + phase * 20.0;
        state.config.tuning.gyro = 0.6 - phase * 0.2;
        let active = state.compile_active_config(&snap);
        engine.publish_active_config(active);

        let _ = render_frame(&ctx, &mut state, &snap, 520.0, 760.0);

        frame_idx += 1;
        let elapsed = frame_start.elapsed();
        if let Some(remaining) = REPAINT_ACTIVE.checked_sub(elapsed) {
            std::thread::sleep(remaining);
        }
    }

    let snap = engine.snapshot();
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&temp_dir);

    assert!(
        snap.tick_count >= 220,
        "expected >= 220 ticks in 1.2 s at 250 Hz, got {}",
        snap.tick_count
    );
    assert_eq!(
        snap.dropped_ticks, 0,
        "250 Hz Control loop dropped {} ticks during 60 Hz UI slider drag",
        snap.dropped_ticks
    );
    let p999_us = snap.jitter_hist.p999_ns() as f64 / 1_000.0;
    assert!(
        snap.jitter_hist.p999_ns() < 500_000,
        "expected p99.9 jitter < 500 us during 60 Hz UI drag, got {p999_us:.1} us"
    );
}
