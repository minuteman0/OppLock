use criterion::{Criterion, black_box, criterion_group, criterion_main};

use opplock_core::constants::{
    FORZA_DASH_MIN_BYTES, OFF_ANGULAR_VELOCITY_Y, OFF_BRAKE, OFF_IS_RACE_ON, OFF_SPEED,
    OFF_VELOCITY_X, OFF_VELOCITY_Z, XINPUT_A,
};
use opplock_core::{
    ActiveConfig, ButtonRouter, CarKind, DriftTracker, GameTelemetryState, RawGamepadInput,
    Telemetry, TriggerHaptics, VirtualFfbWheel, normalize_stick_i16, parse_forza_dash,
};

fn sample_packet() -> [u8; FORZA_DASH_MIN_BYTES] {
    let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
    pkt[OFF_IS_RACE_ON..OFF_IS_RACE_ON + 4].copy_from_slice(&1_i32.to_le_bytes());
    pkt[OFF_VELOCITY_X..OFF_VELOCITY_X + 4].copy_from_slice(&(-9.5_f32).to_le_bytes());
    pkt[OFF_VELOCITY_Z..OFF_VELOCITY_Z + 4].copy_from_slice(&22.0_f32.to_le_bytes());
    pkt[OFF_ANGULAR_VELOCITY_Y..OFF_ANGULAR_VELOCITY_Y + 4]
        .copy_from_slice(&0.85_f32.to_le_bytes());
    pkt[OFF_SPEED..OFF_SPEED + 4].copy_from_slice(&24.0_f32.to_le_bytes());
    pkt[OFF_BRAKE] = 40;
    pkt
}

fn bench_core_tick(c: &mut Criterion) {
    let pkt = sample_packet();
    let cfg = ActiveConfig::default();

    c.bench_function("parse_forza_dash", |b| {
        b.iter(|| black_box(parse_forza_dash(black_box(&pkt))));
    });

    c.bench_function("ffb_wheel_update", |b| {
        let mut wheel = VirtualFfbWheel::new();
        let tm = Telemetry {
            speed_mps: 28.0,
            beta: 0.42,
            yaw_rate: 0.9,
            brake: 0.15,
            ..Telemetry::default()
        };
        b.iter(|| {
            black_box(wheel.update(
                black_box(0.25),
                black_box(&tm),
                CarKind::Rwd,
                0.15,
                true,
                black_box(&cfg),
                0.004,
            ))
        });
    });

    c.bench_function("full_core_tick", |b| {
        let mut tm_state = GameTelemetryState::new();
        let mut wheel = VirtualFfbWheel::new();
        let mut drift = DriftTracker::new(0.0);
        let mut router = ButtonRouter::new();
        let mut now_ns = 0_u64;
        let raw = RawGamepadInput {
            buttons: XINPUT_A,
            thumb_lx: 8192,
            ..RawGamepadInput::default()
        };

        b.iter(|| {
            now_ns = now_ns.wrapping_add(4_000_000);
            let parsed = parse_forza_dash(black_box(&pkt)).unwrap();
            let frame = tm_state.on_packet(parsed, now_ns);
            let _drift_snap = drift.update(frame.drift, frame.is_race_on, now_ns);
            let stick_x = normalize_stick_i16(raw.thumb_lx);
            let (steer_x, _diag) = wheel.update(
                stick_x,
                &frame.telemetry,
                CarKind::from_drivetrain(frame.engine.drivetrain),
                f32::from(raw.left_trigger) / 255.0,
                frame.is_alive(now_ns),
                black_box(&cfg),
                0.004,
            );
            let report = router.build_report(raw, steer_x, frame.is_in_menu(now_ns), &cfg, now_ns);
            let triggers = TriggerHaptics::compute_live(
                &frame.telemetry,
                frame.engine.drivetrain,
                frame.is_alive(now_ns),
                &cfg,
            );
            black_box((report, triggers))
        });
    });
}

criterion_group!(benches, bench_core_tick);
criterion_main!(benches);
