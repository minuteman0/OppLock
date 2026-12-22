//! Zero-allocation 60 Hz Forza Horizon UDP telemetry listener, live port retuner,
//! and deterministic synthetic telemetry generator (`--synthetic` / tests).

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use opplock_core::constants::{
    FORZA_DASH_MIN_BYTES, OFF_ACCEL, OFF_ANGULAR_VELOCITY_Y, OFF_BRAKE, OFF_CAR_CLASS,
    OFF_CAR_ORDINAL, OFF_CAR_PI, OFF_CLUTCH, OFF_CURRENT_ENGINE_RPM, OFF_DRIVETRAIN_TYPE,
    OFF_ENGINE_IDLE_RPM, OFF_ENGINE_MAX_RPM, OFF_GEAR, OFF_HANDBRAKE, OFF_IS_RACE_ON, OFF_SPEED,
    OFF_SURFACE_RUMBLE_FL, OFF_SURFACE_RUMBLE_FR, OFF_SURFACE_RUMBLE_RL, OFF_SURFACE_RUMBLE_RR,
    OFF_TIRE_SLIP_ANGLE_FL, OFF_TIRE_SLIP_ANGLE_FR, OFF_TIRE_SLIP_ANGLE_RL, OFF_TIRE_SLIP_ANGLE_RR,
    OFF_TIRE_SLIP_RATIO_FL, OFF_TIRE_SLIP_RATIO_FR, OFF_TIRE_SLIP_RATIO_RL, OFF_TIRE_SLIP_RATIO_RR,
    OFF_VELOCITY_X, OFF_VELOCITY_Z,
};
use opplock_core::{
    CarCatalog, CarKind, DriftTracker, GameTelemetryState, is_formula_drift_ordinal,
    name_contains_formula_drift, parse_forza_dash,
};
use opplock_win::{QpcClock, ThreadPriority, set_current_thread_priority};

use crate::channels::{
    EngineEvent, FixedStr, LogLevel, SharedAtomics, TelemetrySnapshot, push_event_nonblocking,
};

/// Socket read timeout so the UDP thread notices shutdown/retune signals promptly without spinning.
const UDP_POLL_TIMEOUT: Duration = Duration::from_millis(50);

/// Interval between odometer update notifications pushed to the I/O Worker (5 seconds).
const ODOMETER_NOTIFY_INTERVAL_NS: u64 = 5_000_000_000;

/// Synthetic drift vehicle ordinal used by `--synthetic` telemetry preview.
pub const SYNTHETIC_CAR_ORDINAL: i32 = 441;

/// Loads an optional user-supplied vehicle catalog from `state_dir` (`car_catalog.json` or
/// `car_catalog.csv`). Returns an empty catalog when no user catalog file exists.
pub fn load_car_catalog(state_dir: &Path) -> CarCatalog {
    let json_path = state_dir.join("car_catalog.json");
    if let Ok(raw) = std::fs::read_to_string(&json_path)
        && let Ok(cat) = CarCatalog::from_json(&raw)
    {
        return cat;
    }
    let csv_path = state_dir.join("car_catalog.csv");
    if let Ok(raw) = std::fs::read_to_string(&csv_path) {
        return CarCatalog::from_csv(&raw);
    }
    CarCatalog::new()
}

/// Configuration for the UDP telemetry listener thread.
pub struct UdpWorkerConfig {
    pub bind_ip: IpAddr,
    pub socket: UdpSocket,
    pub catalog: CarCatalog,
    pub initial_odometer_m: f64,
    pub clock: QpcClock,
    pub shared: Arc<SharedAtomics>,
    pub telemetry_tx: triple_buffer::Input<TelemetrySnapshot>,
    pub event_tx: rtrb::Producer<EngineEvent>,
}

/// Binds a Forza telemetry [`UdpSocket`] on `(bind_ip, port)` with our standard read timeout.
pub fn bind_telemetry_socket(bind_ip: IpAddr, port: u16) -> std::io::Result<UdpSocket> {
    let addr = SocketAddr::new(bind_ip, port);
    let socket = UdpSocket::bind(addr)?;
    socket.set_read_timeout(Some(UDP_POLL_TIMEOUT))?;
    Ok(socket)
}

/// Spawns the `THREAD_PRIORITY_ABOVE_NORMAL` UDP telemetry listener thread.
pub fn spawn_udp_thread(cfg: UdpWorkerConfig) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("opplock-udp".to_string())
        .spawn(move || run_udp_loop(cfg))
}

fn run_udp_loop(mut cfg: UdpWorkerConfig) {
    let _ = set_current_thread_priority(ThreadPriority::AboveNormal);

    let catalog = cfg.catalog;
    let mut tm_state = GameTelemetryState::new();
    let mut drift = DriftTracker::new(cfg.initial_odometer_m);
    let mut last_car_ordinal: i32 = i32::MIN;
    let mut car_name: FixedStr<64> = FixedStr::new();
    let mut is_formula_drift = false;
    let mut current_car_kind = CarKind::Unknown;
    let mut rpm_top: f32 = 0.0;
    let mut last_odo_notified = drift.odometer_m();
    let mut last_odo_notify_ns = cfg.clock.now_ns();

    let mut current_port = cfg.socket.local_addr().map_or(0, |a| a.port());
    cfg.shared
        .active_udp_port
        .store(current_port, Ordering::Relaxed);
    cfg.shared
        .desired_udp_port
        .store(current_port, Ordering::Relaxed);

    // Fixed stack receive buffer — zero heap allocations in the steady receive loop.
    let mut recv_buf = [0u8; 2048];

    while cfg.shared.is_running() {
        // Check for live UDP port retune request (cold path).
        let desired_port = cfg.shared.desired_udp_port.load(Ordering::Relaxed);
        if desired_port != current_port && desired_port != 0 {
            let now_ns = cfg.clock.now_ns();
            if let Ok(new_socket) = bind_telemetry_socket(cfg.bind_ip, desired_port) {
                let bound_port = new_socket.local_addr().map_or(desired_port, |a| a.port());
                cfg.socket = new_socket;
                current_port = bound_port;
                cfg.shared
                    .active_udp_port
                    .store(current_port, Ordering::Relaxed);
                cfg.shared
                    .desired_udp_port
                    .store(current_port, Ordering::Relaxed);
                push_event_nonblocking(
                    &mut cfg.event_tx,
                    &cfg.shared,
                    EngineEvent::log(now_ns, LogLevel::Info, "UDP listener retuned"),
                );
            } else {
                // Keep the existing working socket and revert desired port.
                cfg.shared
                    .desired_udp_port
                    .store(current_port, Ordering::Relaxed);
                push_event_nonblocking(
                    &mut cfg.event_tx,
                    &cfg.shared,
                    EngineEvent::log(now_ns, LogLevel::Warn, "UDP port retune failed"),
                );
            }
        }

        // Handle one-shot odometer reset request.
        if cfg
            .shared
            .reset_odometer_flag
            .swap(false, Ordering::Relaxed)
        {
            drift.reset_odometer();
            last_odo_notified = 0.0;
            push_event_nonblocking(
                &mut cfg.event_tx,
                &cfg.shared,
                EngineEvent::OdometerUpdate { odometer_m: 0.0 },
            );
            let snap = TelemetrySnapshot {
                frame: tm_state.latest(),
                drift: drift.snapshot(),
                rpm_top,
                car_name,
                car_kind: current_car_kind,
                udp_port: current_port,
            };
            cfg.telemetry_tx.write(snap);
        }

        match cfg.socket.recv(&mut recv_buf) {
            Ok(n) => {
                if n < FORZA_DASH_MIN_BYTES {
                    continue;
                }
                let Some(parsed) = parse_forza_dash(&recv_buf[..n]) else {
                    continue;
                };

                let now_ns = cfg.clock.now_ns();
                let frame = tm_state.on_packet(parsed, now_ns);
                let drift_snap = drift.update(frame.drift, frame.is_race_on, now_ns);

                // Query CarCatalog ONLY when CarOrdinal changes (cold path, zero steady allocs).
                let ordinal = frame.engine.car_ordinal;
                if ordinal != last_car_ordinal {
                    last_car_ordinal = ordinal;
                    rpm_top = frame.engine.max_rpm;
                    if ordinal > 0 {
                        if let Some(name) = catalog.get(ordinal as u32) {
                            car_name = FixedStr::from_str_trunc(name);
                        } else {
                            car_name = FixedStr::new();
                        }
                    } else {
                        car_name = FixedStr::new();
                    }
                    is_formula_drift = ordinal > 0
                        && (is_formula_drift_ordinal(ordinal)
                            || name_contains_formula_drift(car_name.as_str()));
                }

                rpm_top = rpm_top.max(frame.engine.max_rpm).max(frame.engine.rpm);

                current_car_kind = if frame.engine.car_ordinal == 0 {
                    CarKind::Unknown
                } else if is_formula_drift {
                    CarKind::FormulaDrift
                } else {
                    CarKind::from_drivetrain(frame.engine.drivetrain)
                };

                cfg.shared
                    .current_drivetrain
                    .store(frame.engine.drivetrain as u8, Ordering::Relaxed);
                cfg.shared.udp_packets.fetch_add(1, Ordering::Relaxed);

                cfg.telemetry_tx.write(TelemetrySnapshot {
                    frame,
                    drift: drift_snap,
                    rpm_top,
                    car_name,
                    car_kind: current_car_kind,
                    udp_port: current_port,
                });

                // Periodically notify I/O Worker when drift odometer has advanced.
                if (drift_snap.odometer_m - last_odo_notified).abs() >= 1.0
                    && now_ns.saturating_sub(last_odo_notify_ns) >= ODOMETER_NOTIFY_INTERVAL_NS
                {
                    last_odo_notified = drift_snap.odometer_m;
                    last_odo_notify_ns = now_ns;
                    push_event_nonblocking(
                        &mut cfg.event_tx,
                        &cfg.shared,
                        EngineEvent::OdometerUpdate {
                            odometer_m: drift_snap.odometer_m,
                        },
                    );
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => {
                // Brief sleep avoids spinning if Windows returns an unexpected socket error.
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    // Flush final odometer distance before exit if changed.
    let final_odo = drift.odometer_m();
    if (final_odo - last_odo_notified).abs() >= 0.01 {
        push_event_nonblocking(
            &mut cfg.event_tx,
            &cfg.shared,
            EngineEvent::OdometerUpdate {
                odometer_m: final_odo,
            },
        );
    }
}

#[inline]
fn write_i32_le<const OFF: usize>(buf: &mut [u8; FORZA_DASH_MIN_BYTES], val: i32) {
    buf[OFF..OFF + 4].copy_from_slice(&val.to_le_bytes());
}

#[inline]
fn write_f32_le<const OFF: usize>(buf: &mut [u8; FORZA_DASH_MIN_BYTES], val: f32) {
    buf[OFF..OFF + 4].copy_from_slice(&val.to_le_bytes());
}

/// Populates a deterministic 324-byte Forza Horizon Dash packet simulating a smooth RWD drift
/// sweep at elapsed time `t_secs`. Zero heap allocations.
pub fn build_synthetic_dash_packet(t_secs: f64, buf: &mut [u8; FORZA_DASH_MIN_BYTES]) {
    buf.fill(0);

    // Smooth figure-8 drift cycle: 0.45 rad (~26 deg) peak sideslip oscillating every ~4 seconds.
    let phase = (t_secs * core::f64::consts::TAU * 0.25) as f32;
    let beta = 0.45 * phase.sin();
    let speed_mps = 28.0 + 4.0 * (phase * 0.5).cos(); // ~100 km/h
    let vz = speed_mps * beta.cos();
    let vx = -speed_mps * beta.sin();
    let yaw_rate = 0.90 * phase.cos();
    let slip = beta * 0.85;
    let rpm = 5200.0 + 2100.0 * phase.sin().abs();

    write_i32_le::<OFF_IS_RACE_ON>(buf, 1);
    write_f32_le::<OFF_ENGINE_MAX_RPM>(buf, 8000.0);
    write_f32_le::<OFF_ENGINE_IDLE_RPM>(buf, 950.0);
    write_f32_le::<OFF_CURRENT_ENGINE_RPM>(buf, rpm);
    write_f32_le::<OFF_VELOCITY_X>(buf, vx);
    write_f32_le::<OFF_VELOCITY_Z>(buf, vz);
    write_f32_le::<OFF_ANGULAR_VELOCITY_Y>(buf, yaw_rate);

    write_f32_le::<OFF_TIRE_SLIP_RATIO_FL>(buf, 0.12);
    write_f32_le::<OFF_TIRE_SLIP_RATIO_FR>(buf, 0.12);
    write_f32_le::<OFF_TIRE_SLIP_RATIO_RL>(buf, 1.35 + 0.55 * phase.sin().abs());
    write_f32_le::<OFF_TIRE_SLIP_RATIO_RR>(buf, 1.35 + 0.55 * phase.sin().abs());

    write_f32_le::<OFF_SURFACE_RUMBLE_FL>(buf, 0.05);
    write_f32_le::<OFF_SURFACE_RUMBLE_FR>(buf, 0.05);
    write_f32_le::<OFF_SURFACE_RUMBLE_RL>(buf, 0.08);
    write_f32_le::<OFF_SURFACE_RUMBLE_RR>(buf, 0.08);

    write_f32_le::<OFF_TIRE_SLIP_ANGLE_FL>(buf, slip * 0.7);
    write_f32_le::<OFF_TIRE_SLIP_ANGLE_FR>(buf, slip * 0.7);
    write_f32_le::<OFF_TIRE_SLIP_ANGLE_RL>(buf, slip * 1.1);
    write_f32_le::<OFF_TIRE_SLIP_ANGLE_RR>(buf, slip * 1.1);

    write_i32_le::<OFF_CAR_ORDINAL>(buf, SYNTHETIC_CAR_ORDINAL);
    write_i32_le::<OFF_CAR_CLASS>(buf, 3); // A class
    write_i32_le::<OFF_CAR_PI>(buf, 792);
    write_i32_le::<OFF_DRIVETRAIN_TYPE>(buf, 1); // RWD
    write_f32_le::<OFF_SPEED>(buf, speed_mps);

    buf[OFF_ACCEL] = 215;
    buf[OFF_BRAKE] = 0;
    buf[OFF_CLUTCH] = 0;
    buf[OFF_HANDBRAKE] = 0;
    buf[OFF_GEAR] = 3;
}

/// Spawns a 60 Hz synthetic Forza UDP telemetry sender targeting `127.0.0.1:<active_udp_port>`.
///
/// Automatically follows live UDP port retuning via `shared.active_udp_port`.
pub fn spawn_synthetic_sender(
    shared: Arc<SharedAtomics>,
    clock: QpcClock,
) -> std::io::Result<JoinHandle<()>> {
    let socket = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    thread::Builder::new()
        .name("opplock-synth-udp".to_string())
        .spawn(move || {
            let start_ns = clock.now_ns();
            let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
            while shared.is_running() {
                let port = shared.active_udp_port.load(Ordering::Relaxed);
                if port != 0 {
                    let t_secs = (clock.now_ns().saturating_sub(start_ns) as f64) * 1e-9;
                    build_synthetic_dash_packet(t_secs, &mut pkt);
                    let dst = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
                    let _ = socket.send_to(&pkt, dst);
                }
                thread::sleep(Duration::from_micros(16_667));
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use opplock_core::{CarKind, Drivetrain, PacingMode};

    #[test]
    fn synthetic_packet_parses_cleanly_with_known_car_and_rwd() {
        let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
        build_synthetic_dash_packet(1.0, &mut pkt);
        let parsed = parse_forza_dash(&pkt).expect("valid dash packet");
        assert!(parsed.is_race_on);
        assert_eq!(parsed.engine.car_ordinal, SYNTHETIC_CAR_ORDINAL);
        assert_eq!(parsed.engine.drivetrain, Drivetrain::Rwd);
        assert!(parsed.telemetry.speed_mps > 20.0);
        assert!(parsed.telemetry.beta.abs() > 0.3);
    }

    #[test]
    fn udp_listener_receives_packets_tracks_car_and_retunes_live() {
        let clock = QpcClock::new();
        let bind_ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let sock = bind_telemetry_socket(bind_ip, 0).expect("bind ephemeral udp port");
        let port1 = sock.local_addr().unwrap().port();

        // Reserve a second free port to test live retuning.
        let probe_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port2 = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let shared = Arc::new(SharedAtomics::new(port1, 250, PacingMode::Ultra));
        let (tm_tx, mut tm_rx) = triple_buffer::triple_buffer(&TelemetrySnapshot::default());
        let (ev_tx, mut ev_rx) = rtrb::RingBuffer::new(64);

        let mut catalog = CarCatalog::new();
        catalog.insert(SYNTHETIC_CAR_ORDINAL as u32, "Synthetic Drift Vehicle");

        let handle = spawn_udp_thread(UdpWorkerConfig {
            bind_ip,
            socket: sock,
            catalog,
            initial_odometer_m: 100.0,
            clock,
            shared: Arc::clone(&shared),
            telemetry_tx: tm_tx,
            event_tx: ev_tx,
        })
        .expect("spawn udp");

        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut pkt = [0u8; FORZA_DASH_MIN_BYTES];
        build_synthetic_dash_packet(1.0, &mut pkt);
        sender.send_to(&pkt, (Ipv4Addr::LOCALHOST, port1)).unwrap();

        // Wait up to 500 ms for packet receipt.
        let mut received = false;
        for _ in 0..50 {
            if shared.udp_packets.load(Ordering::Relaxed) >= 1 {
                received = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(received, "expected UDP listener to receive packet on port1");

        let snap = *tm_rx.read();
        assert_eq!(snap.frame.engine.car_ordinal, SYNTHETIC_CAR_ORDINAL);
        assert_eq!(snap.car_name.as_str(), "Synthetic Drift Vehicle");
        assert_eq!(snap.car_kind, CarKind::Rwd);
        assert!(snap.rpm_top >= 8000.0);
        assert_eq!(snap.udp_port, port1);

        // Live retune to port2.
        shared.desired_udp_port.store(port2, Ordering::Relaxed);
        let mut retuned = false;
        for _ in 0..50 {
            if shared.active_udp_port.load(Ordering::Relaxed) == port2 {
                retuned = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(retuned, "expected UDP listener to retune to port2");

        build_synthetic_dash_packet(1.5, &mut pkt);
        sender.send_to(&pkt, (Ipv4Addr::LOCALHOST, port2)).unwrap();

        let mut received_on_2 = false;
        for _ in 0..50 {
            if shared.udp_packets.load(Ordering::Relaxed) >= 2 {
                received_on_2 = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            received_on_2,
            "expected UDP listener to receive packet on retuned port2"
        );
        assert_eq!(tm_rx.read().udp_port, port2);

        shared.stop();
        handle.join().expect("join udp thread");

        // Verify retune info event was emitted.
        let mut saw_retune_log = false;
        while let Ok(ev) = ev_rx.pop() {
            if matches!(
                ev,
                EngineEvent::Log {
                    level: LogLevel::Info,
                    ..
                }
            ) {
                saw_retune_log = true;
            }
        }
        assert!(saw_retune_log);
    }
}
