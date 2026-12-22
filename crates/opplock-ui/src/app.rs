//! `eframe::App` shell coordinating lock-free `EngineHandle` snapshots, adaptive 60 Hz / 10 Hz
//! repainting, debounced persistence, window geometry memory, and `SingletonGuard` handover.

use std::time::Instant;

use eframe::egui::{self, Margin};
use opplock_core::{AppConfig, ThemeMode};
use opplock_engine::{
    EngineCmd, EngineHandle, SingletonGuard, UiSnapshot, WinError, relaunch_self_elevated,
};

use crate::state::{PrivilegeAction, UiActions, UiState, UiTab};
use crate::theme::{Palette, apply_theme};
use crate::widgets::{controls, header, settings, tiles, wheel_bar};

/// Main native desktop GUI application for `OppLock`.
pub struct OppLockApp {
    engine: Option<EngineHandle>,
    singleton: Option<SingletonGuard>,
    state: UiState,
    last_snapshot: UiSnapshot,
    palette: Palette,
    applied_theme: Option<ThemeMode>,
    applied_scale: f32,
}

impl OppLockApp {
    /// Creates the `eframe` application bound to a running [`EngineHandle`].
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: EngineHandle,
        singleton: Option<SingletonGuard>,
        config: AppConfig,
        dry_run: bool,
        synthetic: bool,
    ) -> Self {
        let mut state = UiState::new(config, dry_run, synthetic);
        state.driver_probe.start_probe();

        let palette = apply_theme(&cc.egui_ctx, state.config.theme, state.config.ui_scale);
        let applied_theme = Some(state.config.theme);
        let applied_scale = state.config.ui_scale;

        Self {
            engine: Some(engine),
            singleton,
            state,
            last_snapshot: UiSnapshot::default(),
            palette,
            applied_theme,
            applied_scale,
        }
    }

    fn dispatch_actions(&mut self, ctx: &egui::Context, actions: &UiActions, now: Instant) {
        if actions.interacted {
            self.state.last_interaction = now;
        }

        if actions.publish_hot {
            let active = self.state.compile_active_config(&self.last_snapshot);
            if let Some(engine) = &mut self.engine {
                engine.publish_active_config(active);
            }
        }

        if let Some((hz, pacing)) = actions.set_loop_timing
            && let Some(engine) = &self.engine
        {
            let _ = engine.set_loop_timing(hz, pacing);
        }

        if let Some(port) = actions.set_udp_port
            && let Some(engine) = &self.engine
        {
            let _ = engine.set_udp_port(port);
        }

        if actions.apply_cold_now {
            self.state.config_dirty_since = None;
            if let Some(engine) = &mut self.engine {
                let _ = engine.apply_config(self.state.config.clone());
            }
        } else if actions.mark_cold_dirty {
            self.state.mark_cold_dirty(now);
        }

        if actions.reset_ffb
            && let Some(engine) = &self.engine
        {
            let _ = engine.reset_ffb();
            self.state.set_toast("Virtual FFB wheel state reset", false);
        }

        if actions.reset_histograms
            && let Some(engine) = &self.engine
        {
            let _ = engine.reset_histograms();
            self.state.set_toast("Latency histograms cleared", false);
        }

        if actions.reset_odometer {
            self.state.config.odometer_m = 0.0;
            if let Some(engine) = &self.engine {
                let _ = engine.reset_odometer();
            }
            self.state.set_toast("Drift odometer reset to 0 m", false);
        }

        if actions.save_settings_now {
            self.state.config_dirty_since = None;
            if let Some(engine) = &mut self.engine {
                let _ = engine.apply_config(self.state.config.clone());
                let _ = engine.send_cmd(EngineCmd::SaveSettingsNow);
            }
            self.state.set_toast("Settings saved", false);
        }

        if actions.recheck_drivers {
            self.state.driver_probe.start_probe();
        }

        if let Some(priv_act) = actions.privilege_action {
            self.handle_privilege_action(ctx, priv_act);
        }
    }

    fn handle_privilege_action(&mut self, ctx: &egui::Context, action: PrivilegeAction) {
        match action {
            PrivilegeAction::HealUsbInPlace => {
                if let Some(engine) = &self.engine {
                    match engine.heal_usb_now() {
                        Ok(()) => self
                            .state
                            .set_toast("Cycling USB controller ports...", false),
                        Err(e) => self.state.set_toast(format!("USB heal failed: {e}"), true),
                    }
                }
            }
            PrivilegeAction::ElevateHealUsbOnly => {
                match relaunch_self_elevated(&["--heal-usb-only"]) {
                    Ok(()) => self.state.set_toast(
                        "Elevated USB port heal launched — controller will reconnect shortly",
                        false,
                    ),
                    Err(WinError::ElevationCancelled) => {
                        self.state
                            .set_toast("UAC elevation cancelled by user", true);
                    }
                    Err(e) => {
                        self.state.set_toast(format!("Elevation failed: {e}"), true);
                    }
                }
            }
            PrivilegeAction::RelaunchElevatedAutoHeal => {
                // Save latest config first so the elevated instance starts with identical settings.
                if let Some(engine) = &mut self.engine {
                    let _ = engine.apply_config(self.state.config.clone());
                    let _ = engine.send_cmd(EngineCmd::SaveSettingsNow);
                }
                match relaunch_self_elevated(&["--auto-heal"]) {
                    Ok(()) => {
                        self.perform_handover(ctx);
                    }
                    Err(WinError::ElevationCancelled) => {
                        self.state
                            .set_toast("UAC elevation cancelled by user", true);
                    }
                    Err(e) => {
                        self.state
                            .set_toast(format!("Failed to relaunch elevated: {e}"), true);
                    }
                }
            }
        }
    }

    fn perform_handover(&mut self, ctx: &egui::Context) {
        if self.state.handover_pending {
            return;
        }
        self.state.handover_pending = true;
        if let Some(engine) = self.engine.take() {
            engine.shutdown_for_elevation();
        }
        self.singleton.take();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn track_window_geometry(&mut self, ctx: &egui::Context, now: Instant) {
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        if let Some(inner_rect) = inner {
            let (x, y) = outer.map_or((None, None), |o| (Some(o.min.x), Some(o.min.y)));
            if self
                .state
                .update_window_geometry(x, y, inner_rect.width(), inner_rect.height())
            {
                self.state.mark_cold_dirty(now);
            }
        }
    }
}

impl eframe::App for OppLockApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();

        // 1. Check seamless handover quit signal from a newly elevated instance.
        if self
            .singleton
            .as_ref()
            .is_some_and(SingletonGuard::quit_requested)
        {
            self.perform_handover(ctx);
            return;
        }

        // 2. Non-blocking polls: driver probe & latest wait-free UiSnapshot.
        let _ = self.state.driver_probe.poll();
        self.state.prune_toast(now);
        if let Some(engine) = &mut self.engine {
            self.last_snapshot = engine.snapshot();
        }
        let snap = self.last_snapshot;

        // 3. Re-apply theme only when theme mode or UI scale changes.
        if self.applied_theme != Some(self.state.config.theme)
            || (self.applied_scale - self.state.config.ui_scale).abs() > 0.005
        {
            self.palette = apply_theme(ctx, self.state.config.theme, self.state.config.ui_scale);
            self.applied_theme = Some(self.state.config.theme);
            self.applied_scale = self.state.config.ui_scale;
        }

        // 4. Track remembered window geometry & pointer/keyboard activity.
        self.track_window_geometry(ctx, now);
        let any_input = ctx.input(|i| i.pointer.any_down() || !i.events.is_empty());
        let mut actions = UiActions {
            interacted: any_input,
            ..UiActions::default()
        };

        let p = self.palette;

        // 5. Persistent Top Header Panel
        egui::TopBottomPanel::top("opplock_header")
            .frame(egui::Frame::NONE.fill(p.bg_canvas).inner_margin(Margin {
                left: 12,
                right: 12,
                top: 10,
                bottom: 6,
            }))
            .show(ctx, |ui| {
                header::show_header(ui, &p, &mut self.state, &snap, &mut actions);
            });

        // 6. Main Scrollable Central Cockpit / Settings / Diagnostics Panel
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.bg_canvas).inner_margin(Margin {
                left: 12,
                right: 12,
                top: 2,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.state.tab {
                        UiTab::Drive => {
                            let s = self.state.strings();
                            wheel_bar::show_wheel_visualizer(ui, &p, s, &snap);
                            ui.add_space(7.0);
                            tiles::show_telemetry_tiles(ui, &p, &self.state, &snap, &mut actions);
                            ui.add_space(7.0);
                            controls::show_ffb_controls(ui, &p, &mut self.state, &mut actions);
                            ui.add_space(7.0);
                            tiles::show_compact_rt_strip(
                                ui,
                                &p,
                                &mut self.state,
                                &snap,
                                &mut actions,
                            );
                        }
                        UiTab::Settings => {
                            settings::show_settings_tab(
                                ui,
                                &p,
                                &mut self.state,
                                &snap,
                                &mut actions,
                            );
                        }
                        UiTab::Diagnostics => {
                            tiles::show_diagnostics_tab(
                                ui,
                                &p,
                                &mut self.state,
                                &snap,
                                &mut actions,
                            );
                        }
                    });
            });

        // 7. Dispatch immediate lock-free + cold actions & debounced persistence.
        self.dispatch_actions(ctx, &actions, now);
        if self.state.should_flush_cold_config(now) {
            self.state.config_dirty_since = None;
            if let Some(engine) = &mut self.engine {
                let _ = engine.apply_config(self.state.config.clone());
            }
        }

        // 8. Adaptive 60 Hz active / 10 Hz idle repaint pacing.
        let interval = self.state.desired_repaint_interval(&snap, now);
        ctx.request_repaint_after(interval);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.state.handover_pending {
            return;
        }
        if let Some(mut engine) = self.engine.take() {
            let _ = engine.apply_config(self.state.config.clone());
            let _ = engine.send_cmd(EngineCmd::SaveSettingsNow);
            engine.shutdown();
        }
        self.singleton.take();
    }
}

/// Generates a crisp 32x32 RGBA steering-lock emblem icon for the desktop window & taskbar.
pub fn build_app_icon() -> egui::IconData {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let c = (SIZE as f32 - 1.0) * 0.5;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = dx.hypot(dy);
            let idx = (y * SIZE + x) * 4;

            // Dark circular badge background
            if dist <= 15.0 {
                let mut col = [14u8, 19, 28, 255];

                // Outer cyan steering rim
                if (9.5..=12.6).contains(&dist) {
                    col = [34, 211, 238, 255];
                    // Amber 12-o'clock top center stripe
                    if dy < -7.0 && dx.abs() <= 1.8 {
                        col = [245, 158, 11, 255];
                    }
                } else if dist <= 3.0 {
                    // Center hub
                    col = [34, 211, 238, 255];
                } else if dist < 10.0 {
                    // T-spokes
                    let horiz_spoke = dy.abs() <= 1.35 && dx.abs() <= 9.6;
                    let vert_spoke = dx.abs() <= 1.35 && (0.0..=9.6).contains(&dy);
                    if horiz_spoke || vert_spoke {
                        col = [34, 211, 238, 255];
                    }
                }

                // Subtle rim border
                if dist >= 14.0 {
                    col = [48, 60, 82, 255];
                }

                rgba[idx..idx + 4].copy_from_slice(&col);
            }
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}
