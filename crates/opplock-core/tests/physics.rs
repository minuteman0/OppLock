use core::mem::{align_of, size_of};

use opplock_core::constants::{
    BUTTON_GLITCH_FILTER_NS, DRIFT_GRACE_NS, FORZA_DASH_MIN_BYTES, GAME_DZ_FIXED_FRAC,
    HAPTICS_FAST_EDGE_INTERVAL_NS, HAPTICS_STEADY_INTERVAL_NS, OFF_ACCEL, OFF_ANGULAR_VELOCITY_Y,
    OFF_BRAKE, OFF_CAR_CLASS, OFF_CAR_ORDINAL, OFF_CAR_PI, OFF_CLUTCH, OFF_CURRENT_ENGINE_RPM,
    OFF_DRIVETRAIN_TYPE, OFF_ENGINE_IDLE_RPM, OFF_ENGINE_MAX_RPM, OFF_GEAR, OFF_HANDBRAKE,
    OFF_IS_RACE_ON, OFF_SPEED, OFF_SURFACE_RUMBLE_FL, OFF_SURFACE_RUMBLE_FR, OFF_SURFACE_RUMBLE_RL,
    OFF_SURFACE_RUMBLE_RR, OFF_TIRE_SLIP_ANGLE_FL, OFF_TIRE_SLIP_ANGLE_FR, OFF_TIRE_SLIP_ANGLE_RL,
    OFF_TIRE_SLIP_ANGLE_RR, OFF_TIRE_SLIP_RATIO_FL, OFF_TIRE_SLIP_RATIO_FR, OFF_TIRE_SLIP_RATIO_RL,
    OFF_TIRE_SLIP_RATIO_RR, OFF_VELOCITY_X, OFF_VELOCITY_Z, OFF_WHEEL_ON_RUMBLE_STRIP_FL,
    OFF_WHEEL_ON_RUMBLE_STRIP_FR, OFF_WHEEL_ON_RUMBLE_STRIP_RL, OFF_WHEEL_ON_RUMBLE_STRIP_RR,
    TELEMETRY_STALE_NS, XINPUT_A, XINPUT_B, XINPUT_LB, XINPUT_RB, XINPUT_X,
};
use opplock_core::{
    ActiveConfig, AppConfig, ButtonRouter, CarCatalog, CarKind, CarStrength, DriftInput,
    DriftTracker, Drivetrain, FfbTelemetry, FfbTuning, GameTelemetryState, GamepadReport,
    HAPTICS_FLAG_PAD_CONNECTED, HAPTICS_FLAG_RUMBLE_ENABLED, HAPTICS_FLAG_TRIGGERS_ENABLED,
    HapticBackend, HapticsCommand, HapticsShaper, PacingMode, PresetConfig, RawGamepadInput,
    ShapedHaptics, SharedPadPolicy, Telemetry, TriggerHaptics, VirtualFfbWheel,
    apply_game_deadzone, class_name, drivetrain_name, gain_from_shown, is_formula_drift_ordinal,
    name_contains_formula_drift, normalize_stick_i16, pack_haptics, parse_forza_dash,
    quantize_motor_u8, shown_from_gain, snap_control_hz, steer_to_i16, unpack_haptics,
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

fn baseline_tuning() -> FfbTuning {
    FfbTuning {
        counter_gain: 54.0,
        gyro: 0.375,
        steer_curve: 2.0,
        reaction: 0.5,
        min_speed: 10.0,
    }
}

fn baseline_active() -> ActiveConfig {
    ActiveConfig::from_tuning(
        baseline_tuning(),
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    )
}

fn run_assist(
    wheel: &mut VirtualFfbWheel,
    cfg: &ActiveConfig,
    stick: f32,
    tm: &Telemetry,
    car_kind: CarKind,
    brake: f32,
    ticks: usize,
) -> (f32, FfbTelemetry) {
    let dt = 1.0 / 250.0;
    let mut last = (0.0, FfbTelemetry::default());
    for _ in 0..ticks {
        last = wheel.update(stick, tm, car_kind, brake, true, cfg, dt);
    }
    last
}

#[test]
fn assist_bypass_straight_line_and_nan_resilience() {
    let cfg = ActiveConfig::default();
    let mut wheel = VirtualFfbWheel::new();
    let tm = Telemetry {
        speed_mps: 30.0,
        beta: 0.0,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };

    // Telemetry not alive -> exact bypass.
    let (out, diag) = wheel.update(0.42, &tm, CarKind::Rwd, 0.0, false, &cfg, 0.004);
    assert!((out - 0.42).abs() < 1e-6);
    assert_eq!(diag.omega, 0.0);

    // Straight-line grip: stick passes through 1:1 (curve only applies during a slide).
    let (out, diag) = run_assist(&mut wheel, &cfg, 0.6, &tm, CarKind::Rwd, 0.0, 50);
    assert!((out - 0.6).abs() < 1e-4, "straight-line output was {out}");
    assert_eq!(diag.tau_caster, 0.0);
    assert_eq!(diag.tau_yaw, 0.0);

    // Disabled -> exact bypass.
    let mut disabled = cfg;
    disabled.enabled = false;
    let (out, _) = wheel.update(-0.77, &tm, CarKind::Rwd, 0.0, true, &disabled, 0.004);
    assert!((out + 0.77).abs() < 1e-6);

    // NaN resilience when enabled.
    let bad_tm = Telemetry {
        speed_mps: f32::NAN,
        beta: f32::INFINITY,
        yaw_rate: f32::NEG_INFINITY,
        ..Telemetry::default()
    };
    let (out, diag) = wheel.update(
        f32::NAN,
        &bad_tm,
        CarKind::Rwd,
        f32::NAN,
        true,
        &cfg,
        f32::NAN,
    );
    assert!(out.is_finite() && out == 0.0);
    assert!(diag.theta.is_finite() && diag.omega.is_finite());
}

#[test]
fn assist_countersteers_in_slide_and_scales_with_gain_and_brake() {
    let tm_slide = Telemetry {
        speed_mps: 30.0,
        beta: 0.30,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };

    // Hands-off slide: automatic countersteer points opposite the sideslip.
    let cfg_default = baseline_active();
    let mut wheel = VirtualFfbWheel::new();
    let (out, diag) = run_assist(
        &mut wheel,
        &cfg_default,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    assert!(
        out < -0.1,
        "expected negative countersteer for positive beta, got {out}"
    );
    assert!(diag.tau_caster < 0.0);
    assert!(diag.beta_pred > 0.0);

    // Higher counter_gain produces a stronger countersteer.
    let cfg_high = ActiveConfig::from_tuning(
        FfbTuning {
            counter_gain: 120.0,
            ..baseline_tuning()
        },
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    let mut wheel_high = VirtualFfbWheel::new();
    let (out_high, _diag_high) = run_assist(
        &mut wheel_high,
        &cfg_high,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    assert!(
        out_high.abs() > out.abs() * 1.2,
        "higher gain should countersteer harder: default={out}, high={out_high}"
    );

    // Zero gain and zero gyro -> no automatic correction.
    let cfg_zero = ActiveConfig::from_tuning(
        FfbTuning {
            counter_gain: 0.0,
            gyro: 0.0,
            ..baseline_tuning()
        },
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    let mut wheel_zero = VirtualFfbWheel::new();
    let (out_zero, _) = run_assist(
        &mut wheel_zero,
        &cfg_zero,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    assert!(
        out_zero.abs() < 1e-3,
        "zero gains should be neutral: {out_zero}"
    );

    // Physical brake suppresses countersteer by BRAKE_SUPPRESS (0.5).
    let mut wheel_no_brake = VirtualFfbWheel::new();
    let (_, diag_no_brake) = run_assist(
        &mut wheel_no_brake,
        &cfg_high,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        100,
    );
    let mut wheel_brake = VirtualFfbWheel::new();
    let (_, diag_brake) = run_assist(
        &mut wheel_brake,
        &cfg_high,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.8,
        100,
    );
    assert!(
        diag_brake.tau_caster.abs() < diag_no_brake.tau_caster.abs() * 0.8,
        "brake should reduce countersteer: no_brake={}, brake={}",
        diag_no_brake.tau_caster,
        diag_brake.tau_caster
    );
}

#[test]
fn assist_speed_gate_uses_fh5_assist_ramp_and_min_speed() {
    let cfg = baseline_active(); // min_speed = 10 km/h
    let mut wheel = VirtualFfbWheel::new();

    // 18 km/h with min_speed 10 and 25 km/h ramp -> gate 0.32.
    let tm_low = Telemetry {
        speed_mps: 5.0,
        beta: 0.30,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let (_, diag_low) = run_assist(&mut wheel, &cfg, 0.0, &tm_low, CarKind::Rwd, 0.0, 100);
    assert!((diag_low.speed_gate - 0.32).abs() < 1e-4);

    // Above 35 km/h the gate is fully open.
    let tm_fast = Telemetry {
        speed_mps: 30.0,
        ..tm_low
    };
    let (_, diag_fast) = run_assist(&mut wheel, &cfg, 0.0, &tm_fast, CarKind::Rwd, 0.0, 100);
    assert!((diag_fast.speed_gate - 1.0).abs() < 1e-6);

    // Below min_speed the gate is zero and no countersteer is applied.
    let tm_stopped = Telemetry {
        speed_mps: 0.0,
        ..tm_low
    };
    let mut wheel_stopped = VirtualFfbWheel::new();
    let (out_stopped, diag_stopped) = run_assist(
        &mut wheel_stopped,
        &cfg,
        0.0,
        &tm_stopped,
        CarKind::Rwd,
        0.0,
        100,
    );
    assert_eq!(diag_stopped.speed_gate, 0.0);
    assert!(out_stopped.abs() < 1e-6);
}

#[test]
fn assist_curve_and_reaction_act_only_mid_slide() {
    let tm_slide = Telemetry {
        speed_mps: 30.0,
        beta: 0.30,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let tm_straight = Telemetry {
        speed_mps: 30.0,
        beta: 0.0,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };

    // Curve 4.0 with no countersteer/gyro: stick 0.5 becomes ~0.5^4 mid-slide, 0.5 in grip.
    let cfg_curve = ActiveConfig::from_tuning(
        FfbTuning {
            counter_gain: 0.0,
            gyro: 0.0,
            steer_curve: 4.0,
            reaction: 1.0,
            min_speed: 0.0,
        },
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    let mut wheel_slide = VirtualFfbWheel::new();
    let (out_slide, _) = run_assist(
        &mut wheel_slide,
        &cfg_curve,
        0.5,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    let mut wheel_straight = VirtualFfbWheel::new();
    let (out_straight, _) = run_assist(
        &mut wheel_straight,
        &cfg_curve,
        0.5,
        &tm_straight,
        CarKind::Rwd,
        0.0,
        400,
    );
    assert!(
        out_slide.abs() < 0.15,
        "mid-slide curve should reduce stick: {out_slide}"
    );
    assert!(
        (out_straight - 0.5).abs() < 1e-4,
        "straight line must stay linear: {out_straight}"
    );

    // Reaction 100% passes corrections faster than reaction 0% mid-slide.
    let base = FfbTuning {
        counter_gain: 0.0,
        gyro: 0.0,
        steer_curve: 1.0,
        reaction: 0.0,
        min_speed: 0.0,
    };
    let cfg_slow = ActiveConfig::from_tuning(
        base,
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    let cfg_fast = ActiveConfig::from_tuning(
        FfbTuning {
            reaction: 1.0,
            ..base
        },
        true,
        true,
        100.0,
        SharedPadPolicy::SteerOnly,
        0,
        false,
    );
    let mut wheel_slow = VirtualFfbWheel::new();
    let mut wheel_fast = VirtualFfbWheel::new();
    // Build the slide envelope hands-off first.
    run_assist(
        &mut wheel_slow,
        &cfg_slow,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    run_assist(
        &mut wheel_fast,
        &cfg_fast,
        0.0,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    // Then step the stick and compare 20 ticks (80 ms).
    let (out_slow, _) = run_assist(
        &mut wheel_slow,
        &cfg_slow,
        0.8,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        20,
    );
    let (out_fast, _) = run_assist(
        &mut wheel_fast,
        &cfg_fast,
        0.8,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        20,
    );
    assert!(
        out_fast > out_slow * 2.0,
        "faster reaction should pass input quicker: fast={out_fast}, slow={out_slow}"
    );
}

#[test]
fn assist_carx_override_takes_over_in_slide() {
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
    let cfg_off = baseline_active();
    let cfg_on = baseline_active().with_assist_modes(false, true);

    // Stick held INTO the slide (+0.85) while countersteer wants negative.
    let mut wheel_off = VirtualFfbWheel::new();
    let mut wheel_on = VirtualFfbWheel::new();
    let (out_off, _) = run_assist(
        &mut wheel_off,
        &cfg_off,
        0.85,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    let (out_on, _) = run_assist(
        &mut wheel_on,
        &cfg_on,
        0.85,
        &tm_slide,
        CarKind::Rwd,
        0.0,
        400,
    );
    assert!(
        out_off > 0.3,
        "ordinary assist yields to opposing stick: {out_off}"
    );
    assert!(
        out_on < -0.1,
        "sovereign countersteer must take over in a slide: {out_on}"
    );

    // Outside a slide both modes behave identically.
    let mut wheel_off_s = VirtualFfbWheel::new();
    let mut wheel_on_s = VirtualFfbWheel::new();
    let (out_off_s, _) = run_assist(
        &mut wheel_off_s,
        &cfg_off,
        0.6,
        &tm_straight,
        CarKind::Rwd,
        0.0,
        100,
    );
    let (out_on_s, _) = run_assist(
        &mut wheel_on_s,
        &cfg_on,
        0.6,
        &tm_straight,
        CarKind::Rwd,
        0.0,
        100,
    );
    assert!((out_off_s - out_on_s).abs() < 1e-4);
    assert!((out_off_s - 0.6).abs() < 1e-4);
}

#[test]
fn assist_auto_car_adjust_uses_kind_strength_and_awd_adaptation() {
    let tm_slide = Telemetry {
        speed_mps: 30.0,
        beta: 0.25,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let cfg_auto = ActiveConfig::default().with_assist_modes(true, false);
    let cfg_off = baseline_active().with_assist_modes(false, false);

    let counter_for = |cfg: &ActiveConfig, kind: CarKind, tm: &Telemetry| -> f32 {
        let mut wheel = VirtualFfbWheel::new();
        let (_, diag) = run_assist(&mut wheel, cfg, 0.0, tm, kind, 0.0, 300);
        diag.tau_caster.abs()
    };

    let rwd = counter_for(&cfg_auto, CarKind::Rwd, &tm_slide);
    let fwd = counter_for(&cfg_auto, CarKind::Fwd, &tm_slide);
    let awd = counter_for(&cfg_auto, CarKind::Awd, &tm_slide);
    let fd = counter_for(&cfg_auto, CarKind::FormulaDrift, &tm_slide);
    assert!(rwd > fwd, "RWD (45) should exceed FWD (40): {rwd} vs {fwd}");
    assert!(fwd > fd, "FWD (40) should exceed FD (30): {fwd} vs {fd}");
    assert!(
        (awd - fwd).abs() < fwd * 0.35,
        "AWD (40) should be close to FWD at this angle: awd={awd}, fwd={fwd}"
    );

    // AWD angle adaptation: shallow angle uses the 0.75 floor, deep angle full strength.
    let tm_shallow = Telemetry {
        speed_mps: 30.0,
        beta: 0.08,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let tm_deep = Telemetry {
        speed_mps: 30.0,
        beta: 0.70,
        yaw_rate: 0.0,
        ..Telemetry::default()
    };
    let mut wheel_shallow = VirtualFfbWheel::new();
    let (_, diag_shallow) = run_assist(
        &mut wheel_shallow,
        &cfg_auto,
        0.0,
        &tm_shallow,
        CarKind::Awd,
        0.0,
        500,
    );
    let mut wheel_deep = VirtualFfbWheel::new();
    let (_, diag_deep) = run_assist(
        &mut wheel_deep,
        &cfg_auto,
        0.0,
        &tm_deep,
        CarKind::Awd,
        0.0,
        500,
    );
    assert!(
        diag_deep.tau_caster.abs() > diag_shallow.tau_caster.abs(),
        "AWD deep angle should use more strength: deep={}, shallow={}",
        diag_deep.tau_caster,
        diag_shallow.tau_caster
    );

    // Custom per-kind strength (within ±5) changes the effective gain.
    let strengths = CarStrength {
        rwd: 50.0,
        ..CarStrength::default()
    };
    let cfg_custom = cfg_auto.with_car_strengths(strengths);
    let rwd_custom = counter_for(&cfg_custom, CarKind::Rwd, &tm_slide);
    assert!(rwd_custom > rwd, "RWD 50 should exceed default RWD 45");

    // Unknown car kind keeps the last known kind's strength (memory).
    let mut wheel_memory = VirtualFfbWheel::new();
    run_assist(
        &mut wheel_memory,
        &cfg_auto,
        0.0,
        &tm_slide,
        CarKind::Fwd,
        0.0,
        300,
    );
    let (_, diag_unknown) = run_assist(
        &mut wheel_memory,
        &cfg_auto,
        0.0,
        &tm_slide,
        CarKind::Unknown,
        0.0,
        50,
    );
    assert!(
        (diag_unknown.tau_caster.abs() - fwd).abs() < fwd * 0.2,
        "Unknown kind should remember FWD strength: unknown={}, fwd={fwd}",
        diag_unknown.tau_caster.abs()
    );

    // With Auto car adjust off, per-kind strengths are ignored and global gain is used.
    let off_rwd = counter_for(&cfg_off, CarKind::Rwd, &tm_slide);
    let off_fd = counter_for(&cfg_off, CarKind::FormulaDrift, &tm_slide);
    assert!((off_rwd - off_fd).abs() < 1e-5);
}

#[test]
fn assist_output_stays_finite_across_rates_and_extreme_inputs() {
    let cfg = ActiveConfig::default();
    let rates = [60u16, 125, 250, 500];
    for &hz in &rates {
        let mut wheel = VirtualFfbWheel::new();
        let dt = 1.0 / f32::from(hz);
        let steps = hz as usize * 2;
        for step in 0..steps {
            let t = (step as f32) * dt;
            let tm = Telemetry {
                speed_mps: 30.0,
                beta: 0.5 * (t * 1.7).sin(),
                yaw_rate: 1.2 * (t * 2.1).cos(),
                ..Telemetry::default()
            };
            let stick = 0.7 * (t * 2.5).sin();
            let (out, diag) = wheel.update(stick, &tm, CarKind::Rwd, 0.2, true, &cfg, dt);
            assert!(out.is_finite() && (-1.0..=1.0).contains(&out));
            assert!(diag.beta_pred.is_finite() && diag.tau_caster.is_finite());
        }
    }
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

    // Stick normalization & FH5-assist Forza inner deadzone compensation.
    assert_eq!(normalize_stick_i16(0), 0.0);
    assert_eq!(normalize_stick_i16(900), 0.0); // within 3% STICK_DZ
    assert!((normalize_stick_i16(32767) - 1.0).abs() < 1e-6);
    assert!((normalize_stick_i16(-32768) + 1.0).abs() < 1e-6);

    assert_eq!(apply_game_deadzone(0.0, 0.25), 0.0);
    assert!((apply_game_deadzone(0.002, 0.25) - (0.25 + 0.75 * 0.002)).abs() < 1e-6);
    assert!((apply_game_deadzone(0.5, 0.25) - 0.625).abs() < 1e-6);
    assert!((apply_game_deadzone(-0.5, 0.25) + 0.625).abs() < 1e-6);
    assert_eq!(apply_game_deadzone(1e-5, 0.25), 1e-5);
    assert_eq!(steer_to_i16(1.0, 0.25), 32767);
    assert_eq!(steer_to_i16(-1.0, 0.25), -32767);
}

#[test]
fn config_layout_sanitization_modes_and_catalog() {
    // ActiveConfig must occupy exactly one 64-byte cache line.
    assert_eq!(size_of::<ActiveConfig>(), 64);
    assert_eq!(align_of::<ActiveConfig>(), 64);

    // Defaults match the user-requested configuration.
    let def = AppConfig::default();
    assert_eq!(def.udp_port, 20777);
    assert_eq!(def.tuning.counter_gain, 0.0);
    assert_eq!(def.tuning.gyro, 0.75);
    assert_eq!(def.tuning.steer_curve, 2.0);
    assert_eq!(def.tuning.reaction, 1.0);
    assert_eq!(def.tuning.min_speed, 0.0);
    assert!(!def.auto_car_adjust);
    assert!(def.carx_override);
    assert_eq!(def.car_last_kind, CarKind::Rwd);
    assert_eq!(def.car_strength.rwd, 45.0);
    assert_eq!(def.car_strength.fwd, 40.0);
    assert_eq!(def.car_strength.awd, 40.0);
    assert_eq!(def.car_strength.fd, 30.0);
    assert_eq!(gain_from_shown(45.0), 54.0);
    assert_eq!(shown_from_gain(54.0), 45.0);
    assert_eq!(gain_from_shown(30.0), 36.0);

    // Sanitization repairs NaN, out-of-range values, and per-kind strength windows.
    let mut cfg = AppConfig {
        udp_port: 80,
        rumble_strength: f32::NAN,
        odometer_m: -50.0,
        auto_car_adjust: false,
        carx_override: true,
        car_last_kind: CarKind::Unknown,
        tuning: FfbTuning {
            counter_gain: 500.0,
            gyro: -1.0,
            steer_curve: f32::INFINITY,
            reaction: 5.0,
            min_speed: 500.0,
        },
        car_strength: CarStrength {
            fwd: 100.0,
            rwd: -5.0,
            awd: 100.0,
            fd: 0.0,
        },
        ..AppConfig::default()
    };
    cfg.sanitize();
    assert_eq!(cfg.udp_port, 1024);
    assert_eq!(cfg.rumble_strength, 100.0);
    assert_eq!(cfg.odometer_m, 0.0);
    assert_eq!(cfg.car_last_kind, CarKind::Rwd);
    assert_eq!(cfg.tuning.counter_gain, 120.0);
    assert_eq!(cfg.tuning.gyro, 0.0);
    assert_eq!(cfg.tuning.steer_curve, 2.0);
    assert_eq!(cfg.tuning.reaction, 1.0);
    assert_eq!(cfg.tuning.min_speed, 100.0);
    assert_eq!(cfg.car_strength.fwd, 45.0);
    assert_eq!(cfg.car_strength.rwd, 40.0);
    assert_eq!(cfg.car_strength.awd, 45.0);
    assert_eq!(cfg.car_strength.fd, 25.0);

    // Fixed infrastructure defaults compile into ActiveConfig.
    let active = cfg.to_active_config(true);
    assert!(active.physical_pad_cloaked);
    assert!(!active.auto_car_adjust());
    assert!(active.carx_override());
    assert!(!active.trigger_haptics_enabled);
    assert_eq!(active.trigger_haptics_scale, 0.0);
    assert_eq!(active.shared_pad_policy, SharedPadPolicy::SteerOnly);
    assert_eq!(active.passthrough_mask, 0);
    assert_eq!(active.game_dz_frac, GAME_DZ_FIXED_FRAC);
    assert_eq!(active.car_rwd, 40.0);
    assert_eq!(active.car_fwd, 45.0);
    assert_eq!(active.car_awd, 45.0);
    assert_eq!(active.car_fd, 25.0);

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

    // CarKind mapping and Formula Drift detection.
    assert_eq!(CarKind::from_drivetrain(Drivetrain::Rwd), CarKind::Rwd);
    assert_eq!(CarKind::from_drivetrain(Drivetrain::Fwd), CarKind::Fwd);
    assert_eq!(CarKind::from_drivetrain(Drivetrain::Awd), CarKind::Awd);
    assert_eq!(
        CarKind::from_drivetrain(Drivetrain::Unknown),
        CarKind::Unknown
    );
    assert!(name_contains_formula_drift("Formula Drift Supra"));
    assert!(name_contains_formula_drift("2000 FORMULA DRIFT BMW"));
    assert!(!name_contains_formula_drift("Nissan Silvia"));
    assert!(is_formula_drift_ordinal(2996));
    assert!(!is_formula_drift_ordinal(441));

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
fn preset_config_captures_visible_settings_and_roundtrips_json() {
    // Default preset mirrors the program's main-screen defaults.
    let default_preset = PresetConfig::default();
    assert!(default_preset.enabled);
    assert!(!default_preset.auto_car_adjust);
    assert!(default_preset.carx_override);
    assert_eq!(default_preset.tuning, FfbTuning::default());
    assert_eq!(default_preset.car_strength, CarStrength::default());
    assert_eq!(default_preset.car_last_kind, CarKind::Rwd);

    // Build a config with visible changes plus infrastructure settings that presets must not touch.
    let mut cfg = AppConfig {
        enabled: false,
        udp_port: 20778,
        rumble: false,
        rumble_strength: 35.0,
        auto_car_adjust: true,
        carx_override: false,
        odometer_m: 1234.5,
        ..AppConfig::default()
    };
    cfg.tuning = FfbTuning {
        counter_gain: 90.0,
        gyro: 0.8,
        steer_curve: 3.0,
        reaction: 0.2,
        min_speed: 25.0,
    };
    cfg.car_strength.rwd = 48.0;
    cfg.car_last_kind = CarKind::FormulaDrift;
    cfg.sanitize();

    let preset = PresetConfig::from_config(&cfg);
    let json = preset.to_json_pretty().expect("serialize preset");
    assert!(json.contains("\"auto_car_adjust\": true"));
    assert!(json.contains("\"carx_override\": false"));
    assert!(!json.contains("udp_port"));
    assert!(!json.contains("rumble"));
    assert!(!json.contains("odometer"));
    let decoded = PresetConfig::from_json(&json).expect("deserialize preset");
    assert_eq!(decoded, preset);

    // Applying the preset restores all main-screen settings but preserves infrastructure.
    let mut target = AppConfig::default();
    preset.apply_to(&mut target);
    assert!(!target.enabled);
    assert!(target.auto_car_adjust);
    assert!(!target.carx_override);
    assert_eq!(target.tuning, cfg.tuning);
    assert_eq!(target.car_strength, cfg.car_strength);
    assert_eq!(target.car_last_kind, CarKind::FormulaDrift);
    assert_eq!(target.udp_port, 20777);
    assert!(target.rumble);
    assert_eq!(target.rumble_strength, 100.0);
    assert_eq!(target.odometer_m, 0.0);

    // Partial/invalid JSON is repaired and missing fields fall back to preset defaults.
    let partial = PresetConfig::from_json(
        r#"{
            "auto_car_adjust": true,
            "tuning": {
                "counter_gain": 999.0,
                "gyro": -5.0,
                "steer_curve": 10.0,
                "reaction": 5.0,
                "min_speed": 999.0
            }
        }"#,
    )
    .expect("partial preset");
    assert!(partial.enabled);
    assert!(partial.auto_car_adjust);
    assert!(partial.carx_override);
    assert_eq!(partial.tuning.counter_gain, 120.0);
    assert_eq!(partial.tuning.gyro, 0.0);
    assert_eq!(partial.tuning.steer_curve, 4.0);
    assert_eq!(partial.tuning.reaction, 1.0);
    assert_eq!(partial.tuning.min_speed, 100.0);
    assert!(PresetConfig::from_json("{not json").is_err());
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
