//! Barra superior minimalista: marca, ponto de status (vermelho/amarelo/verde),
//! engrenagem com menu dropdown (Configurações / Sobre) e avisos transitórios.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Order, Pos2, Sense, Ui, Vec2,
};
use opplock_engine::UiSnapshot;

use crate::state::{AssistStatus, Overlay, SettingsSection, UiActions, UiState};
use crate::theme::{Palette, lerp_color, paint_brand_mark, paint_gear_icon, status_dot, stroke};

/// Renderiza a barra superior e o menu dropdown da engrenagem.
pub fn show_header(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();
    let mut gear_rect = egui::Rect::NOTHING;

    ui.horizontal(|ui| {
        // Marca à esquerda
        let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        paint_brand_mark(ui.painter(), logo_rect, p, state.config.enabled);
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(s.app_name)
                .size(14.5)
                .strong()
                .color(p.text_primary),
        );

        // Canto superior direito: [● status] [⚙ engrenagem]
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, gear_resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
            gear_rect = rect;
            if gear_resp.clicked() {
                state.menu_open = !state.menu_open;
                actions.interacted = true;
            }
            if gear_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                if gear_resp.hovered() || state.menu_open {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(9), p.bg_card_alt);
                }
                let icon_color = if state.menu_open || gear_resp.hovered() {
                    p.text_primary
                } else {
                    p.text_secondary
                };
                paint_gear_icon(ui.painter(), rect, icon_color);
            }
            let gear_resp = gear_resp.on_hover_text("Menu");

            // Bolinha de status imediatamente à esquerda da engrenagem.
            let status = state.status(snap);
            let target_hue = match status {
                AssistStatus::Off => 0.0,
                AssistStatus::Waiting => 0.5,
                AssistStatus::Connected => 1.0,
            };
            let hue = ui.ctx().animate_value_with_time(
                egui::Id::new("opplock_status_hue"),
                target_hue,
                0.35,
            );
            let color = if hue < 0.5 {
                lerp_color(p.crimson, p.amber, hue * 2.0)
            } else {
                lerp_color(p.amber, p.emerald, (hue - 0.5) * 2.0)
            };
            let pulse = match status {
                AssistStatus::Off => 0.0,
                AssistStatus::Waiting => {
                    let t = ui.input(|i| i.time) as f32;
                    0.5 + 0.5 * (t * 2.6).sin()
                }
                AssistStatus::Connected => {
                    let t = ui.input(|i| i.time) as f32;
                    0.5 + 0.5 * (t * 2.2).sin()
                }
            };
            let dot_resp = status_dot(ui, color, 10.0, pulse).on_hover_text(status.tooltip());
            let _ = (gear_resp, dot_resp);
        });
    });

    // Menu dropdown ancorado abaixo da engrenagem.
    if state.menu_open {
        let menu_w = 168.0;
        let pos = Pos2::new(
            (gear_rect.right() - menu_w).max(8.0),
            gear_rect.bottom() + 6.0,
        );
        let area = egui::Area::new(egui::Id::new("opplock_gear_menu"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(p.bg_card)
                    .stroke(stroke(1.0, p.border_strong))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        ui.set_width(menu_w - 8.0);
                        if menu_item(ui, p, s.menu_settings) {
                            state.overlay = Some(Overlay::Settings);
                            state.settings_section = SettingsSection::Telemetry;
                            state.menu_open = false;
                            actions.interacted = true;
                        }
                        if menu_item(ui, p, s.menu_about) {
                            state.overlay = Some(Overlay::About);
                            state.menu_open = false;
                            actions.interacted = true;
                        }
                    });
            });
        let menu_rect = area.response.rect;
        if ui.input(|i| i.pointer.any_click())
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
            && !menu_rect.contains(pointer)
            && !gear_rect.contains(pointer)
        {
            state.menu_open = false;
        }
    }
}

fn menu_item(ui: &mut Ui, p: &Palette, label: &str) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), p.bg_card_alt);
        }
        ui.painter().text(
            Pos2::new(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.5),
            if response.hovered() {
                p.text_primary
            } else {
                p.text_secondary
            },
        );
    }
    response.clicked()
}

/// Renderiza o aviso transitório em primeiro plano, acima de qualquer janela.
pub fn show_toast(ctx: &egui::Context, p: &Palette, state: &UiState) {
    let Some(toast) = &state.toast else {
        return;
    };
    let (border_col, text_col) = if toast.is_error {
        (p.crimson, p.crimson)
    } else {
        (p.accent, p.accent)
    };
    egui::Area::new(egui::Id::new("opplock_toast"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_BOTTOM, [0.0, -18.0])
        .show(ctx, |ui| {
            Frame::NONE
                .fill(p.bg_card)
                .stroke(stroke(1.0, border_col))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&toast.message)
                            .size(11.5)
                            .strong()
                            .color(text_col),
                    );
                });
        });
}

/// Cor auxiliar para testes de status.
pub const fn status_color(p: &Palette, status: AssistStatus) -> Color32 {
    match status {
        AssistStatus::Off => p.crimson,
        AssistStatus::Waiting => p.amber,
        AssistStatus::Connected => p.emerald,
    }
}
