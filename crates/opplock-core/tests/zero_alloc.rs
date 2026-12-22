//! Enforces the zero-allocation hot-path invariant across 10,000 full core ticks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use opplock_core::constants::{
    FORZA_DASH_MIN_BYTES, OFF_ACCEL, OFF_ANGULAR_VELOCITY_Y, OFF_BRAKE, OFF_IS_RACE_ON, OFF_SPEED,
    OFF_TIRE_SLIP_RATIO_FL, OFF_TIRE_SLIP_RATIO_RL, OFF_VELOCITY_X, OFF_VELOCITY_Z, XINPUT_A,
};
use opplock_core::{
    ActiveConfig, ButtonRouter, CarKind, DriftTracker, GameTelemetryState, HapticsCommand,
    HapticsShaper, RawGamepadInput, TriggerHaptics, VirtualFfbWheel, normalize_stick_i16,
    pack_haptics, parse_forza_dash, unpack_haptics,
};

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        // SAFETY: Delegates directly to the system allocator with identical layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Delegates directly to the system allocator with identical pointer & layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn ten_thousand_core_ticks_perform_zero_heap_allocations() {
    let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
    pkt[OFF_IS_RACE_ON..OFF_IS_RACE_ON + 4].copy_from_slice(&1_i32.to_le_bytes());
    pkt[OFF_VELOCITY_X..OFF_VELOCITY_X + 4].copy_from_slice(&(-9.5_f32).to_le_bytes());
    pkt[OFF_VELOCITY_Z..OFF_VELOCITY_Z + 4].copy_from_slice(&22.0_f32.to_le_bytes());
    pkt[OFF_ANGULAR_VELOCITY_Y..OFF_ANGULAR_VELOCITY_Y + 4]
        .copy_from_slice(&0.85_f32.to_le_bytes());
    pkt[OFF_SPEED..OFF_SPEED + 4].copy_from_slice(&24.0_f32.to_le_bytes());
    pkt[OFF_TIRE_SLIP_RATIO_FL..OFF_TIRE_SLIP_RATIO_FL + 4]
        .copy_from_slice(&(-1.5_f32).to_le_bytes());
    pkt[OFF_TIRE_SLIP_RATIO_RL..OFF_TIRE_SLIP_RATIO_RL + 4].copy_from_slice(&1.8_f32.to_le_bytes());
    pkt[OFF_ACCEL] = 200;
    pkt[OFF_BRAKE] = 40;

    let cfg = ActiveConfig::default();
    let mut tm_state = GameTelemetryState::new();
    let mut wheel = VirtualFfbWheel::new();
    let mut drift = DriftTracker::new(0.0);
    let mut router = ButtonRouter::new();
    let mut haptics_shaper = HapticsShaper::new();

    let mut sink: i32 = 0;

    // Reset allocation counter right before the 10,000-tick hot loop.
    ALLOC_COUNT.store(0, Ordering::SeqCst);

    for tick in 0_u64..10_000 {
        let now_ns = tick * 4_000_000;
        let parsed = parse_forza_dash(&pkt).unwrap();
        let frame = tm_state.on_packet(parsed, now_ns);
        let drift_snap = drift.update(frame.drift, frame.is_race_on, now_ns);

        let raw = RawGamepadInput {
            buttons: if tick % 200 < 50 { XINPUT_A } else { 0 },
            thumb_lx: ((tick % 500) as i16 - 250) * 60,
            ..RawGamepadInput::default()
        };
        let stick_x = normalize_stick_i16(raw.thumb_lx);

        let (steer_x, _diag) = wheel.update(
            stick_x,
            &frame.telemetry,
            CarKind::from_drivetrain(frame.engine.drivetrain),
            f32::from(raw.left_trigger) / 255.0,
            frame.is_alive(now_ns),
            &cfg,
            0.004,
        );
        let report = router.build_report(raw, steer_x, frame.is_in_menu(now_ns), &cfg, now_ns);
        let (lt, rt) = TriggerHaptics::compute_live(
            &frame.telemetry,
            frame.engine.drivetrain,
            frame.is_alive(now_ns),
            &cfg,
        );
        let lt_u8 = (lt * 255.0) as u8;
        let rt_u8 = (rt * 255.0) as u8;
        let packed = pack_haptics(HapticsCommand {
            large: 100,
            small: 50,
            left_trigger: lt_u8,
            right_trigger: rt_u8,
            slot: 0,
            flags: 0x07,
        });
        let unpacked = unpack_haptics(packed);
        let _shaped = haptics_shaper.update(100, 50, lt_u8, rt_u8, now_ns);

        sink = sink
            .wrapping_add(i32::from(report.thumb_lx))
            .wrapping_add(i32::from(unpacked.right_trigger))
            .wrapping_add(i32::from(drift_snap.active));
    }

    let allocations = ALLOC_COUNT.load(Ordering::SeqCst);
    std::hint::black_box(sink);
    assert_eq!(
        allocations, 0,
        "expected 0 heap allocations across 10,000 core ticks, observed {allocations}"
    );
}
