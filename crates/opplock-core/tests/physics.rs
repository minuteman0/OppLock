use core::mem::{align_of, size_of};

use opplock_core::constants::{
    BUTTON_GLITCH_FILTER_NS, DRIFT_GRACE_NS, FORZA_DASH_MIN_BYTES, HAPTICS_FAST_EDGE_INTERVAL_NS,
    HAPTICS_STEADY_INTERVAL_NS, OFF_ACCEL, OFF_ANGULAR_VELOCITY_Y, OFF_BRAKE, OFF_CAR_CLASS,
    OFF_CAR_ORDINAL, OFF_CAR_PI, OFF_CLUTCH, OFF_CURRENT_ENGINE_RPM, OFF_DRIVETRAIN_TYPE,
    OFF_ENGINE_IDLE_RPM, OFF_ENGINE_MAX_RPM, OFF_GEAR, OFF_HANDBRAKE, OFF_IS_RACE_ON, OFF_SPEED,
    OFF_SURFACE_RUMBLE_FL, OFF_SURFACE_RUMBLE_FR, OFF_SURFACE_RUMBLE_RL, OFF_SURFACE_RUMBLE_RR,
    OFF_TIRE_SLIP_ANGLE_FL, OFF_TIRE_SLIP_ANGLE_FR, OFF_TIRE_SLIP_ANGLE_RL, OFF_TIRE_SLIP_ANGLE_RR,
    OFF_TIRE_SLIP_RATIO_FL, OFF_TIRE_SLIP_RATIO_FR, OFF_TIRE_SLIP_RATIO_RL, OFF_TIRE_SLIP_RATIO_RR,
    OFF_VELOCITY_X, OFF_VELOCITY_Z, OFF_WHEEL_ON_RUMBLE_STRIP_FL, OFF_WHEEL_ON_RUMBLE_STRIP_FR,
    OFF_WHEEL_ON_RUMBLE_STRIP_RL, OFF_WHEEL_ON_RUMBLE_STRIP_RR, TELEMETRY_STALE_NS, XINPUT_A,
    XINPUT_B, XINPUT_LB, XINPUT_RB, XINPUT_X,
};
use opplock_core::{
    ActiveConfig, AppConfig, ButtonRouter, CarCatalog, DriftInput, DriftTracker, Drivetrain,
    FfbTuning, GameTelemetryState, GamepadReport, HAPTICS_FLAG_PAD_CONNECTED,
    HAPTICS_FLAG_RUMBLE_ENABLED, HAPTICS_FLAG_TRIGGERS_ENABLED, HapticBackend, HapticsCommand,
    HapticsShaper, PacingMode, RawGamepadInput, ShapedHaptics, SharedPadPolicy, Telemetry,
    TriggerHaptics, VirtualFfbWheel, apply_game_deadzone, class_name, drivetrain_name,
    normalize_stick_i16, pack_haptics, parse_forza_dash, quantize_motor_u8, snap_control_hz,
    steer_to_i16, unpack_haptics,
};

fn build_dash_packet(
    is_race_on: i32,
    vx: f32,
    vz: f32,
    yaw_rate: f32,
    speed: f32,
    brake: u8,
) -> [u8; FORZA_DASH_MIN_BYTES] {
    let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
    pkt[OFF_IS_RACE_ON..OFF_IS_RACE_ON + 4].copy_from_slice(&is_race_on.to_le_bytes());
    pkt[OFF_ENGINE_MAX_RPM..OFF_ENGINE_MAX_RPM + 4].copy_from_slice(&8000.0_f32.to_le_bytes());
    pkt[OFF_ENGINE_IDLE_RPM..OFF_ENGINE_IDLE_RPM + 4].copy_from_slice(&900.0_f32.to_le_bytes());
    pkt[OFF_CURRENT_ENGINE_RPM..OFF_CURRENT_ENGINE_RPM + 4]
        .copy_from_slice(&5200.0_f32.to_le_bytes());
    pkt[OFF_VELOCITY_X..OFF_VELOCITY_X + 4].copy_from_slice(&vx.to_le_bytes());
    pkt[OFF_VELOCITY_Z..OFF_VELOCITY_Z + 4].copy_from_slice(&vz.to_le_bytes());
    pkt[OFF_ANGULAR_VELOCITY_Y..OFF_ANGULAR_VELOCITY_Y + 4]
        .copy_from_slice(&yaw_rate.to_le_bytes());
    pkt[OFF_TIRE_SLIP_ANGLE_FL..OFF_TIRE_SLIP_ANGLE_FL + 4]
        .copy_from_slice(&0.12_f32.to_le_bytes());
    pkt[OFF_TIRE_SLIP_ANGLE_FR..OFF_TIRE_SLIP_ANGLE_FR + 4]
        .copy_from_slice(&0.18_f32.to_le_bytes());
    pkt[OFF_TIRE_SLIP_ANGLE_RL..OFF_TIRE_SLIP_ANGLE_RL + 4]
        .copy_from_slice(&0.40_f32.to_le_bytes());
    pkt[OFF_TIRE_SLIP_ANGLE_RR..OFF_TIRE_SLIP_ANGLE_RR + 4]
        .copy_from_slice(&0.50_f32.to_le_bytes());
    pkt[OFF_CAR_ORDINAL..OFF_CAR_ORDINAL + 4].copy_from_slice(&441_i32.to_le_bytes());
    pkt[OFF_CAR_CLASS..OFF_CAR_CLASS + 4].copy_from_slice(&4_i32.to_le_bytes());
    pkt[OFF_CAR_PI..OFF_CAR_PI + 4].copy_from_slice(&850_i32.to_le_bytes());
    pkt[OFF_DRIVETRAIN_TYPE..OFF_DRIVETRAIN_TYPE + 4].copy_from_slice(&1_i32.to_le_bytes());
    pkt[OFF_SPEED..OFF_SPEED + 4].copy_from_slice(&speed.to_le_bytes());
    pkt[OFF_ACCEL] = 200;
    pkt[OFF_BRAKE] = brake;
    pkt[OFF_CLUTCH] = 0;
    pkt[OFF_HANDBRAKE] = 0;
    pkt[OFF_GEAR] = 3;
    pkt
}

#[test]
fn ffb_exact_odd_symmetry() {
    let cfg = ActiveConfig::default();
    let mut wheel_pos = VirtualFfbWheel::new();
    let mut wheel_neg = VirtualFfbWheel::new();
    let dt = 1.0 / 250.0;

    for i in 0..500 {
        let t = (i as f32) * dt;
        let stick = (t * 2.5).sin() * 0.65;
        let beta = (t * 1.7).sin() * 0.55;
        let yaw = (t * 2.1).cos() * 1.1;

        let tm_pos = Telemetry {
            speed_mps: 30.0,
            beta,
            yaw_rate: yaw,
            brake: 0.25,
            ..Telemetry::default()
        };
        let tm_neg = Telemetry {
            speed_mps: 30.0,
            beta: -beta,
            yaw_rate: -yaw,
            brake: 0.25,
            ..Telemetry::default()
        };

        let (out_pos, diag_pos) =
            wheel_pos.update(stick, &tm_pos, Drivetrain::Unknown, true, &cfg, dt);
        let (out_neg, diag_neg) =
            wheel_neg.update(-stick, &tm_neg, Drivetrain::Unknown, true, &cfg, dt);

        assert!(
            (out_pos + out_neg).abs() < 1e-5,
            "tick {i}: symmetry violated: {out_pos} vs {out_neg}"
        );
        assert!((diag_pos.omega + diag_neg.omega).abs() < 1e-4);
        assert!((diag_pos.tau_caster + diag_neg.tau_caster).abs() < 1e-5);
        assert!((diag_pos.tau_yaw + diag_neg.tau_yaw).abs() < 1e-5);
        assert!((diag_pos.tau_driver + diag_neg.tau_driver).abs() < 1e-5);
    }
}

#[test]
fn ffb_stability_and_multi_rate_convergence() {
    let cfg = ActiveConfig::default();
    let rates = [60u16, 125, 250, 500];
    let mut final_thetas = Vec::new();
    let duration_s = 1.5_f32;

    for &hz in &rates {
        let mut wheel = VirtualFfbWheel::new();
        let dt = 1.0 / f32::from(hz);
        let steps = (duration_s * f32::from(hz)).round() as usize;

        for step in 0..steps {
            let t = (step as f32) * dt;
            let beta = 0.45 * (1.0 - (-t * 4.0).exp());
            let yaw = 0.8 * (-t * 1.5).exp();
            let tm = Telemetry {
                speed_mps: 28.0,
                beta,
                yaw_rate: yaw,
                brake: 0.0,
                ..Telemetry::default()
            };
            let (out, diag) = wheel.update(0.15, &tm, Drivetrain::Unknown, true, &cfg, dt);
            assert!(out.is_finite() && (-1.0..=1.0).contains(&out));
            assert!(diag.omega.is_finite() && diag.omega.abs() < 100.0);
        }
        final_thetas.push(wheel.theta());
    }

    // All rates (60, 125, 250, 500 Hz) must converge to nearly the same trajectory.
    let ref_theta = final_thetas[3]; // 500 Hz reference
    for (idx, &theta) in final_thetas.iter().enumerate() {
        assert!(
            (theta - ref_theta).abs() < 0.02,
            "rate {} Hz diverged from 500 Hz: {theta} vs {ref_theta}",
            rates[idx]
        );
    }
}

#[test]
fn ffb_end_stop_zero_windup() {
    let cfg = ActiveConfig::default();
    let mut wheel = VirtualFfbWheel::new();
    let dt = 1.0 / 250.0;
    let tm = Telemetry {
        speed_mps: 30.0,
        beta: -0.9, // strong positive caster torque pushing toward +1.0
        yaw_rate: -1.5,
        ..Telemetry::default()
    };

    // Drive hard into the +1.0 lock stop for 1 full second.
    for _ in 0..250 {
        wheel.update(1.0, &tm, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!((wheel.theta() - 1.0).abs() < 1e-6);
    assert_eq!(wheel.omega(), 0.0, "velocity must not wind up against stop");

    // Immediately reverse stick and remove caster torque -> wheel must move left on tick 1.
    let tm_calm = Telemetry {
        speed_mps: 30.0,
        beta: 0.0,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let (next_theta, diag) = wheel.update(-1.0, &tm_calm, Drivetrain::Unknown, true, &cfg, dt);
    assert!(next_theta < 1.0, "wheel should leave +1.0 stop immediately");
    assert!(diag.omega < 0.0);
}

#[test]
fn ffb_caster_equilibrium_and_driver_override() {
    let tuning = FfbTuning {
        self_align: 72.0,
        yaw_damping: 0.0,
        wheel_weight: 35.0,
        driver_grip: 80.0,
        min_speed: 10.0,
        lead_time_ms: 0.0,
        brake_release: 0.0,
        steer_expo: 1.0,
        speed_sens: 0.0,
        game_dz: 0.0,
    };
    let cfg = ActiveConfig::from_tuning(
        tuning,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );

    // Steady positive sideslip (20 deg = 0.349 rad) with hands-off stick ->
    // relaxed palm lets front wheels align closely with road velocity vector (-beta / LOCK_ANGLE_RAD).
    let mut wheel = VirtualFfbWheel::new();
    let tm = Telemetry {
        speed_mps: 30.0, // 108 km/h -> speed_gate = 1.0
        beta: 0.35,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let dt = 1.0 / 250.0;
    for _ in 0..500 {
        wheel.update(0.0, &tm, Drivetrain::Unknown, true, &cfg, dt);
    }

    assert!(
        (-0.45..=-0.28).contains(&wheel.theta()),
        "hands-off 20 deg slide should countersteer cleanly around -0.35, got {}",
        wheel.theta()
    );

    // Driver override authority via variable hand impedance + pneumatic trail yield:
    // pushing stick right (+0.90) during a slide immediately gives strong initiation authority.
    for _ in 0..100 {
        wheel.update(0.90, &tm, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!(
        wheel.theta() > 0.65,
        "driver must effortlessly override caster on initiation, got {}",
        wheel.theta()
    );
}

#[test]
fn ffb_straight_line_crisp_response_and_zero_gain_neutrality() {
    let cfg = ActiveConfig::default();
    let mut wheel = VirtualFfbWheel::new();
    let dt = 1.0 / 250.0;
    let tm_straight = Telemetry {
        speed_mps: 40.0, // 144 km/h
        beta: 0.0,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };

    // Straight-line step to +0.80 must reach >90% within 32 ms (zero centering fight).
    for _ in 0..8 {
        wheel.update(0.80, &tm_straight, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!(
        wheel.theta() >= 0.72,
        "straight-line steering lagged or fought centering: got {}",
        wheel.theta()
    );

    // Full lock (+1.0) reaches 1.0 cleanly in straight-line driving.
    for _ in 0..25 {
        wheel.update(1.0, &tm_straight, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!(
        wheel.theta() >= 0.99,
        "straight-line full lock must reach 1.0, got {}",
        wheel.theta()
    );

    // With self_align = 0 and yaw_damping = 0, sliding still passes stick through neutrally.
    let zero_cfg = ActiveConfig::from_tuning(
        FfbTuning {
            self_align: 0.0,
            yaw_damping: 0.0,
            steer_expo: 1.0,
            speed_sens: 0.0,
            ..FfbTuning::default()
        },
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    wheel.reset();
    let tm_slide = Telemetry {
        speed_mps: 28.0,
        beta: 0.45,
        yaw_rate: 0.9,
        ..Telemetry::default()
    };
    for _ in 0..200 {
        wheel.update(0.50, &tm_slide, Drivetrain::Unknown, true, &zero_cfg, dt);
    }
    assert!(
        (wheel.theta() - 0.50).abs() < 0.02,
        "zero FFB gains must track manual stick neutrally, got {}",
        wheel.theta()
    );
}

#[test]
fn ffb_tire_slip_balance_attenuates_understeer_and_preserves_oversteer() {
    let cfg = ActiveConfig::default();
    let dt = 1.0 / 250.0;

    // 1. Oversteer (rear slip >> front slip): full countersteer preserved.
    let mut wheel_over = VirtualFfbWheel::new();
    let tm_oversteer = Telemetry {
        speed_mps: 25.0,
        beta: 0.35,
        yaw_rate: 0.4,
        front_slip: 0.50,
        rear_slip: 1.70,
        ..Telemetry::default()
    };
    for _ in 0..250 {
        wheel_over.update(0.0, &tm_oversteer, Drivetrain::Unknown, true, &cfg, dt);
    }

    // 2. Zero-slip telemetry (synthetic/unavailable): identical to oversteer (transparent).
    let mut wheel_noslip = VirtualFfbWheel::new();
    let tm_noslip = Telemetry {
        front_slip: 0.0,
        rear_slip: 0.0,
        ..tm_oversteer
    };
    for _ in 0..250 {
        wheel_noslip.update(0.0, &tm_noslip, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!(
        (wheel_over.theta() - wheel_noslip.theta()).abs() < 1e-4,
        "oversteer and zero-slip telemetry must match identically: {} vs {}",
        wheel_over.theta(),
        wheel_noslip.theta()
    );

    // 3. Heavy front-axle understeer (front slip >> rear slip): false countersteer attenuated.
    let mut wheel_under = VirtualFfbWheel::new();
    let tm_understeer = Telemetry {
        front_slip: 1.55,
        rear_slip: 0.20,
        ..tm_oversteer
    };
    for _ in 0..250 {
        wheel_under.update(0.0, &tm_understeer, Drivetrain::Unknown, true, &cfg, dt);
    }
    assert!(
        wheel_under.theta().abs() < wheel_over.theta().abs() * 0.55,
        "heavy front understeer must attenuate countersteer pull: under={} vs over={}",
        wheel_under.theta(),
        wheel_over.theta()
    );
}

#[test]
fn ffb_bypass_and_nan_resilience() {
    let mut cfg = ActiveConfig::default();
    let mut wheel = VirtualFfbWheel::new();
    let tm = Telemetry {
        speed_mps: 30.0,
        beta: 0.5,
        yaw_rate: 1.0,
        ..Telemetry::default()
    };

    // Telemetry not alive -> exact bypass.
    let (out, diag) = wheel.update(0.42, &tm, Drivetrain::Unknown, false, &cfg, 0.004);
    assert!((out - 0.42).abs() < 1e-6);
    assert_eq!(diag.omega, 0.0);

    // Disabled -> exact bypass.
    cfg.enabled = false;
    let (out, _) = wheel.update(-0.77, &tm, Drivetrain::Unknown, true, &cfg, 0.004);
    assert!((out + 0.77).abs() < 1e-6);

    // NaN resilience when enabled.
    cfg.enabled = true;
    let bad_tm = Telemetry {
        speed_mps: f32::NAN,
        beta: f32::INFINITY,
        yaw_rate: f32::NEG_INFINITY,
        brake: f32::NAN,
        ..Telemetry::default()
    };
    let (out, diag) = wheel.update(f32::NAN, &bad_tm, Drivetrain::Unknown, true, &cfg, f32::NAN);
    assert!(out.is_finite() && out == 0.0);
    assert!(diag.theta.is_finite() && diag.omega.is_finite());
}

#[test]
fn telemetry_parse_liveness_and_resilience() {
    // Short packet rejected.
    assert!(parse_forza_dash(&[0u8; 323]).is_none());

    // Valid packet decoded accurately (Forza car-local +X=right: right-hand oversteer slides left -> vx < 0 -> beta > 0).
    let pkt = build_dash_packet(1, -10.0, 20.0, 0.75, 22.36, 128);
    let parsed = parse_forza_dash(&pkt).expect("324B packet must parse");
    assert!(parsed.is_race_on);
    assert!((parsed.telemetry.speed_mps - 22.36).abs() < 1e-3);
    assert!((parsed.telemetry.beta - 10.0_f32.atan2(20.0)).abs() < 1e-5);
    assert!((parsed.telemetry.front_slip - 0.15).abs() < 1e-5);
    assert!((parsed.telemetry.rear_slip - 0.45).abs() < 1e-5);
    assert!((parsed.telemetry.brake - 128.0 / 255.0).abs() < 1e-5);
    assert_eq!(parsed.engine.car_ordinal, 441);
    assert_eq!(parsed.engine.drivetrain, Drivetrain::Rwd);
    assert_eq!(parsed.engine.gear, 3);

    // NaN kinematic floats sanitized without crashing.
    let bad_pkt = build_dash_packet(1, f32::NAN, 20.0, 0.5, 20.0, 0);
    let bad_parsed = parse_forza_dash(&bad_pkt).expect("packet still has valid length");
    assert_eq!(bad_parsed.telemetry.beta, 0.0);
    assert_eq!(bad_parsed.telemetry.speed_mps, 0.0);
    assert_eq!(bad_parsed.drift.angle_deg, 0.0);

    // Liveness transitions: receiving -> alive -> in_menu -> stale.
    let mut state = GameTelemetryState::new();
    assert!(!state.is_receiving(0));
    assert!(!state.is_alive(0));
    assert!(!state.is_in_menu(0));

    state.on_packet(parsed, 1_000_000_000);
    assert!(state.is_receiving(1_100_000_000));
    assert!(state.is_alive(1_100_000_000));
    assert!(!state.is_in_menu(1_100_000_000));

    let menu_pkt = parse_forza_dash(&build_dash_packet(0, 0.0, 0.0, 0.0, 0.0, 0)).unwrap();
    let t_menu = 1_000_000_000 + TELEMETRY_STALE_NS + 10_000_000;
    state.on_packet(menu_pkt, t_menu);
    assert!(state.is_receiving(t_menu + 10_000_000));
    assert!(!state.is_alive(t_menu + 10_000_000));
    assert!(state.is_in_menu(t_menu + 10_000_000));

    // After stale timeout with no packets -> neither receiving nor in_menu.
    let t_stale = t_menu + TELEMETRY_STALE_NS + 1;
    assert!(!state.is_receiving(t_stale));
    assert!(!state.is_in_menu(t_stale));
}

#[test]
fn drift_tracker_lifecycle_transitions_and_odometer() {
    let mut tracker = DriftTracker::new(1000.0);

    // Below enter threshold -> inactive.
    let s0 = tracker.update(
        DriftInput {
            angle_deg: 8.0,
            speed_mps: 20.0,
        },
        true,
        0,
    );
    assert!(!s0.active);

    // Enter right drift.
    let s1 = tracker.update(
        DriftInput {
            angle_deg: 22.0,
            speed_mps: 20.0,
        },
        true,
        100_000_000,
    );
    assert!(s1.active);
    assert_eq!(s1.direction, 1);
    assert!((s1.peak_angle_deg - 22.0).abs() < 1e-4);

    // Deepen angle and cover 0.1 s at 20 m/s -> +2.0 m.
    let s2 = tracker.update(
        DriftInput {
            angle_deg: 38.0,
            speed_mps: 20.0,
        },
        true,
        200_000_000,
    );
    assert!((s2.peak_angle_deg - 38.0).abs() < 1e-4);
    assert!((s2.run_distance_m - 2.0).abs() < 1e-6);
    assert!((s2.odometer_m - 1002.0).abs() < 1e-6);

    // Pass through 0 deg briefly (< 0.5 s grace) and flip to left drift -> 1 transition.
    let s3 = tracker.update(
        DriftInput {
            angle_deg: 1.0,
            speed_mps: 20.0,
        },
        true,
        300_000_000,
    );
    assert!(s3.active, "grace window must keep drift alive");

    let s4 = tracker.update(
        DriftInput {
            angle_deg: -28.0,
            speed_mps: 20.0,
        },
        true,
        500_000_000,
    );
    assert!(s4.active);
    assert_eq!(s4.direction, -1);
    assert_eq!(s4.transitions, 1);

    // Stay straight longer than DRIFT_GRACE_NS -> exit drift, preserve odometer.
    let _ = tracker.update(
        DriftInput {
            angle_deg: 1.0,
            speed_mps: 20.0,
        },
        true,
        600_000_000,
    );
    let s_exit = tracker.update(
        DriftInput {
            angle_deg: 1.0,
            speed_mps: 20.0,
        },
        true,
        600_000_000 + DRIFT_GRACE_NS + 1_000_000,
    );
    assert!(!s_exit.active);
    assert_eq!(s_exit.direction, 0);
    assert!(s_exit.odometer_m > 1005.0);
}

#[test]
fn button_router_glitch_filter_shared_policies_and_deadzone() {
    let mut router = ButtonRouter::new();
    let cfg_selected = ActiveConfig::from_tuning(
        FfbTuning::default(),
        true,
        true,
        100.0,
        SharedPadPolicy::ForwardSelected,
        XINPUT_A | XINPUT_LB,
        false,
    );

    // Uncloaked menu neutrality: virtual pad stays neutral inside menus.
    let raw_press = RawGamepadInput {
        buttons: XINPUT_A | XINPUT_X,
        thumb_lx: 20000,
        right_trigger: 255,
        ..RawGamepadInput::default()
    };
    let menu_rep = router.build_report(raw_press, 0.5, true, &cfg_selected, 0);
    assert_eq!(menu_rep, GamepadReport::neutral());

    // Zero-latency press + 20 ms switch bounce lockout: bounce within < 20 ms is ignored.
    let early = router.build_report(
        RawGamepadInput::default(),
        0.0,
        false,
        &cfg_selected,
        BUTTON_GLITCH_FILTER_NS - 1,
    );
    assert_eq!(
        router.filtered_buttons(),
        XINPUT_A | XINPUT_X,
        "switch bounce within 20 ms must be rejected"
    );
    // In ForwardSelected policy, unselected XINPUT_X suppresses selected XINPUT_A.
    assert_eq!(early.buttons, 0);

    // After 20 ms, releasing XINPUT_X allows XINPUT_A to pass through cleanly.
    let after_filter = router.build_report(
        RawGamepadInput {
            buttons: XINPUT_A,
            ..RawGamepadInput::default()
        },
        0.5,
        false,
        &cfg_selected,
        BUTTON_GLITCH_FILTER_NS + 1_000_000,
    );
    assert_eq!(after_filter.buttons, XINPUT_A);

    // SteerOnly policy emits steering only with zero button interference.
    let cfg_steer_only = ActiveConfig::from_tuning(
        FfbTuning::default(),
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        XINPUT_A | XINPUT_LB,
        false,
    );
    let rep_steer_only = router.build_report(
        RawGamepadInput {
            buttons: XINPUT_A,
            ..RawGamepadInput::default()
        },
        0.4,
        false,
        &cfg_steer_only,
        100_000_000,
    );
    assert_eq!(rep_steer_only.buttons, 0);
    assert!(rep_steer_only.thumb_lx > 10_000);

    // ForwardUnconditional forwards selected mask even while other buttons are held.
    let cfg_uncond = ActiveConfig::from_tuning(
        FfbTuning::default(),
        true,
        true,
        100.0,
        SharedPadPolicy::ForwardUnconditional,
        XINPUT_A | XINPUT_LB,
        false,
    );
    let rep_uncond = router.build_report(
        RawGamepadInput {
            buttons: XINPUT_A | XINPUT_B,
            ..RawGamepadInput::default()
        },
        0.0,
        false,
        &cfg_uncond,
        200_000_000,
    );
    assert_eq!(rep_uncond.buttons, XINPUT_A);

    // Cloaked full passthrough forwards all axes, triggers, and filtered buttons even in menu.
    let cfg_cloaked = ActiveConfig::from_tuning(
        FfbTuning::default(),
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        true,
    );
    let rep_cloaked = router.build_report(
        RawGamepadInput {
            buttons: XINPUT_A | XINPUT_RB,
            thumb_ly: 12345,
            left_trigger: 99,
            right_trigger: 200,
            ..RawGamepadInput::default()
        },
        -0.5,
        true,
        &cfg_cloaked,
        500_000_000,
    );
    assert_eq!(rep_cloaked.buttons, XINPUT_A | XINPUT_RB);
    assert_eq!(rep_cloaked.thumb_ly, 12345);
    assert_eq!(rep_cloaked.left_trigger, 99);
    assert_eq!(rep_cloaked.right_trigger, 200);

    // Stick normalization & C1-smooth Forza inner deadzone compensation.
    assert_eq!(normalize_stick_i16(0), 0.0);
    assert_eq!(normalize_stick_i16(900), 0.0); // within 3% STICK_DZ
    assert!((normalize_stick_i16(32767) - 1.0).abs() < 1e-6);
    assert!((normalize_stick_i16(-32768) + 1.0).abs() < 1e-6);

    assert_eq!(apply_game_deadzone(0.0, 0.25), 0.0);
    assert!(
        apply_game_deadzone(0.002, 0.25) < 0.01,
        "tiny residual must ramp C1-smoothly instead of jumping to 0.25"
    );
    assert!((apply_game_deadzone(0.5, 0.25) - 0.625).abs() < 1e-6);
    assert!((apply_game_deadzone(-0.5, 0.25) + 0.625).abs() < 1e-6);
    assert_eq!(steer_to_i16(1.0, 0.25), 32767);
    assert_eq!(steer_to_i16(-1.0, 0.25), -32767);
}

#[test]
fn config_layout_sanitization_modes_and_catalog() {
    // ActiveConfig must occupy exactly one 64-byte cache line.
    assert_eq!(size_of::<ActiveConfig>(), 64);
    assert_eq!(align_of::<ActiveConfig>(), 64);

    // Sanitization repairs NaN, out-of-range values, and locks hidden dynamics to defaults.
    let mut cfg = AppConfig {
        udp_port: 80,
        rumble_strength: f32::NAN,
        odometer_m: -50.0,
        auto_car_adjust: false,
        carx_override: true,
        tuning: FfbTuning {
            self_align: 500.0,
            yaw_damping: -10.0,
            steer_expo: f32::INFINITY,
            driver_grip: 150.0,
            min_speed: 500.0,
            wheel_weight: 99.0,
            lead_time_ms: 120.0,
            brake_release: 0.0,
            speed_sens: 100.0,
            game_dz: 0.0,
        },
        ..AppConfig::default()
    };
    cfg.sanitize();
    assert_eq!(cfg.udp_port, 1024);
    assert_eq!(cfg.rumble_strength, 100.0);
    assert_eq!(cfg.odometer_m, 0.0);
    assert_eq!(cfg.tuning.self_align, 100.0);
    assert_eq!(cfg.tuning.yaw_damping, 0.0);
    assert_eq!(cfg.tuning.steer_expo, 1.30);
    assert_eq!(cfg.tuning.driver_grip, 100.0);
    assert_eq!(cfg.tuning.min_speed, 120.0);
    // Advanced FFB dynamics are fixed internally (not user-configurable).
    assert_eq!(cfg.tuning.wheel_weight, 40.0);
    assert_eq!(cfg.tuning.lead_time_ms, 55.0);
    assert_eq!(cfg.tuning.brake_release, 50.0);
    assert_eq!(cfg.tuning.speed_sens, 0.0);
    assert_eq!(cfg.tuning.game_dz, 24.0);

    // Fixed infrastructure defaults compile into ActiveConfig.
    let active = cfg.to_active_config(true);
    assert!(active.physical_pad_cloaked);
    assert!(!active.auto_car_adjust());
    assert!(active.carx_override());
    assert!(!active.trigger_haptics_enabled);
    assert_eq!(active.trigger_haptics_scale, 0.0);
    assert_eq!(active.shared_pad_policy, SharedPadPolicy::SteerOnly);
    assert_eq!(active.passthrough_mask, 0);

    // Default UDP port matches Forza Data Out's standard port.
    assert_eq!(AppConfig::default().udp_port, 20777);
    assert!(AppConfig::default().auto_car_adjust);
    assert!(!AppConfig::default().carx_override);

    // Hz snapping & PacingMode margins.
    assert_eq!(snap_control_hz(50), 60);
    assert_eq!(snap_control_hz(100), 125);
    assert_eq!(snap_control_hz(300), 250);
    assert_eq!(snap_control_hz(1000), 500);
    assert_eq!(PacingMode::Eco.spin_margin_ns(), 0);
    assert_eq!(PacingMode::Balanced.spin_margin_ns(), 150_000);
    assert_eq!(PacingMode::Ultra.spin_margin_ns(), 500_000);

    // Serde JSON roundtrip.
    let json = serde_json::to_string(&cfg).expect("serialize AppConfig");
    let decoded: AppConfig = serde_json::from_str(&json).expect("deserialize AppConfig");
    assert_eq!(decoded, cfg);

    // User-extensible CarCatalog supports flat JSON, structured JSON array, and CSV.
    let flat = CarCatalog::from_json(r#"{"441": "2000 Nissan Silvia Spec-R"}"#).unwrap();
    assert_eq!(flat.get(441), Some("2000 Nissan Silvia Spec-R"));

    let structured = CarCatalog::from_json(
        r#"[{"ordinal": 441, "year": 2000, "make": "Nissan", "model": "Silvia Spec-R"}]"#,
    )
    .unwrap();
    assert_eq!(structured.get(441), Some("2000 Nissan Silvia Spec-R"));

    let csv = CarCatalog::from_csv("ordinal,name\n# comment\n441,2000 Nissan Silvia Spec-R\n");
    assert_eq!(csv.get(441), Some("2000 Nissan Silvia Spec-R"));
    assert_eq!(csv.len(), 1);

    assert_eq!(class_name(4), "S1");
    assert_eq!(class_name(99), "?");
    assert_eq!(drivetrain_name(1), "RWD");
    assert_eq!(drivetrain_name(2), "AWD");
    assert_eq!(drivetrain_name(0), "FWD");
}

#[test]
fn auto_car_adjust_scales_strength_by_drivetrain_and_adapts_awd() {
    let base = FfbTuning {
        self_align: 72.0,
        yaw_damping: 0.0,
        driver_grip: 80.0,
        min_speed: 0.0,
        lead_time_ms: 0.0,
        brake_release: 0.0,
        steer_expo: 1.0,
        speed_sens: 0.0,
        game_dz: 0.0,
        ..FfbTuning::default()
    };
    let cfg_auto = ActiveConfig::from_tuning(
        base,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    )
    .with_assist_modes(true, false);
    let cfg_off = ActiveConfig::from_tuning(
        base,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    )
    .with_assist_modes(false, false);
    let dt = 1.0 / 250.0;

    let run = |cfg: &ActiveConfig, drivetrain: Drivetrain, beta: f32| -> f32 {
        let mut wheel = VirtualFfbWheel::new();
        let tm = Telemetry {
            speed_mps: 30.0,
            beta,
            yaw_rate: 0.0,
            ..Telemetry::default()
        };
        for _ in 0..400 {
            wheel.update(0.0, &tm, drivetrain, true, cfg, dt);
        }
        wheel.theta()
    };

    // Steady 37 deg slide (deep enough for full AWD share).
    let rwd = run(&cfg_auto, Drivetrain::Rwd, 0.65);
    let fwd = run(&cfg_auto, Drivetrain::Fwd, 0.65);
    let awd_deep = run(&cfg_auto, Drivetrain::Awd, 0.65);
    assert!(rwd.abs() > 0.2, "RWD should countersteer, got {rwd}");
    assert!(
        fwd.abs() < rwd.abs() * 0.9,
        "FWD should use reduced strength: fwd={fwd}, rwd={rwd}"
    );
    assert!(
        (awd_deep - rwd).abs() < 0.03,
        "AWD at deep angle should converge near full strength: awd={awd_deep}, rwd={rwd}"
    );

    // Shallow AWD angle uses the floor factor (85% of baseline).
    let rwd_shallow = run(&cfg_auto, Drivetrain::Rwd, 0.10);
    let awd_shallow = run(&cfg_auto, Drivetrain::Awd, 0.10);
    assert!(
        awd_shallow.abs() < rwd_shallow.abs() * 0.93,
        "shallow AWD should be eased: awd_shallow={awd_shallow}, rwd_shallow={rwd_shallow}"
    );

    // With Auto car adjust off, every drivetrain uses the same global strength.
    let fwd_off = run(&cfg_off, Drivetrain::Fwd, 0.65);
    let rwd_off = run(&cfg_off, Drivetrain::Rwd, 0.65);
    assert!(
        (fwd_off - rwd_off).abs() < 1e-4,
        "auto adjust off must keep a single global strength: {fwd_off} vs {rwd_off}"
    );

    // Drivetrain memory: after seeing AWD, an Unknown frame keeps the AWD adaptation.
    let mut wheel = VirtualFfbWheel::new();
    let tm_awd = Telemetry {
        speed_mps: 30.0,
        beta: 0.65,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    for _ in 0..400 {
        wheel.update(0.0, &tm_awd, Drivetrain::Awd, true, &cfg_auto, dt);
    }
    let before = wheel.theta();
    for _ in 0..40 {
        wheel.update(0.0, &tm_awd, Drivetrain::Unknown, true, &cfg_auto, dt);
    }
    assert!(
        (wheel.theta() - before).abs() < 0.03,
        "Unknown drivetrain should remember last known AWD mode: before={before}, after={}",
        wheel.theta()
    );
}

#[test]
fn carx_override_takes_over_countersteer_during_slide() {
    let base = FfbTuning {
        self_align: 72.0,
        yaw_damping: 0.0,
        driver_grip: 80.0,
        min_speed: 0.0,
        lead_time_ms: 0.0,
        brake_release: 0.0,
        steer_expo: 1.0,
        speed_sens: 0.0,
        game_dz: 0.0,
        ..FfbTuning::default()
    };
    let cfg_off = ActiveConfig::from_tuning(
        base,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    )
    .with_assist_modes(false, false);
    let cfg_on = ActiveConfig::from_tuning(
        base,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    )
    .with_assist_modes(false, true);
    let dt = 1.0 / 250.0;

    let tm_slide = Telemetry {
        speed_mps: 30.0,
        beta: 0.45, // positive sideslip -> countersteer goes negative
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let tm_straight = Telemetry {
        speed_mps: 30.0,
        beta: 0.0,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };

    // Stick held INTO the slide (+0.85) while beta > 0 (countersteer is negative).
    let mut wheel_off = VirtualFfbWheel::new();
    let mut wheel_on = VirtualFfbWheel::new();
    for _ in 0..400 {
        wheel_off.update(0.85, &tm_slide, Drivetrain::Rwd, true, &cfg_off, dt);
        wheel_on.update(0.85, &tm_slide, Drivetrain::Rwd, true, &cfg_on, dt);
    }
    assert!(
        wheel_off.theta() > 0.4,
        "ordinary assist yields to opposing stick, got {}",
        wheel_off.theta()
    );
    assert!(
        wheel_on.theta() < -0.2,
        "sovereign countersteer must take over in a slide, got {}",
        wheel_on.theta()
    );

    // Outside a slide (straight-line grip), both modes behave identically.
    let mut wheel_off_s = VirtualFfbWheel::new();
    let mut wheel_on_s = VirtualFfbWheel::new();
    for _ in 0..100 {
        wheel_off_s.update(0.6, &tm_straight, Drivetrain::Rwd, true, &cfg_off, dt);
        wheel_on_s.update(0.6, &tm_straight, Drivetrain::Rwd, true, &cfg_on, dt);
    }
    assert!(
        (wheel_off_s.theta() - wheel_on_s.theta()).abs() < 1e-4,
        "override must not change straight-line steering: {} vs {}",
        wheel_off_s.theta(),
        wheel_on_s.theta()
    );
}

#[test]
fn parse_forza_dash_decodes_slip_ratio_rumble_strip_and_surface_rumble() {
    let mut pkt = build_dash_packet(1, -4.0, 22.0, 0.4, 24.0, 180);
    pkt[OFF_TIRE_SLIP_RATIO_FL..OFF_TIRE_SLIP_RATIO_FL + 4]
        .copy_from_slice(&(-1.75_f32).to_le_bytes());
    pkt[OFF_TIRE_SLIP_RATIO_FR..OFF_TIRE_SLIP_RATIO_FR + 4]
        .copy_from_slice(&(-1.50_f32).to_le_bytes());
    pkt[OFF_TIRE_SLIP_RATIO_RL..OFF_TIRE_SLIP_RATIO_RL + 4]
        .copy_from_slice(&2.25_f32.to_le_bytes());
    pkt[OFF_TIRE_SLIP_RATIO_RR..OFF_TIRE_SLIP_RATIO_RR + 4]
        .copy_from_slice(&f32::NAN.to_le_bytes());

    pkt[OFF_WHEEL_ON_RUMBLE_STRIP_FL..OFF_WHEEL_ON_RUMBLE_STRIP_FL + 4]
        .copy_from_slice(&1_i32.to_le_bytes());
    pkt[OFF_WHEEL_ON_RUMBLE_STRIP_FR..OFF_WHEEL_ON_RUMBLE_STRIP_FR + 4]
        .copy_from_slice(&0_i32.to_le_bytes());
    pkt[OFF_WHEEL_ON_RUMBLE_STRIP_RL..OFF_WHEEL_ON_RUMBLE_STRIP_RL + 4]
        .copy_from_slice(&0_i32.to_le_bytes());
    pkt[OFF_WHEEL_ON_RUMBLE_STRIP_RR..OFF_WHEEL_ON_RUMBLE_STRIP_RR + 4]
        .copy_from_slice(&1_i32.to_le_bytes());

    pkt[OFF_SURFACE_RUMBLE_FL..OFF_SURFACE_RUMBLE_FL + 4].copy_from_slice(&0.35_f32.to_le_bytes());
    pkt[OFF_SURFACE_RUMBLE_FR..OFF_SURFACE_RUMBLE_FR + 4]
        .copy_from_slice(&(-0.5_f32).to_le_bytes());
    pkt[OFF_SURFACE_RUMBLE_RL..OFF_SURFACE_RUMBLE_RL + 4]
        .copy_from_slice(&f32::INFINITY.to_le_bytes());
    pkt[OFF_SURFACE_RUMBLE_RR..OFF_SURFACE_RUMBLE_RR + 4].copy_from_slice(&0.60_f32.to_le_bytes());

    let parsed = parse_forza_dash(&pkt).expect("valid dash packet");
    assert_eq!(parsed.telemetry.slip_ratio, [-1.75, -1.50, 2.25, 0.0]);
    assert_eq!(parsed.telemetry.rumble_strip_mask, 0x01 | 0x08);
    assert_eq!(parsed.telemetry.surface_rumble, [0.35, 0.0, 0.0, 0.60]);
}

#[test]
fn trigger_haptics_brake_lockup_wheelspin_drivetrain_and_gates() {
    let cfg_full = ActiveConfig::default().with_trigger_haptics(true, 100.0);
    let cfg_half = ActiveConfig::default().with_trigger_haptics(true, 50.0);
    let cfg_off = ActiveConfig::default().with_trigger_haptics(false, 100.0);

    // 1. Front brake lockup triggers LT only, never RT.
    let tm_brake = Telemetry {
        speed_mps: 26.0,
        slip_ratio: [-1.8, -1.6, 0.1, 0.1],
        brake: 0.90,
        accel: 0.0,
        ..Telemetry::default()
    };
    let (lt, rt) =
        TriggerHaptics::compute_triggers(&tm_brake, 0.90, 0.0, Drivetrain::Rwd, &cfg_full);
    assert!(lt > 0.4 && lt <= 1.0, "expected strong LT lockup, got {lt}");
    assert_eq!(rt, 0.0, "brake lockup must not trigger RT");

    // Half strength scales linearly.
    let (lt_half, rt_half) =
        TriggerHaptics::compute_triggers(&tm_brake, 0.90, 0.0, Drivetrain::Rwd, &cfg_half);
    assert!((lt_half - lt * 0.5).abs() < 1e-5);
    assert_eq!(rt_half, 0.0);

    // Disabled yields exact silence.
    assert_eq!(
        TriggerHaptics::compute_triggers(&tm_brake, 0.90, 0.0, Drivetrain::Rwd, &cfg_off),
        (0.0, 0.0)
    );

    // Menu / not alive yields exact silence.
    assert_eq!(
        TriggerHaptics::compute_live(&tm_brake, Drivetrain::Rwd, false, &cfg_full),
        (0.0, 0.0)
    );

    // Stopped car holding brake does NOT false-trigger brake lockup.
    let tm_stopped = Telemetry {
        speed_mps: 0.2,
        ..tm_brake
    };
    assert_eq!(
        TriggerHaptics::compute_triggers(&tm_stopped, 1.0, 0.0, Drivetrain::Rwd, &cfg_full),
        (0.0, 0.0)
    );

    // 2. Rear wheelspin under throttle triggers RT only, never LT.
    let tm_rwd_spin = Telemetry {
        speed_mps: 20.0,
        slip_ratio: [0.05, 0.05, 2.1, 1.9],
        brake: 0.0,
        accel: 0.95,
        ..Telemetry::default()
    };
    let (lt_s, rt_s) =
        TriggerHaptics::compute_triggers(&tm_rwd_spin, 0.0, 0.95, Drivetrain::Rwd, &cfg_full);
    assert_eq!(lt_s, 0.0);
    assert!(
        rt_s > 0.5 && rt_s <= 1.0,
        "expected strong RT wheelspin, got {rt_s}"
    );

    // 3. Drivetrain wheel selection: front-only wheelspin triggers FWD & AWD, NOT RWD!
    let tm_front_spin = Telemetry {
        speed_mps: 18.0,
        slip_ratio: [2.0, 1.8, 0.1, 0.1],
        brake: 0.0,
        accel: 0.85,
        ..Telemetry::default()
    };
    let (_, rear_drive_out) =
        TriggerHaptics::compute_triggers(&tm_front_spin, 0.0, 0.85, Drivetrain::Rwd, &cfg_full);
    let (_, front_drive_out) =
        TriggerHaptics::compute_triggers(&tm_front_spin, 0.0, 0.85, Drivetrain::Fwd, &cfg_full);
    let (_, all_drive_out) =
        TriggerHaptics::compute_triggers(&tm_front_spin, 0.0, 0.85, Drivetrain::Awd, &cfg_full);
    assert_eq!(rear_drive_out, 0.0);
    assert!(front_drive_out > 0.4);
    assert!((all_drive_out - front_drive_out).abs() < 1e-5);

    // 4. Curb / surface rumble accent modulates RT under throttle while moving.
    let tm_curb = Telemetry {
        speed_mps: 24.0,
        slip_ratio: [0.1; 4],
        rumble_strip_mask: 0x05,
        surface_rumble: [0.4, 0.0, 0.4, 0.0],
        accel: 0.50,
        ..Telemetry::default()
    };
    let (lt_c, rt_c) =
        TriggerHaptics::compute_triggers(&tm_curb, 0.0, 0.50, Drivetrain::Rwd, &cfg_full);
    assert_eq!(lt_c, 0.0);
    assert!(
        (0.15..=0.30).contains(&rt_c),
        "expected subtle curb accent, got {rt_c}"
    );

    // 5. NaN inputs never propagate NaN.
    let tm_nan = Telemetry {
        speed_mps: f32::NAN,
        slip_ratio: [f32::NAN; 4],
        surface_rumble: [f32::INFINITY; 4],
        ..Telemetry::default()
    };
    let (lt_n, rt_n) =
        TriggerHaptics::compute_triggers(&tm_nan, f32::NAN, f32::NAN, Drivetrain::Awd, &cfg_full);
    assert_eq!((lt_n, rt_n), (0.0, 0.0));
}

#[test]
fn haptics_u64_pack_unpack_and_integer_shaper_roundtrip() {
    let cmd = HapticsCommand {
        large: 210,
        small: 95,
        left_trigger: 180,
        right_trigger: 245,
        slot: 2,
        flags: HAPTICS_FLAG_RUMBLE_ENABLED
            | HAPTICS_FLAG_TRIGGERS_ENABLED
            | HAPTICS_FLAG_PAD_CONNECTED,
    };
    let packed = pack_haptics(cmd);
    assert_eq!(unpack_haptics(packed), cmd);
    assert!(unpack_haptics(packed).triggers_enabled());
    assert_eq!(
        unpack_haptics(0),
        HapticsCommand {
            slot: 0,
            ..HapticsCommand::ZERO
        }
    );

    // Integer quantization: stiction floor < 8 -> 0, 255 -> 255, 32-level resolution.
    assert_eq!(quantize_motor_u8(0), 0);
    assert_eq!(quantize_motor_u8(7), 0);
    assert_eq!(quantize_motor_u8(8), 8);
    assert_eq!(quantize_motor_u8(255), 255);

    // HapticBackend u8 roundtrips.
    for backend in [
        HapticBackend::None,
        HapticBackend::XInputMainMotors,
        HapticBackend::WgiImpulseTriggers,
        HapticBackend::DualSenseAdaptiveTriggers,
        HapticBackend::XboxHidImpulseTriggers,
        HapticBackend::HidMainMotors,
    ] {
        assert_eq!(HapticBackend::from_u8(backend as u8), backend);
        assert_ne!(backend.label(), "");
    }
    assert!(HapticBackend::WgiImpulseTriggers.supports_triggers());
    assert!(HapticBackend::DualSenseAdaptiveTriggers.supports_triggers());
    assert!(!HapticBackend::XInputMainMotors.supports_triggers());

    // 4-channel HapticsShaper enforces 25 Hz steady cap, 16 ms fast-edge onset, and instant silence.
    let mut shaper = HapticsShaper::new();
    assert!(shaper.update(0, 0, 0, 0, 0).is_none());

    let first = shaper.update(128, 0, 0, 0, 1_000_000);
    assert_eq!(
        first,
        Some(ShapedHaptics {
            left: 128,
            right: 0,
            left_trigger: 0,
            right_trigger: 0,
        })
    );

    // Non-edge modulation inside 40 ms window is suppressed.
    assert!(shaper.update(160, 0, 0, 0, 20_000_000).is_none());

    // Sharp onset on a previously silent trigger (>= 64) passes via the 16 ms fast-edge path!
    let fast_onset = shaper.update(
        160,
        0,
        180,
        0,
        1_000_000 + HAPTICS_FAST_EDGE_INTERVAL_NS + 1_000_000,
    );
    assert!(fast_onset.is_some());
    assert!(fast_onset.unwrap().left_trigger >= 176);

    // Steady-state update passes once >= 40 ms elapsed and delta >= 10.
    let steady = shaper.update(
        224,
        0,
        180,
        0,
        1_000_000 + HAPTICS_FAST_EDGE_INTERVAL_NS + HAPTICS_STEADY_INTERVAL_NS + 2_000_000,
    );
    assert!(steady.is_some());

    // Immediate all-zero stop bypasses every timer window!
    let stop = shaper.update(
        0,
        0,
        0,
        0,
        1_000_000 + HAPTICS_FAST_EDGE_INTERVAL_NS + HAPTICS_STEADY_INTERVAL_NS + 3_000_000,
    );
    assert_eq!(stop, Some(ShapedHaptics::default()));

    // Repeated silence never spams hardware.
    assert!(shaper.update(0, 0, 0, 0, 500_000_000).is_none());
}
