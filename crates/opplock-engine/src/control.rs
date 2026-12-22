//! Real-time 60-500 Hz Control thread (`THREAD_PRIORITY_HIGHEST`).
//!
//! Strictly zero heap allocations, zero Mutexes, zero disk I/O, and zero subprocesses
//! inside the per-tick hot loop.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};

use opplock_core::{
    ActiveConfig, ButtonRouter, GamepadReport, HAPTICS_FLAG_PAD_CONNECTED,
    HAPTICS_FLAG_RUMBLE_ENABLED, HAPTICS_FLAG_TRIGGERS_ENABLED, HAPTICS_SLOT_NONE, HapticsCommand,
    PacingMode, RawGamepadInput, TriggerHaptics, VirtualFfbWheel, normalize_stick_i16,
    pack_haptics, snap_control_hz,
};
use opplock_win::{
    HighResPacer, PadSource, QpcClock, ThreadPriority, TickTiming, VirtualXboxPad,
    set_current_thread_priority, unpack_rumble,
};

use crate::channels::{
    ControlCommand, DebugSample, EngineEvent, LatencyHistogram, SharedAtomics, SupervisorStatus,
    TelemetrySnapshot, UiSnapshot, push_event_nonblocking,
};

/// Minimum interval between `UiSnapshot` publishes (~60 Hz = 16.67 ms).
const UI_PUBLISH_INTERVAL_NS: u64 = 16_666_667;

/// Complete state owned exclusively by the real-time Control thread.
///
/// Exposed publicly so zero-allocation tests can exercise the exact per-tick pipeline directly.
pub struct ControlRuntime {
    pad_source: PadSource,
    virtual_pad: Option<VirtualXboxPad>,
    wheel: VirtualFfbWheel,
    router: ButtonRouter,
    telemetry_rx: triple_buffer::Output<TelemetrySnapshot>,
    config_rx: triple_buffer::Output<ActiveConfig>,
    config_override: Option<ActiveConfig>,
    ui_tx: triple_buffer::Input<UiSnapshot>,
    cmd_rx: rtrb::Consumer<ControlCommand>,
    event_tx: rtrb::Producer<EngineEvent>,
    shared: Arc<SharedAtomics>,
    supervisor_status: SupervisorStatus,
    compute_hist: LatencyHistogram,
    jitter_hist: LatencyHistogram,
    target_hz: u16,
    pacing_mode: PacingMode,
    actual_hz: f32,
    prev_tick_ns: u64,
    last_ui_publish_ns: u64,
    has_prev_tick: bool,
    has_published_ui: bool,
    debug_csv: bool,
}

/// Startup bundle for [`ControlRuntime`] and the Control thread.
pub struct ControlRuntimeInit {
    pub pad_source: PadSource,
    pub virtual_pad: Option<VirtualXboxPad>,
    pub telemetry_rx: triple_buffer::Output<TelemetrySnapshot>,
    pub config_rx: triple_buffer::Output<ActiveConfig>,
    pub ui_tx: triple_buffer::Input<UiSnapshot>,
    pub cmd_rx: rtrb::Consumer<ControlCommand>,
    pub event_tx: rtrb::Producer<EngineEvent>,
    pub shared: Arc<SharedAtomics>,
    pub initial_hz: u16,
    pub initial_pacing: PacingMode,
    pub is_admin: bool,
    pub debug_csv: bool,
}

impl ControlRuntime {
    /// Initializes a new [`ControlRuntime`] with all zero-alloc stateful engines ready.
    pub fn new(init: ControlRuntimeInit) -> Self {
        let target_hz = snap_control_hz(init.initial_hz);
        let mut supervisor_status = SupervisorStatus {
            is_admin: init.is_admin,
            pad_slot: init.pad_source.xinput_slot(),
            pad_backend: init.pad_source.backend(),
            ..SupervisorStatus::default()
        };
        let mut virtual_pad = init.virtual_pad;
        if let Some(vp) = &mut virtual_pad {
            supervisor_status.vigem_slot = vp.user_index();
        }

        Self {
            pad_source: init.pad_source,
            virtual_pad,
            wheel: VirtualFfbWheel::new(),
            router: ButtonRouter::new(),
            telemetry_rx: init.telemetry_rx,
            config_rx: init.config_rx,
            config_override: None,
            ui_tx: init.ui_tx,
            cmd_rx: init.cmd_rx,
            event_tx: init.event_tx,
            shared: init.shared,
            supervisor_status,
            compute_hist: LatencyHistogram::new(),
            jitter_hist: LatencyHistogram::new(),
            target_hz,
            pacing_mode: init.initial_pacing,
            actual_hz: f32::from(target_hz),
            prev_tick_ns: 0,
            last_ui_publish_ns: 0,
            has_prev_tick: false,
            has_published_ui: false,
            debug_csv: init.debug_csv,
        }
    }

    /// Reference to the compute latency histogram.
    #[inline]
    pub const fn compute_hist(&self) -> &LatencyHistogram {
        &self.compute_hist
    }

    /// Reference to the frame-pacing jitter histogram.
    #[inline]
    pub const fn jitter_hist(&self) -> &LatencyHistogram {
        &self.jitter_hist
    }

    /// Executes one complete real-time control tick.
    ///
    /// Strictly **zero heap allocations** and **zero locks** on the steady path.
    #[inline]
    pub fn step_tick(
        &mut self,
        clock: QpcClock,
        timing: TickTiming,
        mut pacer: Option<&mut HighResPacer>,
        raw_override: Option<RawGamepadInput>,
    ) -> GamepadReport {
        let compute_start_ns = clock.now_ns();
        let mut force_ui_publish = false;

        // 1. Drain lock-free Supervisor -> Control commands (zero iterations when idle).
        while let Ok(cmd) = self.cmd_rx.pop() {
            match cmd {
                ControlCommand::SwapPad(new_pad) => {
                    self.pad_source = new_pad;
                    self.router.reset();
                    self.shared
                        .hid_pad_disconnected
                        .store(false, Ordering::Relaxed);
                    self.supervisor_status.pad_slot = self.pad_source.xinput_slot();
                    self.supervisor_status.pad_backend = self.pad_source.backend();
                    force_ui_publish = true;
                }
                ControlCommand::SetLoopTiming { hz, pacing_mode } => {
                    let snapped = snap_control_hz(hz);
                    self.target_hz = snapped;
                    self.pacing_mode = pacing_mode;
                    self.shared.target_hz.store(snapped, Ordering::Relaxed);
                    self.shared
                        .pacing_mode
                        .store(pacing_mode as u8, Ordering::Relaxed);
                    if let Some(p) = pacer.as_deref_mut() {
                        p.set_hz(snapped);
                        p.set_pacing_mode(pacing_mode);
                    }
                    force_ui_publish = true;
                }
                ControlCommand::SetConfigOverride(ov) => {
                    self.config_override = ov;
                }
                ControlCommand::SetVirtualPad(mut vp) => {
                    self.supervisor_status.vigem_slot =
                        vp.as_mut().and_then(VirtualXboxPad::user_index);
                    self.virtual_pad = vp;
                    force_ui_publish = true;
                }
                ControlCommand::UpdateSupervisorStatus(st) => {
                    self.supervisor_status = st;
                    force_ui_publish = true;
                }
                ControlCommand::SetDebugCsv(enabled) => {
                    self.debug_csv = enabled;
                }
                ControlCommand::ResetFfb => {
                    self.wheel.reset();
                    self.router.reset();
                }
                ControlCommand::ResetHistograms => {
                    self.compute_hist.reset();
                    self.jitter_hist.reset();
                    force_ui_publish = true;
                }
            }
        }

        // 2. Wait-free reads of latest telemetry & hot ActiveConfig.
        let tm_snap = *self.telemetry_rx.read();
        let mut cfg = self
            .config_override
            .unwrap_or_else(|| *self.config_rx.read());
        cfg.physical_pad_cloaked = self.shared.physical_pad_cloaked.load(Ordering::Relaxed);

        // 3. Step duration & smoothed actual Hz.
        let dt_s = if self.has_prev_tick {
            let dt_ns = timing.now_ns.saturating_sub(self.prev_tick_ns);
            if dt_ns > 0 {
                let inst_hz = 1_000_000_000.0 / (dt_ns as f32);
                self.actual_hz = self.actual_hz * 0.95 + inst_hz * 0.05;
            }
            ((dt_ns as f64) * 1e-9) as f32
        } else {
            1.0 / f32::from(self.target_hz.max(1))
        };
        self.prev_tick_ns = timing.now_ns;
        self.has_prev_tick = true;

        // 4. Poll physical gamepad (or test override) using native transport disconnect detection.
        let polled = raw_override.or_else(|| self.pad_source.poll());
        let (raw_input, pad_connected) = if let Some(raw) = polled {
            (raw, true)
        } else {
            if self.pad_source.is_hid_disconnected() {
                self.shared
                    .hid_pad_disconnected
                    .store(true, Ordering::Relaxed);
            }
            (RawGamepadInput::default(), false)
        };

        // 5. Telemetry liveness & Virtual FFB Wheel physics step.
        let raw_stick_x = normalize_stick_i16(raw_input.thumb_lx);
        let telemetry_receiving = tm_snap.frame.is_receiving(timing.now_ns);
        let telemetry_alive = tm_snap.frame.is_alive(timing.now_ns);
        let in_menu = tm_snap.frame.is_in_menu(timing.now_ns);

        let (steer_x, ffb_diag) = self.wheel.update(
            raw_stick_x,
            &tm_snap.frame.telemetry,
            telemetry_alive,
            &cfg,
            dt_s,
        );

        // 6. Glitch-filtered button routing, menu neutrality, and C1-smooth deadzone compensation.
        let report = self
            .router
            .build_report(raw_input, steer_x, in_menu, &cfg, timing.now_ns);

        // 7. Submit report to virtual Xbox 360 controller (zero allocations).
        if let Some(vpad) = &mut self.virtual_pad {
            let _ = vpad.update(&report);
        }

        // 8. Scale game rumble + synthesize telemetry trigger haptics and publish lock-free
        //    to the Rumble thread via a single AtomicU64.
        let (game_large, game_small) =
            unpack_rumble(self.shared.game_rumble.load(Ordering::Relaxed));
        let (pad_left, pad_right) = if cfg.rumble_enabled && cfg.rumble_scale > 0.0 && pad_connected
        {
            let l = (f32::from(game_large) * cfg.rumble_scale)
                .round()
                .clamp(0.0, 255.0) as u8;
            let r = (f32::from(game_small) * cfg.rumble_scale)
                .round()
                .clamp(0.0, 255.0) as u8;
            (l, r)
        } else {
            (0, 0)
        };

        let triggers_live = telemetry_alive && !in_menu && pad_connected;
        let (left_trig_norm, right_trig_norm) = TriggerHaptics::compute_live(
            &tm_snap.frame.telemetry,
            tm_snap.frame.engine.drivetrain,
            triggers_live,
            &cfg,
        );
        let pad_left_trig = (left_trig_norm * 255.0).round().clamp(0.0, 255.0) as u8;
        let pad_right_trig = (right_trig_norm * 255.0).round().clamp(0.0, 255.0) as u8;

        let slot_byte = self
            .pad_source
            .xinput_slot()
            .map_or(HAPTICS_SLOT_NONE, |s| s as u8);
        let mut haptics_flags = 0u8;
        if cfg.rumble_enabled {
            haptics_flags |= HAPTICS_FLAG_RUMBLE_ENABLED;
        }
        if cfg.trigger_haptics_enabled {
            haptics_flags |= HAPTICS_FLAG_TRIGGERS_ENABLED;
        }
        if pad_connected {
            haptics_flags |= HAPTICS_FLAG_PAD_CONNECTED;
        }

        self.shared.pad_rumble.store(
            pack_haptics(HapticsCommand {
                large: pad_left,
                small: pad_right,
                left_trigger: pad_left_trig,
                right_trigger: pad_right_trig,
                slot: slot_byte,
                flags: haptics_flags,
            }),
            Ordering::Relaxed,
        );

        // 9. Update timing histograms & atomic counters.
        let compute_ns = clock.now_ns().saturating_sub(compute_start_ns);
        self.compute_hist.record(compute_ns);
        self.jitter_hist.record(timing.jitter_ns);

        let tick_count = self.shared.tick_count.fetch_add(1, Ordering::Relaxed) + 1;
        let dropped_ticks = if timing.dropped_ticks > 0 {
            self.shared
                .dropped_ticks
                .fetch_add(u64::from(timing.dropped_ticks), Ordering::Relaxed)
                + u64::from(timing.dropped_ticks)
        } else {
            self.shared.dropped_ticks.load(Ordering::Relaxed)
        };

        // 10. Optional CSV debug trace sample (lock-free, non-blocking, zero alloc).
        if self.debug_csv {
            push_event_nonblocking(
                &mut self.event_tx,
                &self.shared,
                EngineEvent::DebugSample(DebugSample {
                    ts_ns: timing.now_ns,
                    raw_stick_x,
                    wheel_theta: ffb_diag.theta,
                    wheel_omega: ffb_diag.omega,
                    tau_driver: ffb_diag.tau_driver,
                    tau_caster: ffb_diag.tau_caster,
                    tau_yaw: ffb_diag.tau_yaw,
                    beta_rad: tm_snap.frame.telemetry.beta,
                    beta_pred_rad: ffb_diag.beta_pred,
                    yaw_rate: tm_snap.frame.telemetry.yaw_rate,
                    speed_kmh: tm_snap.frame.telemetry.speed_mps * 3.6,
                    steer_out_i16: report.thumb_lx,
                    telemetry_alive,
                }),
            );
        }

        // 11. Decimated ~60 Hz UiSnapshot publish (wait-free TripleBuffer).
        if !self.has_published_ui
            || force_ui_publish
            || timing.now_ns.saturating_sub(self.last_ui_publish_ns) >= UI_PUBLISH_INTERVAL_NS
        {
            self.last_ui_publish_ns = timing.now_ns;
            self.has_published_ui = true;

            let udp_port = if tm_snap.udp_port != 0 {
                tm_snap.udp_port
            } else {
                self.shared.active_udp_port.load(Ordering::Relaxed)
            };

            let snap = UiSnapshot {
                tick_count,
                dropped_ticks,
                dropped_events: self.shared.dropped_events.load(Ordering::Relaxed),
                udp_packets: self.shared.udp_packets.load(Ordering::Relaxed),
                drift: tm_snap.drift,
                compute_hist: self.compute_hist,
                jitter_hist: self.jitter_hist,
                actual_hz: self.actual_hz,
                raw_stick_x,
                wheel_theta: ffb_diag.theta,
                wheel_omega: ffb_diag.omega,
                tau_driver: ffb_diag.tau_driver,
                tau_caster: ffb_diag.tau_caster,
                tau_yaw: ffb_diag.tau_yaw,
                beta_pred: ffb_diag.beta_pred,
                speed_gate: ffb_diag.speed_gate,
                speed_kmh: tm_snap.frame.telemetry.speed_mps * 3.6,
                rpm: tm_snap.frame.engine.rpm,
                rpm_top: tm_snap.rpm_top,
                accel: tm_snap.frame.telemetry.accel,
                brake: tm_snap.frame.telemetry.brake,
                handbrake: tm_snap.frame.telemetry.handbrake,
                car_ordinal: tm_snap.frame.engine.car_ordinal,
                car_class: tm_snap.frame.engine.car_class,
                car_pi: tm_snap.frame.engine.car_pi,
                pad_slot: self.pad_source.xinput_slot(),
                vigem_slot: self.supervisor_status.vigem_slot,
                target_hz: self.target_hz,
                udp_port,
                steer_out_i16: report.thumb_lx,
                buttons_out: report.buttons,
                last_heal_cycled: self.supervisor_status.last_heal_cycled,
                last_heal_failed: self.supervisor_status.last_heal_failed,
                car_name: tm_snap.car_name,
                pacing_mode: self.pacing_mode,
                drivetrain: tm_snap.frame.engine.drivetrain,
                pad_backend: self.pad_source.backend(),
                game_title: self.supervisor_status.game_title,
                gear: tm_snap.frame.engine.gear,
                game_rumble_large: game_large,
                game_rumble_small: game_small,
                pad_rumble_left: pad_left,
                pad_rumble_right: pad_right,
                pad_trigger_left: pad_left_trig,
                pad_trigger_right: pad_right_trig,
                haptic_backend: self.shared.haptic_backend(),
                is_admin: self.supervisor_status.is_admin,
                enabled: cfg.enabled,
                physical_pad_cloaked: cfg.physical_pad_cloaked,
                hidhide_available: self.supervisor_status.hidhide_available,
                hidhide_active: self.supervisor_status.hidhide_active,
                vigem_connected: self.virtual_pad.is_some(),
                cloak_applied_after_game: self.supervisor_status.cloak_applied_after_game,
                game_running: self.supervisor_status.game_running,
                telemetry_receiving,
                telemetry_alive,
                in_menu,
                pad_connected,
                heal_in_progress: self.supervisor_status.heal_in_progress,
            };
            self.ui_tx.write(snap);
        }

        report
    }

    /// Cleanly neutralizes the virtual controller and stops rumble before exiting.
    pub fn shutdown_cleanup(&mut self) {
        self.shared.pad_rumble.store(0, Ordering::Relaxed);
        if let Some(vpad) = &mut self.virtual_pad {
            let _ = vpad.reset_neutral();
        }
    }
}

/// Spawns the `THREAD_PRIORITY_HIGHEST` real-time Control loop thread.
pub fn spawn_control_thread(
    mut runtime: ControlRuntime,
    mut pacer: HighResPacer,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("opplock-control".to_string())
        .spawn(move || {
            let _ = set_current_thread_priority(ThreadPriority::Highest);
            let clock = pacer.clock();
            pacer.reset();

            while runtime.shared.is_running() {
                let timing = pacer.wait_next();
                let _ = runtime.step_tick(clock, timing, Some(&mut pacer), None);
            }

            runtime.shutdown_cleanup();
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use opplock_core::{ActiveConfig, Drivetrain, FfbTuning, SharedPadPolicy, unpack_haptics};
    use opplock_win::pack_rumble;

    #[test]
    fn control_runtime_scales_rumble_and_switches_loop_timing() {
        let clock = QpcClock::new();
        let shared = Arc::new(SharedAtomics::new(21337, 250, PacingMode::Ultra));
        let (mut tm_tx, tm_rx) = triple_buffer::triple_buffer(&TelemetrySnapshot::default());
        let cfg_half_rumble = ActiveConfig::from_tuning(
            FfbTuning::default(),
            true,
            true,
            50.0,
            SharedPadPolicy::SteerOnly,
            0,
            false,
        );
        let (_cfg_tx, cfg_rx) = triple_buffer::triple_buffer(&cfg_half_rumble);
        let (ui_tx, mut ui_rx) = triple_buffer::triple_buffer(&UiSnapshot::default());
        let (mut cmd_tx, cmd_rx) = rtrb::RingBuffer::new(16);
        let (ev_tx, _ev_rx) = rtrb::RingBuffer::new(64);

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
            debug_csv: false,
        });

        shared
            .game_rumble
            .store(pack_rumble(200, 100), Ordering::Relaxed);
        let mut tm = TelemetrySnapshot::default();
        tm.frame.has_received = true;
        tm.frame.has_raced = true;
        tm.frame.rx_time_ns = 10_000_000;
        tm.frame.race_time_ns = 10_000_000;
        tm.frame.telemetry.speed_mps = 25.0;
        tm.frame.telemetry.beta = 0.35;
        tm_tx.write(tm);

        let mut pacer = HighResPacer::new(250, PacingMode::Ultra).expect("pacer");
        cmd_tx
            .push(ControlCommand::SetLoopTiming {
                hz: 500,
                pacing_mode: PacingMode::Balanced,
            })
            .unwrap();

        let timing = TickTiming {
            now_ns: 14_000_000,
            deadline_ns: 14_000_000,
            jitter_ns: 5_000,
            dropped_ticks: 0,
        };
        let _report = rt.step_tick(
            clock,
            timing,
            Some(&mut pacer),
            Some(RawGamepadInput::default()),
        );

        assert_eq!(pacer.period_ns(), 2_000_000);
        assert_eq!(
            pacer.spin_margin_ns(),
            PacingMode::Balanced.spin_margin_ns()
        );
        let unpacked = unpack_haptics(shared.pad_rumble.load(Ordering::Relaxed));
        assert_eq!((unpacked.large, unpacked.small), (100, 50));

        let ui = *ui_rx.read();
        assert_eq!(ui.target_hz, 500);
        assert_eq!(ui.pacing_mode, PacingMode::Balanced);
        assert!(ui.telemetry_alive);
        assert_eq!(ui.pad_rumble_left, 100);
        assert_eq!(ui.pad_rumble_right, 50);
    }

    #[test]
    fn control_runtime_synthesizes_trigger_haptics_for_lockup_and_wheelspin() {
        let clock = QpcClock::new();
        let shared = Arc::new(SharedAtomics::new(21337, 250, PacingMode::Ultra));
        let (mut tm_tx, tm_rx) = triple_buffer::triple_buffer(&TelemetrySnapshot::default());
        let cfg = ActiveConfig::default().with_trigger_haptics(true, 100.0);
        let (_cfg_tx, cfg_rx) = triple_buffer::triple_buffer(&cfg);
        let (ui_tx, mut ui_rx) = triple_buffer::triple_buffer(&UiSnapshot::default());
        let (_cmd_tx, cmd_rx) = rtrb::RingBuffer::new(16);
        let (ev_tx, _ev_rx) = rtrb::RingBuffer::new(64);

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
            debug_csv: false,
        });

        let mut tm = TelemetrySnapshot::default();
        tm.frame.has_received = true;
        tm.frame.has_raced = true;
        tm.frame.rx_time_ns = 10_000_000;
        tm.frame.race_time_ns = 10_000_000;
        tm.frame.engine.drivetrain = Drivetrain::Rwd;
        tm.frame.telemetry.speed_mps = 25.0;
        tm.frame.telemetry.brake = 0.85;
        tm.frame.telemetry.accel = 0.0;
        tm.frame.telemetry.slip_ratio = [-2.0, -1.8, 0.2, 0.1];
        tm_tx.write(tm);

        let timing = TickTiming {
            now_ns: 14_000_000,
            deadline_ns: 14_000_000,
            jitter_ns: 5_000,
            dropped_ticks: 0,
        };
        let _ = rt.step_tick(clock, timing, None, Some(RawGamepadInput::default()));
        let cmd_brake = unpack_haptics(shared.pad_rumble.load(Ordering::Relaxed));
        assert!(cmd_brake.left_trigger > 80);
        assert_eq!(cmd_brake.right_trigger, 0);

        tm.frame.rx_time_ns = 40_000_000;
        tm.frame.race_time_ns = 40_000_000;
        tm.frame.telemetry.brake = 0.0;
        tm.frame.telemetry.accel = 0.90;
        tm.frame.telemetry.slip_ratio = [0.1, 0.1, 2.2, 2.0];
        tm_tx.write(tm);

        let timing2 = TickTiming {
            now_ns: 44_000_000,
            deadline_ns: 44_000_000,
            jitter_ns: 5_000,
            dropped_ticks: 0,
        };
        let _ = rt.step_tick(clock, timing2, None, Some(RawGamepadInput::default()));
        let cmd_spin = unpack_haptics(shared.pad_rumble.load(Ordering::Relaxed));
        assert_eq!(cmd_spin.left_trigger, 0);
        assert!(cmd_spin.right_trigger > 80);

        let ui = *ui_rx.read();
        assert_eq!(ui.pad_trigger_left, 0);
        assert_eq!(ui.pad_trigger_right, cmd_spin.right_trigger);
    }
}
