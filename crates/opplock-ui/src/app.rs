//! Shell `eframe::App` do `OppLock` minimalista: snapshot sem bloqueio do motor,
//! janela principal, menu de engrenagem, janelas Configurações/Sobre e persistência.

use std::time::Instant;

use eframe::egui::{self, Margin};
use opplock_core::ThemeMode;
use opplock_engine::{EngineCmd, EngineHandle, SingletonGuard, UiSnapshot};

use crate::state::{Overlay, UiActions, UiState};
use crate::theme::{Palette, apply_theme};
use crate::widgets::{about, controls, header, settings};

/// Aplicação desktop nativa do `OppLock`.
pub struct OppLockApp {
    engine: Option<EngineHandle>,
    singleton: Option<SingletonGuard>,
    state: UiState,
    last_snapshot: UiSnapshot,
    palette: Palette,
}

impl OppLockApp {
    /// Cria a aplicação `eframe` ligada a um [`EngineHandle`] em execução.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: EngineHandle,
        singleton: Option<SingletonGuard>,
        config: opplock_core::AppConfig,
        dry_run: bool,
        synthetic: bool,
    ) -> Self {
        let state = UiState::new(config, dry_run, synthetic);
        let palette = apply_theme(&cc.egui_ctx, ThemeMode::Dark, 1.0);

        Self {
            engine: Some(engine),
            singleton,
            state,
            last_snapshot: UiSnapshot::default(),
            palette,
        }
    }

    fn dispatch_actions(&mut self, actions: &UiActions, now: Instant) {
        if actions.interacted {
            self.state.last_interaction = now;
        }

        if actions.publish_hot {
            let active = self.state.compile_active_config(&self.last_snapshot);
            if let Some(engine) = &mut self.engine {
                engine.publish_active_config(active);
            }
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

        // 1. Handover limpo quando uma instância elevada pede para assumir.
        if self
            .singleton
            .as_ref()
            .is_some_and(SingletonGuard::quit_requested)
        {
            self.perform_handover(ctx);
            return;
        }

        // 2. Avisos expirados e último snapshot sem bloqueio do motor.
        self.state.prune_toast(now);
        if let Some(engine) = &mut self.engine {
            self.last_snapshot = engine.snapshot();
        }
        let snap = self.last_snapshot;

        // 3. Geometria da janela e atividade de entrada.
        self.track_window_geometry(ctx, now);
        let any_input = ctx.input(|i| i.pointer.any_down() || !i.events.is_empty());
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.state.menu_open {
                self.state.menu_open = false;
            } else if self.state.overlay.is_some() {
                self.state.overlay = None;
            }
        }
        let mut actions = UiActions {
            interacted: any_input,
            ..UiActions::default()
        };

        let p = self.palette;

        // 4. Barra superior persistente (marca, status, engrenagem + dropdown).
        egui::TopBottomPanel::top("opplock_header")
            .frame(egui::Frame::NONE.fill(p.bg_canvas).inner_margin(Margin {
                left: 14,
                right: 14,
                top: 10,
                bottom: 6,
            }))
            .show(ctx, |ui| {
                header::show_header(ui, &p, &mut self.state, &snap, &mut actions);
            });

        // 5. Painel central minimalista.
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(p.bg_canvas).inner_margin(Margin {
                left: 16,
                right: 16,
                top: 4,
                bottom: 16,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        controls::show_main_panel(ui, &p, &mut self.state, &snap, &mut actions);
                    });
            });

        // 6. Janelas sobrepostas: Configurações / Sobre.
        match self.state.overlay {
            Some(Overlay::Settings) => {
                settings::show_settings_window(ctx, &p, &mut self.state, &snap, &mut actions);
            }
            Some(Overlay::About) => {
                about::show_about_window(ctx, &p, &mut self.state, &mut actions);
            }
            None => {}
        }

        // 7. Avisos transitórios acima de tudo.
        header::show_toast(ctx, &p, &self.state);

        // 8. Despacha ações sem bloqueio + persistência com debounce.
        self.dispatch_actions(&actions, now);
        if self.state.should_flush_cold_config(now) {
            self.state.config_dirty_since = None;
            if let Some(engine) = &mut self.engine {
                let _ = engine.apply_config(self.state.config.clone());
            }
        }

        // 9. Repaint adaptativo (60 Hz ativo / 10 Hz ocioso).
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

/// Gera o ícone RGBA 32x32 all-black do `OppLock` para janela e barra de tarefas.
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

            if dist <= 15.0 {
                let mut col = [5u8, 5, 6, 255];

                if dist >= 14.0 {
                    col = [42, 42, 48, 255];
                } else if dist <= 2.8 {
                    col = [34, 211, 238, 255];
                } else if (9.2..=12.2).contains(&dist) {
                    col = [245, 245, 247, 255];
                } else if dist < 9.5 {
                    let horiz_spoke = dy.abs() <= 1.3 && dx.abs() <= 9.2;
                    let vert_spoke = dx.abs() <= 1.3 && (0.0..=9.2).contains(&dy);
                    if horiz_spoke || vert_spoke {
                        col = [245, 245, 247, 255];
                    }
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
