//! Janela de Configurações com menu lateral: Telemetria (porta UDP) e Vibração
//! (toggle + intensidade 0–100).

use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Ui};
use opplock_core::constants::{RUMBLE_STRENGTH_DEFAULT, RUMBLE_STRENGTH_MAX, RUMBLE_STRENGTH_MIN};
use opplock_engine::UiSnapshot;

use crate::state::{SettingsSection, UiActions, UiState};
use crate::theme::{Palette, nav_item, status_dot, stroke, toggle_switch, well_frame};
use crate::widgets::controls::{compact_slider_row, fmt_percent};

/// Renderiza a janela modal de Configurações sobre o programa.
pub fn show_settings_window(
    ctx: &egui::Context,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();
    let mut close = false;

    egui::Window::new("opplock_settings_window")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([436.0, 336.0])
        .frame(
            Frame::NONE
                .fill(p.bg_card)
                .stroke(stroke(1.0, p.border_strong))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(14)),
        )
        .show(ctx, |ui| {
            // Cabeçalho da janela
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(s.settings_title)
                        .size(16.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if small_close_button(ui, p, s.close).clicked() {
                        close = true;
                    }
                });
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);

            // Corpo: menu lateral + conteúdo
            ui.horizontal(|ui| {
                let body_h = 250.0;
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(112.0, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(112.0);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if nav_item(
                            ui,
                            p,
                            state.settings_section == SettingsSection::Telemetry,
                            s.nav_telemetry,
                        )
                        .clicked()
                        {
                            state.settings_section = SettingsSection::Telemetry;
                            actions.interacted = true;
                        }
                        if nav_item(
                            ui,
                            p,
                            state.settings_section == SettingsSection::Vibration,
                            s.nav_vibration,
                        )
                        .clicked()
                        {
                            state.settings_section = SettingsSection::Vibration;
                            actions.interacted = true;
                        }
                    },
                );

                let (sep_rect, _) =
                    ui.allocate_exact_size(egui::Vec2::new(1.0, body_h), egui::Sense::hover());
                ui.painter().rect_filled(sep_rect, 0, p.border);
                ui.add_space(8.0);

                let content_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    egui::Vec2::new(content_w, body_h),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(content_w);
                        ui.add_space(2.0);
                        match state.settings_section {
                            SettingsSection::Telemetry => {
                                show_telemetry_section(ui, p, state, snap, actions);
                            }
                            SettingsSection::Vibration => {
                                show_vibration_section(ui, p, state, actions);
                            }
                        }
                    },
                );
            });
        });

    if close {
        state.overlay = None;
        actions.interacted = true;
    }
}

fn show_telemetry_section(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();

    ui.label(
        egui::RichText::new(s.telemetry_title)
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(s.telemetry_desc)
            .size(11.0)
            .color(p.text_muted),
    );
    ui.add_space(14.0);

    ui.label(
        egui::RichText::new(s.telemetry_port_label)
            .size(11.5)
            .color(p.text_primary),
    );
    ui.add_space(4.0);

    let mut apply = false;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut state.udp_port_draft)
                .desired_width(96.0)
                .font(egui::TextStyle::Monospace),
        );
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            apply = true;
        }
        let btn = egui::Button::new(
            egui::RichText::new(s.telemetry_apply)
                .size(11.5)
                .strong()
                .color(p.accent),
        )
        .fill(p.accent_soft)
        .stroke(stroke(1.0, p.accent))
        .corner_radius(CornerRadius::same(7));
        if ui.add(btn).clicked() {
            apply = true;
        }
    });

    if apply {
        match state.apply_udp_port_draft() {
            Ok(port) => {
                actions.set_udp_port = Some(port);
                actions.apply_cold_now = true;
                state.set_toast(format!("Porta da telemetria alterada para {port}"), false);
            }
            Err(msg) => {
                state.set_toast(msg, true);
            }
        }
        actions.interacted = true;
    }

    ui.add_space(12.0);

    let (dot_color, status_text) = if snap.telemetry_receiving {
        (p.emerald, s.telemetry_connected)
    } else {
        (p.amber, s.telemetry_waiting)
    };
    well_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            status_dot(ui, dot_color, 8.0, 0.0);
            ui.label(
                egui::RichText::new(format!("{status_text} | porta :{}", snap.udp_port))
                    .size(10.5)
                    .color(p.text_secondary),
            );
        });
    });

    ui.add_space(12.0);
    ui.label(
        egui::RichText::new(s.telemetry_hint)
            .size(10.5)
            .color(p.text_muted),
    );
}

fn show_vibration_section(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();

    ui.label(
        egui::RichText::new(s.vibration_title)
            .size(15.0)
            .strong()
            .color(p.text_primary),
    );
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(s.vibration_desc)
            .size(11.0)
            .color(p.text_muted),
    );
    ui.add_space(16.0);

    ui.horizontal(|ui| {
        let mut rumble = state.config.rumble;
        if toggle_switch(ui, p, &mut rumble).changed() {
            state.config.rumble = rumble;
            actions.publish_hot = true;
            actions.apply_cold_now = true;
            actions.interacted = true;
        }
        ui.label(
            egui::RichText::new(s.vibration_toggle)
                .size(12.5)
                .color(p.text_primary),
        );
    });

    ui.add_space(12.0);

    let mut strength = state.config.rumble_strength;
    let changed = ui
        .add_enabled_ui(state.config.rumble, |ui| {
            compact_slider_row(
                ui,
                p,
                s.vibration_intensity,
                s.vibration_intensity_tip,
                s.reset_hint,
                &mut strength,
                RUMBLE_STRENGTH_MIN..=RUMBLE_STRENGTH_MAX,
                RUMBLE_STRENGTH_DEFAULT,
                fmt_percent,
            )
        })
        .inner;
    if changed {
        state.config.rumble_strength = strength;
        actions.publish_hot = true;
        actions.mark_cold_dirty = true;
        actions.interacted = true;
    }

    ui.add_space(14.0);
    ui.label(
        egui::RichText::new(s.vibration_slot_hint)
            .size(10.5)
            .color(p.text_muted),
    );
}

fn small_close_button(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(11.0)
            .color(p.text_secondary),
    )
    .fill(p.bg_well)
    .stroke(stroke(1.0, p.border))
    .corner_radius(CornerRadius::same(7));
    ui.add(btn)
}
