//! Janela "Sobre" com identidade, versão, licença MIT e link do repositório.

use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, Sense, Ui, Vec2};

use crate::state::{UiActions, UiState};
use crate::theme::{Palette, paint_brand_mark, stroke};

/// Renderiza a janela modal "Sobre".
pub fn show_about_window(
    ctx: &egui::Context,
    p: &Palette,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let s = state.strings();
    let mut close = false;

    egui::Window::new("opplock_about_window")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([420.0, 330.0])
        .frame(
            Frame::NONE
                .fill(p.bg_card)
                .stroke(stroke(1.0, p.border_strong))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(18)),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                paint_brand_mark(ui.painter(), logo_rect, p, true);
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(s.app_name)
                        .size(21.0)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(s.about_tagline)
                        .size(11.5)
                        .color(p.text_secondary),
                );
                ui.add_space(14.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{} {}",
                        s.about_version_label,
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(11.5)
                    .color(p.text_primary),
                );
                ui.label(
                    egui::RichText::new(s.about_license)
                        .size(11.0)
                        .color(p.text_muted),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(s.about_repository_label)
                        .size(10.5)
                        .color(p.text_muted),
                );
                ui.hyperlink_to(s.about_repository_url, s.about_repository_url);
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(s.about_credits)
                        .size(10.5)
                        .color(p.text_muted),
                );
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui, p, s.close).clicked() {
                        close = true;
                    }
                });
            });
        });

    if close {
        state.overlay = None;
        actions.interacted = true;
    }
}

fn close_button(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.5).color(p.text_primary))
            .fill(p.bg_well)
            .stroke(stroke(1.0, p.border_strong))
            .corner_radius(CornerRadius::same(7)),
    )
}
