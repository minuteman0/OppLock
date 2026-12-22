//! Below-normal-priority I/O Worker thread managing `%APPDATA%\OppLock\settings.json`,
//! `opplock.log`, periodic 30 s drift odometer persistence, and optional CSV debug traces.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use opplock_core::AppConfig;
use opplock_win::{QpcClock, ThreadPriority, set_current_thread_priority};

use crate::channels::{DebugSample, EngineEvent, IoCmd, SharedAtomics};

/// Persisted settings filename inside `%APPDATA%\OppLock\`.
pub const SETTINGS_FILE: &str = "settings.json";
/// Rolling runtime log filename inside `%APPDATA%\OppLock\`.
pub const LOG_FILE: &str = "opplock.log";
/// Periodic odometer persistence interval (30 seconds).
pub const ODOMETER_FLUSH_INTERVAL_NS: u64 = 30_000_000_000;
/// Maximum size of `opplock.log` before rotating to `opplock.log.1` (2 MiB).
pub const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;

const IO_POLL_TIMEOUT: Duration = Duration::from_millis(50);

/// Loads and sanitizes `settings.json` from `state_dir`, falling back to [`AppConfig::default`].
pub fn load_settings(state_dir: &Path) -> AppConfig {
    let path = state_dir.join(SETTINGS_FILE);
    let mut cfg = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AppConfig>(&raw).ok())
        .unwrap_or_default();
    cfg.sanitize();
    cfg
}

/// Atomically persists `cfg` to `state_dir/settings.json` via temporary file + rename.
pub fn save_settings(state_dir: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let path = state_dir.join(SETTINGS_FILE);
    let tmp = state_dir.join("settings.json.tmp");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Startup bundle for the I/O Worker thread.
pub struct IoWorkerConfig {
    pub state_dir: PathBuf,
    pub initial_config: AppConfig,
    pub clock: QpcClock,
    pub shared: Arc<SharedAtomics>,
    pub control_events: rtrb::Consumer<EngineEvent>,
    pub udp_events: rtrb::Consumer<EngineEvent>,
    pub supervisor_events: rtrb::Consumer<EngineEvent>,
    pub cmd_rx: mpsc::Receiver<IoCmd>,
    pub initial_debug_csv: Option<PathBuf>,
}

struct IoState {
    state_dir: PathBuf,
    current_config: AppConfig,
    log_writer: Option<BufWriter<File>>,
    csv_writer: Option<BufWriter<File>>,
    odometer_dirty: bool,
    last_odo_flush_ns: u64,
    last_log_flush_ns: u64,
}

impl IoState {
    fn new(
        state_dir: PathBuf,
        initial_config: AppConfig,
        now_ns: u64,
        initial_debug_csv: Option<&Path>,
    ) -> Self {
        let _ = fs::create_dir_all(&state_dir);
        let log_writer = open_log_writer(&state_dir).ok();
        let csv_writer = initial_debug_csv.and_then(|p| open_csv_writer(p).ok());

        Self {
            state_dir,
            current_config: initial_config,
            log_writer,
            csv_writer,
            odometer_dirty: false,
            last_odo_flush_ns: now_ns,
            last_log_flush_ns: now_ns,
        }
    }

    fn handle_event(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Log {
                ts_ns,
                level,
                message,
            } => {
                if let Some(writer) = &mut self.log_writer {
                    let secs = ts_ns / 1_000_000_000;
                    let ms = (ts_ns % 1_000_000_000) / 1_000_000;
                    let _ = writeln!(
                        writer,
                        "[{secs:06}.{ms:03}] [{}] {}",
                        level.as_str(),
                        message.as_str()
                    );
                }
            }
            EngineEvent::DebugSample(sample) => {
                if let Some(writer) = &mut self.csv_writer {
                    let _ = write_csv_row(writer, &sample);
                }
            }
            EngineEvent::OdometerUpdate { odometer_m } => {
                if odometer_m.is_finite() && odometer_m >= 0.0 {
                    self.current_config.odometer_m = odometer_m;
                    self.odometer_dirty = true;
                }
            }
        }
    }

    fn flush_writers(&mut self) {
        if let Some(w) = &mut self.log_writer {
            let _ = w.flush();
        }
        if let Some(w) = &mut self.csv_writer {
            let _ = w.flush();
        }
    }

    fn flush_odometer_if_dirty(&mut self, now_ns: u64, force: bool) {
        if !self.odometer_dirty {
            return;
        }
        if (force || now_ns.saturating_sub(self.last_odo_flush_ns) >= ODOMETER_FLUSH_INTERVAL_NS)
            && save_settings(&self.state_dir, &self.current_config).is_ok()
        {
            self.odometer_dirty = false;
            self.last_odo_flush_ns = now_ns;
        }
    }
}

fn open_log_writer(state_dir: &Path) -> std::io::Result<BufWriter<File>> {
    fs::create_dir_all(state_dir)?;
    let log_path = state_dir.join(LOG_FILE);
    if let Ok(meta) = fs::metadata(&log_path)
        && meta.len() >= MAX_LOG_FILE_BYTES
    {
        let backup = state_dir.join("opplock.log.1");
        let _ = fs::rename(&log_path, &backup);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    Ok(BufWriter::with_capacity(8192, file))
}

fn open_csv_writer(path: &Path) -> std::io::Result<BufWriter<File>> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let mut writer = BufWriter::with_capacity(16_384, file);
    writeln!(
        writer,
        "ts_ns,raw_stick_x,wheel_theta,wheel_omega,tau_driver,tau_caster,tau_yaw,beta_rad,beta_pred_rad,yaw_rate,speed_kmh,steer_out_i16,telemetry_alive"
    )?;
    writer.flush()?;
    Ok(writer)
}

fn write_csv_row(writer: &mut BufWriter<File>, s: &DebugSample) -> std::io::Result<()> {
    writeln!(
        writer,
        "{},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{:.3},{},{}",
        s.ts_ns,
        s.raw_stick_x,
        s.wheel_theta,
        s.wheel_omega,
        s.tau_driver,
        s.tau_caster,
        s.tau_yaw,
        s.beta_rad,
        s.beta_pred_rad,
        s.yaw_rate,
        s.speed_kmh,
        s.steer_out_i16,
        u8::from(s.telemetry_alive)
    )
}

fn drain_ring(rx: &mut rtrb::Consumer<EngineEvent>, state: &mut IoState) {
    // Bound each drain burst so control commands are never starved.
    for _ in 0..512 {
        match rx.pop() {
            Ok(ev) => state.handle_event(ev),
            Err(_) => break,
        }
    }
}

fn drain_all_remaining(
    control_rx: &mut rtrb::Consumer<EngineEvent>,
    udp_rx: &mut rtrb::Consumer<EngineEvent>,
    sup_rx: &mut rtrb::Consumer<EngineEvent>,
    state: &mut IoState,
) {
    while let Ok(ev) = control_rx.pop() {
        state.handle_event(ev);
    }
    while let Ok(ev) = udp_rx.pop() {
        state.handle_event(ev);
    }
    while let Ok(ev) = sup_rx.pop() {
        state.handle_event(ev);
    }
}

/// Spawns the `THREAD_PRIORITY_BELOW_NORMAL` I/O Worker thread.
pub fn spawn_io_worker(mut cfg: IoWorkerConfig) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("opplock-io".to_string())
        .spawn(move || {
            let _ = set_current_thread_priority(ThreadPriority::BelowNormal);
            let mut state = IoState::new(
                cfg.state_dir,
                cfg.initial_config,
                cfg.clock.now_ns(),
                cfg.initial_debug_csv.as_deref(),
            );

            let mut shutdown_requested = false;
            while cfg.shared.is_running() && !shutdown_requested {
                match cfg.cmd_rx.recv_timeout(IO_POLL_TIMEOUT) {
                    Ok(cmd) => match cmd {
                        IoCmd::SaveConfig(new_cfg) => {
                            let mut sanitized = *new_cfg;
                            sanitized.sanitize();
                            state.current_config = sanitized;
                            if save_settings(&state.state_dir, &state.current_config).is_ok() {
                                state.odometer_dirty = false;
                                state.last_odo_flush_ns = cfg.clock.now_ns();
                            }
                        }
                        IoCmd::Flush => {
                            drain_ring(&mut cfg.control_events, &mut state);
                            drain_ring(&mut cfg.udp_events, &mut state);
                            drain_ring(&mut cfg.supervisor_events, &mut state);
                            state.flush_odometer_if_dirty(cfg.clock.now_ns(), true);
                            state.flush_writers();
                        }
                        IoCmd::Shutdown => {
                            shutdown_requested = true;
                        }
                    },
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        shutdown_requested = true;
                    }
                }

                drain_ring(&mut cfg.control_events, &mut state);
                drain_ring(&mut cfg.udp_events, &mut state);
                drain_ring(&mut cfg.supervisor_events, &mut state);

                let now_ns = cfg.clock.now_ns();
                state.flush_odometer_if_dirty(now_ns, false);

                if now_ns.saturating_sub(state.last_log_flush_ns) >= 1_000_000_000 {
                    state.flush_writers();
                    state.last_log_flush_ns = now_ns;
                }
            }

            drain_all_remaining(
                &mut cfg.control_events,
                &mut cfg.udp_events,
                &mut cfg.supervisor_events,
                &mut state,
            );
            state.flush_odometer_if_dirty(cfg.clock.now_ns(), true);
            state.flush_writers();
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::{LogLevel, SharedAtomics};
    use opplock_core::PacingMode;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("opplock_io_test_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_roundtrip_and_sanitization() {
        let dir = temp_test_dir("settings");
        let mut cfg = AppConfig {
            udp_port: 20778,
            rumble_strength: 65.0,
            auto_car_adjust: false,
            carx_override: true,
            odometer_m: 1234.5,
            ..AppConfig::default()
        };
        cfg.tuning.counter_gain = 90.0;
        cfg.tuning.gyro = 0.8;
        cfg.tuning.steer_curve = 3.0;
        cfg.tuning.reaction = 0.2;
        cfg.tuning.min_speed = 25.0;
        cfg.car_strength.rwd = 48.0;
        cfg.car_last_kind = opplock_core::CarKind::Awd;
        cfg.sanitize();

        save_settings(&dir, &cfg).expect("save settings");
        let loaded = load_settings(&dir);
        assert_eq!(loaded.udp_port, 20778);
        assert!((loaded.rumble_strength - 65.0).abs() < 1e-6);
        assert!(!loaded.auto_car_adjust);
        assert!(loaded.carx_override);
        assert!((loaded.odometer_m - 1234.5).abs() < 1e-6);
        assert!((loaded.tuning.counter_gain - 90.0).abs() < 1e-6);
        assert!((loaded.tuning.gyro - 0.8).abs() < 1e-6);
        assert!((loaded.tuning.steer_curve - 3.0).abs() < 1e-6);
        assert!((loaded.tuning.reaction - 0.2).abs() < 1e-6);
        assert!((loaded.tuning.min_speed - 25.0).abs() < 1e-6);
        assert!((loaded.car_strength.rwd - 48.0).abs() < 1e-6);
        assert_eq!(loaded.car_last_kind, opplock_core::CarKind::Awd);

        // Corrupted file falls back gracefully to default.
        fs::write(dir.join(SETTINGS_FILE), "{not valid json").unwrap();
        let fallback = load_settings(&dir);
        assert_eq!(fallback.udp_port, AppConfig::default().udp_port);
        assert_eq!(fallback.tuning.counter_gain, 0.0);
        assert!(!fallback.auto_car_adjust);
        assert!(fallback.carx_override);

        // Old revamp settings.json migrates recognized fields and resets the tuning
        // names/ranges that changed to the FH5-assist defaults (keeping min_speed).
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{
                "enabled": false,
                "udp_port": 21337,
                "rumble": false,
                "rumble_strength": 40.0,
                "trigger_haptics": true,
                "auto_hide": false,
                "input_backend": "Hid",
                "theme": "Light",
                "language": "en",
                "presets": [{"name": "Balanced", "tuning": {"self_align": 10.0}}],
                "tuning": {
                    "self_align": 66.0,
                    "yaw_damping": 55.0,
                    "steer_expo": 1.7,
                    "driver_grip": 90.0,
                    "min_speed": 22.0,
                    "wheel_weight": 99.0,
                    "lead_time_ms": 120.0
                }
            }"#,
        )
        .unwrap();
        let migrated = load_settings(&dir);
        assert!(!migrated.enabled);
        assert_eq!(migrated.udp_port, 21337);
        assert!(!migrated.rumble);
        assert!((migrated.rumble_strength - 40.0).abs() < 1e-6);
        assert!(!migrated.auto_car_adjust);
        assert!(migrated.carx_override);
        assert_eq!(migrated.car_last_kind, opplock_core::CarKind::Rwd);
        assert_eq!(migrated.car_strength.rwd, 45.0);
        assert!((migrated.tuning.counter_gain - 0.0).abs() < 1e-6);
        assert!((migrated.tuning.gyro - 0.75).abs() < 1e-6);
        assert!((migrated.tuning.steer_curve - 2.0).abs() < 1e-6);
        assert!((migrated.tuning.reaction - 1.0).abs() < 1e-6);
        assert!((migrated.tuning.min_speed - 22.0).abs() < 1e-6);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn io_worker_writes_log_csv_trace_and_flushes_odometer_on_shutdown() {
        let dir = temp_test_dir("worker");
        let csv_path = dir.join("trace.csv");
        let clock = QpcClock::new();
        let shared = Arc::new(SharedAtomics::new(21337, 250, PacingMode::Ultra));

        let (mut ctrl_tx, ctrl_rx) = rtrb::RingBuffer::new(32);
        let (mut udp_tx, udp_rx) = rtrb::RingBuffer::new(32);
        let (mut sup_tx, sup_rx) = rtrb::RingBuffer::new(32);
        let (cmd_tx, cmd_rx) = mpsc::channel();

        let handle = spawn_io_worker(IoWorkerConfig {
            state_dir: dir.clone(),
            initial_config: AppConfig::default(),
            clock,
            shared: Arc::clone(&shared),
            control_events: ctrl_rx,
            udp_events: udp_rx,
            supervisor_events: sup_rx,
            cmd_rx,
            initial_debug_csv: Some(csv_path.clone()),
        })
        .expect("spawn io worker");

        sup_tx
            .push(EngineEvent::log(
                1_500_000_000,
                LogLevel::Info,
                "engine started",
            ))
            .unwrap();
        ctrl_tx
            .push(EngineEvent::DebugSample(DebugSample {
                ts_ns: 2_000_000_000,
                raw_stick_x: 0.25,
                wheel_theta: -0.15,
                speed_kmh: 98.5,
                steer_out_i16: -4915,
                telemetry_alive: true,
                ..DebugSample::default()
            }))
            .unwrap();
        udp_tx
            .push(EngineEvent::OdometerUpdate { odometer_m: 420.25 })
            .unwrap();

        cmd_tx.send(IoCmd::Flush).unwrap();
        cmd_tx.send(IoCmd::Shutdown).unwrap();
        handle.join().expect("join io worker");

        let log_text = fs::read_to_string(dir.join(LOG_FILE)).expect("read opplock.log");
        assert!(log_text.contains("[INFO] engine started"));

        let csv_text = fs::read_to_string(&csv_path).expect("read csv");
        assert!(csv_text.contains("ts_ns,raw_stick_x,wheel_theta"));
        assert!(csv_text.contains("2000000000,0.25000,-0.15000"));

        let saved = load_settings(&dir);
        assert!((saved.odometer_m - 420.25).abs() < 1e-6);

        let _ = fs::remove_dir_all(&dir);
    }
}
