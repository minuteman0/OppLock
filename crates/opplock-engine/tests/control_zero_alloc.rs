//! Enforces the zero-allocation hot-path invariant across 10,000 full `ControlRuntime` ticks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use opplock_core::constants::{FORZA_DASH_MIN_BYTES, XINPUT_A};
use opplock_core::{
    ActiveConfig, DriftTracker, GameTelemetryState, PacingMode, RawGamepadInput, parse_forza_dash,
};
use opplock_engine::{
    CONTROL_CMD_RING_CAP, ControlRuntime, ControlRuntimeInit, EVENT_RING_CAP, FixedStr,
    SharedAtomics, TelemetrySnapshot, UiSnapshot, build_synthetic_dash_packet,
};
use opplock_win::{PadSource, QpcClock, TickTiming, pack_rumble};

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
fn ten_thousand_control_runtime_ticks_perform_zero_heap_allocations() {
    let clock = QpcClock::new();
    let shared = Arc::new(SharedAtomics::new(21337, 250, PacingMode::Ultra));

    let (mut tm_tx, tm_rx) = triple_buffer::triple_buffer(&TelemetrySnapshot::default());
    let (mut cfg_tx, cfg_rx) = triple_buffer::triple_buffer(&ActiveConfig::default());
    let (ui_tx, mut ui_rx) = triple_buffer::triple_buffer(&UiSnapshot::default());
    let (_cmd_tx, cmd_rx) = rtrb::RingBuffer::new(CONTROL_CMD_RING_CAP);
    let (ev_tx, mut ev_rx) = rtrb::RingBuffer::new(EVENT_RING_CAP);

    let mut rt = ControlRuntime::new(ControlRuntimeInit {
        pad_source: PadSource::None,
        virtual_pad: None,
        telemetry_rx: tm_rx,
        config_rx: cfg_rx,
        ui_tx,
        cmd_rx,
        event_tx: ev_tx,
        shared: Arc::clone(&shared),
        initial_hz: 250,
        initial_pacing: PacingMode::Ultra,
        is_admin: false,
        debug_csv: true,
    });

    let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
    let mut tm_state = GameTelemetryState::new();
    let mut drift = DriftTracker::new(0.0);
    let car_name = FixedStr::from_str_trunc("2000 Nissan Silvia Spec-R");
    let cfg = ActiveConfig::default();

    let mut sink: i32 = 0;

    // Reset allocation counter right before the 10,000-tick hot loop.
    ALLOC_COUNT.store(0, Ordering::SeqCst);

    for tick in 0_u64..10_000 {
        let now_ns = tick * 4_000_000;

        // Simulate 60 Hz UDP telemetry updates every ~4 ticks.
        if tick % 4 == 0 {
            build_synthetic_dash_packet((now_ns as f64) * 1e-9, &mut pkt);
            let parsed = parse_forza_dash(&pkt).unwrap();
            let frame = tm_state.on_packet(parsed, now_ns);
            let drift_snap = drift.update(frame.drift, frame.is_race_on, now_ns);
            tm_tx.write(TelemetrySnapshot {
                frame,
                drift: drift_snap,
                rpm_top: 8000.0,
                car_name,
                car_kind: opplock_core::CarKind::Rwd,
                udp_port: 21337,
            });
        }

        // Periodically publish live ActiveConfig and game rumble.
        if tick % 64 == 0 {
            cfg_tx.write(cfg);
            shared
                .game_rumble
                .store(pack_rumble(180, 90), Ordering::Relaxed);
        }

        let raw = RawGamepadInput {
            buttons: if tick % 200 < 40 { XINPUT_A } else { 0 },
            thumb_lx: ((tick % 500) as i16 - 250) * 60,
            ..RawGamepadInput::default()
        };

        let timing = TickTiming {
            now_ns,
            deadline_ns: now_ns,
            jitter_ns: 12_000,
            dropped_ticks: 0,
        };
        let report = rt.step_tick(clock, timing, None, Some(raw));

        // Drain debug CSV event ring so it stays non-full without allocating.
        while ev_rx.pop().is_ok() {}

        if tick % 4 == 0 {
            let snap = *ui_rx.read();
            sink = sink.wrapping_add(i32::from(snap.steer_out_i16));
        }

        sink = sink.wrapping_add(i32::from(report.thumb_lx));
    }

    let allocations = ALLOC_COUNT.load(Ordering::SeqCst);
    std::hint::black_box(sink);
    assert_eq!(
        allocations, 0,
        "expected 0 heap allocations across 10,000 ControlRuntime ticks, observed {allocations}"
    );
    assert_eq!(shared.tick_count.load(Ordering::Relaxed), 10_000);
    assert_eq!(rt.compute_hist().count(), 10_000);
}
