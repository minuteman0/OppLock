//! Comprehensive Phase 4 tests for `opplock-ui`:
//! - Cold state, slider/preset/drivetrain overrides, UDP port validation, companion apps
//! - Window geometry persistence & sanitization, CLI flag parsing, privilege action selection
//! - Adaptive 60 Hz / 10 Hz repaint scheduling & debounced cold persistence
//! - Headless `egui` rendering across all 3 tabs (`Drive` / `Settings` / `Diagnostics`),
//!   Dark & Light themes, EN & PT-BR languages, and bad-launch-order banner
//! - Live 60 Hz UI slider-drag + render loop vs 250 Hz `Ultra` Control loop jitter gate
//!   (`0` dropped ticks and `p99.9 < 500 us`)

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use eframe::egui;
use opplock_core::{AppConfig, Drivetrain, PacingMode, ThemeMode};
use opplock_engine::{
    DriverProbeReport, DriverStatus, EngineHandle, EngineOptions, FixedStr, ForzaTitle, UiSnapshot,
};
use opplock_ui::theme::apply_theme;
use opplock_ui::widgets::{controls, header, settings, tiles, wheel_bar};
use opplock_ui::{
    AsyncDriverProbe, COLD_SAVE_DEBOUNCE, INTERACTION_ACTIVE_WINDOW, Language, PrivilegeAction,
    REPAINT_ACTIVE, REPAINT_IDLE, TuningScope, UiActions, UiState, UiTab, build_app_icon,
    format_distance, format_gear, format_latency_ns, parse_cli_args, primary_heal_action,
};

#[test]
fn presets_and_drivetrain_overrides_behave_consistently() {
    let mut state = UiState::new(AppConfig::default(), true, false);
    assert_eq!(state.config.active_preset, "Balanced");

    // Apply built-in preset globally
    assert!(state.apply_preset("Drift Snappy"));
    assert_eq!(state.config.active_preset, "Drift Snappy");
    assert!((state.visible_tuning().self_align - 82.0).abs() < 1e-4);

    // Save custom preset & verify update/delete
    state.visible_tuning_mut().self_align = 66.0;
    assert!(state.save_current_preset("My Touge"));
    assert_eq!(state.config.active_preset, "My Touge");
    assert!(state.config.presets.iter().any(|p| p.name == "My Touge"));
    assert!(!state.save_current_preset("   "));
    assert!(state.delete_preset("My Touge"));
    assert!(!state.config.presets.iter().any(|p| p.name == "My Touge"));

    // Per-drivetrain override isolates RWD without mutating Global
    let global_align = state.config.tuning.self_align;
    state.tuning_scope = TuningScope::Rwd;
    state.visible_tuning_mut().self_align = 88.0;
    assert!(state.config.drivetrain_overrides_enabled);
    assert!(state.scope_has_override());
    assert!((state.config.tuning.self_align - global_align).abs() < 1e-4);

    let rwd_snap = UiSnapshot {
        drivetrain: Drivetrain::Rwd,
        ..UiSnapshot::default()
    };
    let awd_snap = UiSnapshot {
        drivetrain: Drivetrain::Awd,
        ..UiSnapshot::default()
    };
    let rwd_active = state.compile_active_config(&rwd_snap);
    let awd_active = state.compile_active_config(&awd_snap);
    assert!(rwd_active.k_caster > awd_active.k_caster);

    state.clear_scope_override();
    assert!(!state.scope_has_override());
}

#[test]
fn udp_port_companion_apps_and_window_geometry_validate_cleanly() {
    let mut state = UiState::new(AppConfig::default(), true, false);

    // UDP port validation
    state.udp_port_draft = "20888".to_string();
    assert_eq!(state.apply_udp_port_draft(), Ok(20888));
    assert_eq!(state.config.udp_port, 20888);

    state.udp_port_draft = "80".to_string();
    assert!(state.apply_udp_port_draft().is_err());
    state.udp_port_draft = "notaport".to_string();
    assert!(state.apply_udp_port_draft().is_err());

    // HidHide allowlist case-insensitive dedup + trim quotes
    state.allowlist_draft = "\"C:\\Apps\\SimHub.exe\"".to_string();
    assert!(state.add_allowlisted_app());
    assert_eq!(state.config.hidhide_allowlist, vec![r"C:\Apps\SimHub.exe"]);
    state.allowlist_draft = r"c:\apps\simhub.exe".to_string();
    assert!(!state.add_allowlisted_app());
    assert!(state.remove_allowlisted_app(0));
    assert_eq!(state.config.hidhide_allowlist.len(), 0);

    // Window geometry clamping & change detection
    assert!(state.update_window_geometry(Some(120.4), Some(80.6), 600.2, 820.1));
    assert_eq!(state.config.window.x, Some(120.0));
    assert_eq!(state.config.window.y, Some(81.0));
    assert_eq!(state.config.window.width, 600.0);
    assert_eq!(state.config.window.height, 820.0);
    // Tiny sub-pixel noise does not mark dirty
    assert!(!state.update_window_geometry(Some(120.0), Some(81.0), 600.5, 820.4));
    // Invalid NaN dimensions ignored
    assert!(!state.update_window_geometry(Some(f32::NAN), None, f32::NAN, 700.0));
}

#[test]
fn cli_flag_parser_privilege_actions_and_formatters_work() {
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
    assert_eq!(flags.hz, Some(250)); // snapped to CONTROL_HZ_STEPS
    assert_eq!(flags.pacing, Some(PacingMode::Balanced));
    assert_eq!(flags.port, Some(20778));
    assert!(flags.auto_heal);

    assert!(parse_cli_args(["--unknown-flag"]).is_err());
    assert!(parse_cli_args(["--pacing", "turbo"]).is_err());

    // Privilege recommendation
    assert_eq!(
        primary_heal_action(false),
        PrivilegeAction::ElevateHealUsbOnly
    );
    assert_eq!(primary_heal_action(true), PrivilegeAction::HealUsbInPlace);

    // Formatters & i18n
    assert_eq!(format_distance(412.4), "412 m");
    assert_eq!(format_distance(12_480.0), "12.48 km");
    assert_eq!(format_distance(f64::NAN), "0 m");
    assert_eq!(format_gear(0), "R");
    assert_eq!(format_gear(3), "3");
    assert_eq!(format_gear(11), "N");
    assert_eq!(format_latency_ns(42_500), "42.5 us");
    assert_eq!(format_latency_ns(1_250_000), "1.25 ms");

    assert_eq!(Language::from_code("pt-BR"), Language::PtBr);
    assert_eq!(Language::from_code("en"), Language::En);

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
    // Recent interaction -> 60 Hz
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, base + Duration::from_millis(100)),
        REPAINT_ACTIVE
    );
    // Past interaction window, no telemetry, Drive tab -> 10 Hz
    let later = base + INTERACTION_ACTIVE_WINDOW + Duration::from_millis(50);
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, later),
        REPAINT_IDLE
    );

    // Receiving telemetry -> 60 Hz
    let active_snap = UiSnapshot {
        telemetry_receiving: true,
        ..UiSnapshot::default()
    };
    assert_eq!(
        state.desired_repaint_interval(&active_snap, later),
        REPAINT_ACTIVE
    );

    // Diagnostics tab -> 60 Hz
    state.tab = UiTab::Diagnostics;
    assert_eq!(
        state.desired_repaint_interval(&idle_snap, later),
        REPAINT_ACTIVE
    );

    // Cold persistence debounce
    state.mark_cold_dirty(base);
    assert!(!state.should_flush_cold_config(base + Duration::from_millis(100)));
    assert!(state.should_flush_cold_config(base + COLD_SAVE_DEBOUNCE + Duration::from_millis(10)));
}

#[test]
fn headless_egui_renders_all_tabs_themes_and_languages_without_panics() {
    let ctx = egui::Context::default();
    let mut state = UiState::new(AppConfig::default(), true, true);
    state.driver_probe = AsyncDriverProbe::with_report(DriverProbeReport {
        vigem: DriverStatus {
            installed: true,
            version: Some("1.22.0".to_string()),
            display_name: Some("ViGEm Bus Driver".to_string()),
            service_present: true,
            device_link_present: false,
        },
        hidhide: DriverStatus {
            installed: true,
            version: Some("1.5.230".to_string()),
            display_name: Some("HidHide".to_string()),
            service_present: true,
            device_link_present: true,
        },
    });

    let snap = UiSnapshot {
        tick_count: 12_500,
        udp_packets: 3_000,
        actual_hz: 250.0,
        target_hz: 250,
        raw_stick_x: 0.25,
        wheel_theta: -0.42,
        wheel_omega: -1.8,
        tau_driver: 3.2,
        tau_caster: -7.5,
        tau_yaw: -1.4,
        beta_pred: 0.38,
        speed_gate: 1.0,
        speed_kmh: 128.4,
        rpm: 7100.0,
        rpm_top: 8200.0,
        accel: 0.85,
        brake: 0.10,
        handbrake: 0.0,
        car_ordinal: 1234,
        car_class: 4,
        car_pi: 898,
        car_name: FixedStr::from_str_trunc("Nissan Silvia SPEC-R"),
        drivetrain: Drivetrain::Rwd,
        gear: 3,
        game_running: true,
        game_title: Some(ForzaTitle::ForzaHorizon5),
        telemetry_receiving: true,
        telemetry_alive: true,
        pad_connected: true,
        pad_trigger_left: 140,
        pad_trigger_right: 210,
        haptic_backend: opplock_core::HapticBackend::WgiImpulseTriggers,
        vigem_connected: true,
        cloak_applied_after_game: true,
        ..UiSnapshot::default()
    };

    for theme in [ThemeMode::Dark, ThemeMode::Light] {
        state.config.theme = theme;
        for lang in [Language::En, Language::PtBr] {
            state.set_language(lang);
            for tab in [UiTab::Drive, UiTab::Settings, UiTab::Diagnostics] {
                state.tab = tab;
                let mut actions = UiActions::default();
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::Vec2::new(560.0, 820.0),
                    )),
                    ..Default::default()
                };

                let mut header_h = 0.0_f32;
                let mut central_h = 0.0_f32;
                let full_out = ctx.run(raw_input, |ctx| {
                    let p = apply_theme(ctx, state.config.theme, state.config.ui_scale);
                    let hdr_resp = egui::TopBottomPanel::top("hdr").show(ctx, |ui| {
                        header::show_header(ui, &p, &mut state, &snap, &mut actions);
                    });
                    header_h = hdr_resp.response.rect.height();
                    let body_resp = egui::CentralPanel::default().show(ctx, |ui| match state.tab {
                        UiTab::Drive => {
                            let s = state.strings();
                            wheel_bar::show_wheel_visualizer(ui, &p, s, &snap);
                            tiles::show_telemetry_tiles(ui, &p, &state, &snap, &mut actions);
                            controls::show_ffb_controls(ui, &p, &mut state, &mut actions);
                            tiles::show_compact_rt_strip(ui, &p, &mut state, &snap, &mut actions);
                        }
                        UiTab::Settings => {
                            settings::show_settings_tab(ui, &p, &mut state, &snap, &mut actions);
                        }
                        UiTab::Diagnostics => {
                            tiles::show_diagnostics_tab(ui, &p, &mut state, &snap, &mut actions);
                        }
                    });
                    central_h = body_resp.response.rect.height();
                });

                assert_ne!(full_out.shapes.len(), 0);
                // Guard against vertical panel expansion bugs: header stays compact even with alert banner.
                assert!(
                    header_h < 250.0,
                    "header unexpectedly expanded to {header_h:.1} px"
                );
                assert!(
                    central_h > 500.0,
                    "central panel starved to {central_h:.1} px"
                );
            }
        }
    }
}

#[test]
fn ui_trigger_haptics_config_compiles_to_active_config() {
    let mut cfg = AppConfig::default();
    assert!(cfg.trigger_haptics);
    assert_eq!(cfg.trigger_haptics_strength, 85.0);

    cfg.trigger_haptics_strength = 60.0;
    let state = UiState::new(cfg, true, false);
    let snap = UiSnapshot::default();
    let active = state.compile_active_config(&snap);
    assert!(active.trigger_haptics_enabled);
    assert!((active.trigger_haptics_scale - 0.60).abs() < 1e-6);

    let mut state_off = UiState::new(
        AppConfig {
            trigger_haptics: false,
            trigger_haptics_strength: 100.0,
            ..AppConfig::default()
        },
        true,
        false,
    );
    state_off.config.sanitize();
    let active_off = state_off.compile_active_config(&snap);
    assert!(!active_off.trigger_haptics_enabled);
    assert_eq!(active_off.trigger_haptics_scale, 0.0);
}

#[test]
fn ui_60hz_slider_drag_does_not_degrade_250hz_control_jitter() {
    let temp_dir = std::env::temp_dir().join(format!("opplock_ui_jitter_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let cfg = AppConfig {
        control_hz: 250,
        pacing_mode: PacingMode::Ultra,
        ..AppConfig::default()
    };

    let mut engine = EngineHandle::start(EngineOptions {
        config: cfg.clone(),
        state_dir: Some(temp_dir.clone()),
        dry_run: true,
        synthetic: true,
        udp_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        udp_port_override: Some(0),
        debug_csv_path: None,
        auto_heal: false,
    })
    .expect("start engine for UI jitter test");

    let ctx = egui::Context::default();
    let mut state = UiState::new(cfg, true, true);

    // Warm up engine threads and egui's one-time font/glyph atlas build before resetting
    // histograms so steady-state 60 Hz slider drag is measured without startup noise.
    let warmup_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(540.0, 760.0),
        )),
        ..Default::default()
    };
    let warmup_snap = engine.snapshot();
    let mut warmup_actions = UiActions::default();
    let _ = ctx.run(warmup_input, |ctx| {
        let p = apply_theme(ctx, state.config.theme, state.config.ui_scale);
        egui::CentralPanel::default().show(ctx, |ui| {
            header::show_header(ui, &p, &mut state, &warmup_snap, &mut warmup_actions);
            let s = state.strings();
            wheel_bar::show_wheel_visualizer(ui, &p, s, &warmup_snap);
            tiles::show_telemetry_tiles(ui, &p, &state, &warmup_snap, &mut warmup_actions);
            controls::show_ffb_controls(ui, &p, &mut state, &mut warmup_actions);
            tiles::show_compact_rt_strip(ui, &p, &mut state, &warmup_snap, &mut warmup_actions);
        });
    });
    std::thread::sleep(Duration::from_millis(150));
    engine.reset_histograms().expect("reset histograms");
    std::thread::sleep(Duration::from_millis(40));

    let started = Instant::now();
    let mut frame_idx = 0u32;

    // Simulate 1.2 seconds of continuous 60 Hz UI frames + live lock-free slider dragging.
    while started.elapsed() < Duration::from_millis(1200) {
        let frame_start = Instant::now();
        let snap = engine.snapshot();

        // Simulate continuous slider drag sweeping Self-Align & Yaw Damping
        let phase = (frame_idx as f32 * 0.15).sin();
        state.config.tuning.self_align = 55.0 + phase * 30.0;
        state.config.tuning.yaw_damping = 45.0 - phase * 20.0;
        let active = state.compile_active_config(&snap);
        engine.publish_active_config(active);

        let mut actions = UiActions::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(540.0, 760.0),
            )),
            ..Default::default()
        };

        let _ = ctx.run(raw_input, |ctx| {
            let p = apply_theme(ctx, state.config.theme, state.config.ui_scale);
            egui::CentralPanel::default().show(ctx, |ui| {
                header::show_header(ui, &p, &mut state, &snap, &mut actions);
                let s = state.strings();
                wheel_bar::show_wheel_visualizer(ui, &p, s, &snap);
                tiles::show_telemetry_tiles(ui, &p, &state, &snap, &mut actions);
                controls::show_ffb_controls(ui, &p, &mut state, &mut actions);
                tiles::show_compact_rt_strip(ui, &p, &mut state, &snap, &mut actions);
            });
        });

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
