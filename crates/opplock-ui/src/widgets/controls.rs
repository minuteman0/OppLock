//! Painel principal minimalista: botão de ativar assistência e os 7 ajustes na ordem definida.

use std::ops::RangeInclusive;

use eframe::egui::{self, CornerRadius, Frame, Margin, Ui, Vec2};
use opplock_core::constants::{
    DRIVER_GRIP_DEFAULT, DRIVER_GRIP_MAX, DRIVER_GRIP_MIN, MIN_SPEED_DEFAULT, MIN_SPEED_MAX,
    MIN_SPEED_MIN, SELF_ALIGN_DEFAULT, SELF_ALIGN_MAX, SELF_ALIGN_MIN, STEER_EXPO_DEFAULT,
    STEER_EXPO_MAX, STEER_EXPO_MIN, YAW_DAMPING_DEFAULT, YAW_DAMPING_MAX, YAW_DAMPING_MIN,
};
use opplock_engine::UiSnapshot;

use crate::state::{UiActions, UiState};
use crate::theme::{Palette, card_frame, lerp_color, mono_text, stroke, toggle_switch_sized};

/// Largura máxima da coluna central minimalista.
const CONTENT_MAX_WIDTH: f32 = 424.0;

/// Renderiza o painel principal completo.
pub fn show_main_panel(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();

    ui.add_space(18.0);

    centered_column(ui, CONTENT_MAX_WIDTH, |ui| {
        // ── Botão principal: Ativar assistência ────────────────────────────────────────
        let enabled = state.config.enabled;
        let border = if enabled {
            lerp_color(p.border, p.accent, 0.45)
        } else {
            p.border
        };
        Frame::NONE
            .fill(p.bg_card)
            .stroke(stroke(1.0, border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(18, 16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let lbl = ui.add(
                        egui::Label::new(
                            egui::RichText::new(s.assist_toggle)
                                .size(15.0)
                                .strong()
                                .color(p.text_primary),
                        )
                        .sense(egui::Sense::click()),
                    );
                    if lbl.clicked() {
                        state.config.enabled = !state.config.enabled;
                        actions.publish_hot = true;
                        actions.apply_cold_now = true;
                        actions.interacted = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut on = state.config.enabled;
                        if toggle_switch_sized(ui, p, &mut on, Vec2::new(48.0, 26.0)).changed() {
                            state.config.enabled = on;
                            actions.publish_hot = true;
                            actions.apply_cold_now = true;
                            actions.interacted = true;
                        }
                    });
                });
            });

        ui.add_space(12.0);

        // ── 5 sliders: Potência, Centralização, Curva, Resposta, Velocidade ────────────
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut tuning = state.config.tuning;
            let mut changed = false;

            changed |= slider_row(
                ui,
                p,
                s.lbl_assist_power,
                s.tip_assist_power,
                s.reset_hint,
                &mut tuning.self_align,
                SELF_ALIGN_MIN..=SELF_ALIGN_MAX,
                SELF_ALIGN_DEFAULT,
                "%",
                0,
            );
            changed |= slider_row(
                ui,
                p,
                s.lbl_self_centering,
                s.tip_self_centering,
                s.reset_hint,
                &mut tuning.yaw_damping,
                YAW_DAMPING_MIN..=YAW_DAMPING_MAX,
                YAW_DAMPING_DEFAULT,
                "%",
                0,
            );
            changed |= slider_row(
                ui,
                p,
                s.lbl_input_curve,
                s.tip_input_curve,
                s.reset_hint,
                &mut tuning.steer_expo,
                STEER_EXPO_MIN..=STEER_EXPO_MAX,
                STEER_EXPO_DEFAULT,
                "",
                2,
            );
            changed |= slider_row(
                ui,
                p,
                s.lbl_wheel_response,
                s.tip_wheel_response,
                s.reset_hint,
                &mut tuning.driver_grip,
                DRIVER_GRIP_MIN..=DRIVER_GRIP_MAX,
                DRIVER_GRIP_DEFAULT,
                "%",
                0,
            );
            changed |= slider_row(
                ui,
                p,
                s.lbl_activation_speed,
                s.tip_activation_speed,
                s.reset_hint,
                &mut tuning.min_speed,
                MIN_SPEED_MIN..=MIN_SPEED_MAX,
                MIN_SPEED_DEFAULT,
                " km/h",
                0,
            );

            if changed {
                tuning.sanitize();
                state.config.tuning = tuning;
                actions.publish_hot = true;
                actions.mark_cold_dirty = true;
                actions.interacted = true;
            }
        });

        ui.add_space(12.0);

        // ── 2 toggles: Ajuste automático por carro + Contra-esterço soberano ──────────
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut auto_adjust = state.config.auto_car_adjust;
            if toggle_row(
                ui,
                p,
                s.lbl_auto_car_adjust,
                s.tip_auto_car_adjust,
                &mut auto_adjust,
            ) {
                state.config.auto_car_adjust = auto_adjust;
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(8.0);

            let mut carx = state.config.carx_override;
            if toggle_row(ui, p, s.lbl_carx_override, s.tip_carx_override, &mut carx) {
                state.config.carx_override = carx;
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
        });

        // Mantém o snapshot vivo para futuras indicações sem poluir a tela minimalista.
        let _ = snap;
    });
}

fn centered_column(ui: &mut Ui, max_width: f32, add_contents: impl FnOnce(&mut Ui)) {
    let available = ui.available_width();
    let width = available.min(max_width);
    let pad = ((available - width) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(width);
            add_contents(ui);
        });
    });
}

/// Linha de slider com rótulo, tooltip, valor tabular e reset por duplo clique.
#[allow(clippy::too_many_arguments)]
pub fn slider_row(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    tooltip: &str,
    reset_hint: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    decimals: usize,
) -> bool {
    slider_row_sized(
        ui,
        p,
        label,
        tooltip,
        reset_hint,
        value,
        range,
        default_val,
        suffix,
        decimals,
        166.0,
        62.0,
    )
}

/// Versão compacta da linha de slider para a janela de Configurações.
#[allow(clippy::too_many_arguments)]
pub fn compact_slider_row(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    tooltip: &str,
    reset_hint: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    decimals: usize,
) -> bool {
    slider_row_sized(
        ui,
        p,
        label,
        tooltip,
        reset_hint,
        value,
        range,
        default_val,
        suffix,
        decimals,
        96.0,
        48.0,
    )
}

#[allow(clippy::too_many_arguments)]
fn slider_row_sized(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    tooltip: &str,
    reset_hint: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    decimals: usize,
    label_w: f32,
    val_w: f32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let lbl_resp = ui
            .allocate_ui_with_layout(
                Vec2::new(label_w, 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(label).size(11.0).color(p.text_primary),
                        )
                        .sense(egui::Sense::click()),
                    )
                },
            )
            .inner
            .on_hover_text(format!("{tooltip}\n\n{reset_hint}"));

        if lbl_resp.double_clicked() {
            *value = default_val;
            changed = true;
        }

        let slider_w = (ui.available_width() - val_w - 8.0).max(60.0);
        ui.spacing_mut().slider_width = slider_w;

        let slider_resp = ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .clamping(egui::SliderClamping::Always),
        );
        if slider_resp.changed() {
            changed = true;
        }
        if slider_resp.double_clicked() {
            *value = default_val;
            changed = true;
        }

        let formatted = if decimals == 0 {
            format!("{:.0}{suffix}", *value)
        } else {
            format!("{:.decimals$}{suffix}", *value).replace('.', ",")
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(mono_text(formatted, 11.5, p.accent).strong());
        });
    });
    changed
}

/// Linha com rótulo à esquerda e interruptor à direita. Retorna `true` quando alterado.
pub fn toggle_row(ui: &mut Ui, p: &Palette, label: &str, tooltip: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let lbl = ui
            .add(
                egui::Label::new(egui::RichText::new(label).size(12.0).color(p.text_primary))
                    .sense(egui::Sense::click()),
            )
            .on_hover_text(tooltip);
        if lbl.clicked() {
            *on = !*on;
            changed = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let resp = toggle_switch_sized(ui, p, on, Vec2::new(40.0, 22.0)).on_hover_text(tooltip);
            if resp.changed() {
                changed = true;
            }
        });
    });
    changed
}
