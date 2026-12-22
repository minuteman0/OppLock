//! Real-time 250 Hz pacing/jitter verification and live `Hz` / `PacingMode` switching tests.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use opplock_core::{AppConfig, PacingMode};
use opplock_engine::{EngineHandle, EngineOptions};

/// Serializes the timing-sensitive tests so two engines never contend for CPU in parallel.
static TIMING_TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_timing_test() -> std::sync::MutexGuard<'static, ()> {
    TIMING_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn temp_state_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("opplock_engine_test_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn synthetic_250hz_ultra_pacing_meets_zero_drops_and_sub_500us_p999() {
    let _guard = lock_timing_test();
    let dir = temp_state_dir("pacing_250hz");
    let cfg = AppConfig::default();

    let mut engine = EngineHandle::start(EngineOptions {
        config: cfg,
        state_dir: Some(dir.clone()),
        dry_run: true,
        synthetic: true,
        udp_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        udp_port_override: Some(0),
        debug_csv_path: None,
        auto_heal: false,
        control_hz: None,
        pacing_mode: None,
    })
    .expect("start engine");

    // Warm up briefly so thread priorities and synthetic UDP stream stabilize, then reset histograms.
    thread::sleep(Duration::from_millis(250));
    engine.reset_histograms().expect("reset histograms");
    thread::sleep(Duration::from_millis(1500));

    let snap = engine.snapshot();
    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        snap.tick_count >= 300,
        "expected >= 300 ticks at 250 Hz, got {}",
        snap.tick_count
    );
    assert_eq!(
        snap.dropped_ticks, 0,
        "expected 0 dropped ticks at 250 Hz Ultra, got {}",
        snap.dropped_ticks
    );
    assert!(
        snap.udp_packets >= 50,
        "expected >= 50 synthetic UDP packets, got {}",
        snap.udp_packets
    );
    assert!(
        snap.telemetry_alive,
        "expected synthetic telemetry to be alive"
    );
    assert!(
        snap.car_name.as_str().contains("Synthetic"),
        "expected synthetic car name to resolve, got {:?}",
        snap.car_name.as_str()
    );

    let p999_ns = snap.jitter_hist.p999_ns();
    assert!(
        p999_ns < 500_000,
        "expected p99.9 pacing jitter < 500 us in Ultra mode, got {} us (max={} us, samples={})",
        p999_ns / 1_000,
        snap.jitter_hist.max_ns() / 1_000,
        snap.jitter_hist.count(),
    );
}

#[test]
fn live_hz_and_pacing_mode_switching_without_restart() {
    let _guard = lock_timing_test();
    let dir = temp_state_dir("live_switch");
    let mut cfg = AppConfig::default();

    let mut engine = EngineHandle::start(EngineOptions {
        config: cfg.clone(),
        state_dir: Some(dir.clone()),
        dry_run: true,
        synthetic: true,
        udp_bind_ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        udp_port_override: Some(0),
        debug_csv_path: None,
        auto_heal: false,
        control_hz: None,
        pacing_mode: None,
    })
    .expect("start engine");

    let wait_for = |eng: &mut EngineHandle, hz: u16, mode: PacingMode| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            let s = eng.snapshot();
            if s.target_hz == hz && s.pacing_mode == mode {
                return s;
            }
            thread::sleep(Duration::from_millis(10));
        }
        eng.snapshot()
    };

    let s0 = wait_for(&mut engine, 250, PacingMode::Ultra);
    assert_eq!(s0.target_hz, 250);
    assert_eq!(s0.pacing_mode, PacingMode::Ultra);

    engine
        .set_loop_timing(500, PacingMode::Balanced)
        .expect("switch to 500/Balanced");
    let s1 = wait_for(&mut engine, 500, PacingMode::Balanced);
    assert_eq!(s1.target_hz, 500);
    assert_eq!(s1.pacing_mode, PacingMode::Balanced);

    engine
        .set_loop_timing(125, PacingMode::Eco)
        .expect("switch to 125/Eco");
    let s2 = wait_for(&mut engine, 125, PacingMode::Eco);
    assert_eq!(s2.target_hz, 125);
    assert_eq!(s2.pacing_mode, PacingMode::Eco);

    // Also verify apply_config updates enabled state cleanly without disturbing loop timing.
    cfg.enabled = false;
    engine.apply_config(cfg).expect("apply_config");
    let deadline = Instant::now() + Duration::from_secs(2);
    let s3 = loop {
        let s = engine.snapshot();
        if !s.enabled || Instant::now() >= deadline {
            break s;
        }
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(s3.target_hz, 125);
    assert_eq!(s3.pacing_mode, PacingMode::Eco);
    assert!(!s3.enabled);

    engine.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
