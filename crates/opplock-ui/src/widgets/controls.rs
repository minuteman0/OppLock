//! Painel principal minimalista: botão de ativar assistência e os 7 ajustes na ordem definida.

use std::ops::RangeInclusive;

use eframe::egui::{self, CornerRadius, Frame, Margin, Ui, Vec2};
use opplock_core::constants::{
    COUNTER_GAIN_DEFAULT, COUNTER_GAIN_MAX, COUNTER_GAIN_MIN, GYRO_DEFAULT, GYRO_MAX, GYRO_MIN,
    MIN_SPEED_DEFAULT, MIN_SPEED_MAX, MIN_SPEED_MIN, REACTION_DEFAULT, REACTION_MAX, REACTION_MIN,
    STEER_CURVE_DEFAULT, STEER_CURVE_MAX, STEER_CURVE_MIN,
};
use opplock_core::{CarKind, CarStrength};
use opplock_engine::UiSnapshot;
use rfd::FileDialog;

use crate::state::{UiActions, UiState};
use crate::theme::{
    Palette, card_frame, lerp_color, mono_text, paint_floppy_icon, paint_folder_icon, stroke,
    toggle_switch_sized,
};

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

    ui.add_space(12.0);

    // Atualiza a memória do último tipo de carro conhecido (usada quando a telemetria não informa).
    if snap.car_kind.is_known() && state.config.car_last_kind != snap.car_kind {
        state.config.car_last_kind = snap.car_kind;
        actions.mark_cold_dirty = true;
    }
    let kind = if snap.car_kind.is_known() {
        snap.car_kind
    } else if state.config.car_last_kind.is_known() {
        state.config.car_last_kind
    } else {
        CarKind::Rwd
    };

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

        ui.add_space(10.0);

        // ── 5 sliders: Potência, Centralização, Curva, Resposta, Velocidade ────────────
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut tuning = state.config.tuning;
            let mut tuning_changed = false;
            let mut car_strength_changed = false;

            if state.config.auto_car_adjust {
                // Auto car adjust: slider edits the per-kind strength within base ± 5.
                let mut shown = state.config.car_strength.get(kind);
                let (min_shown, max_shown) = CarStrength::range_for(kind);
                let default_shown = kind.base_shown_strength();
                if slider_row(
                    ui,
                    p,
                    s.lbl_assist_power,
                    s.tip_assist_power,
                    s.reset_hint,
                    &mut shown,
                    min_shown..=max_shown,
                    default_shown,
                    fmt_percent,
                ) {
                    state.config.car_strength.set(kind, shown);
                    car_strength_changed = true;
                }
            } else {
                let mut gain = tuning.counter_gain;
                if slider_row(
                    ui,
                    p,
                    s.lbl_assist_power,
                    s.tip_assist_power,
                    s.reset_hint,
                    &mut gain,
                    COUNTER_GAIN_MIN..=COUNTER_GAIN_MAX,
                    COUNTER_GAIN_DEFAULT,
                    fmt_counter_gain,
                ) {
                    tuning.counter_gain = gain;
                    tuning_changed = true;
                }
            }

            tuning_changed |= slider_row(
                ui,
                p,
                s.lbl_self_centering,
                s.tip_self_centering,
                s.reset_hint,
                &mut tuning.gyro,
                GYRO_MIN..=GYRO_MAX,
                GYRO_DEFAULT,
                fmt_gyro,
            );
            tuning_changed |= slider_row(
                ui,
                p,
                s.lbl_input_curve,
                s.tip_input_curve,
                s.reset_hint,
                &mut tuning.steer_curve,
                STEER_CURVE_MIN..=STEER_CURVE_MAX,
                STEER_CURVE_DEFAULT,
                fmt_curve,
            );
            tuning_changed |= slider_row(
                ui,
                p,
                s.lbl_wheel_response,
                s.tip_wheel_response,
                s.reset_hint,
                &mut tuning.reaction,
                REACTION_MIN..=REACTION_MAX,
                REACTION_DEFAULT,
                fmt_reaction,
            );
            tuning_changed |= slider_row(
                ui,
                p,
                s.lbl_activation_speed,
                s.tip_activation_speed,
                s.reset_hint,
                &mut tuning.min_speed,
                MIN_SPEED_MIN..=MIN_SPEED_MAX,
                MIN_SPEED_DEFAULT,
                fmt_kmh,
            );

            if tuning_changed {
                tuning.sanitize();
                state.config.tuning = tuning;
                actions.publish_hot = true;
                actions.mark_cold_dirty = true;
                actions.interacted = true;
            }
            if car_strength_changed {
                state.config.car_strength.sanitize();
                actions.publish_hot = true;
                actions.mark_cold_dirty = true;
                actions.interacted = true;
            }
        });

        ui.add_space(10.0);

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

        ui.add_space(10.0);

        // ── Preset: carregar (pasta) / salvar (disquete) ───────────────────────────────
        show_preset_card(ui, p, state, actions);
    });
}

fn show_preset_card(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.preset_title)
                    .size(12.0)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if preset_icon_button(ui, p, s.preset_save_tip, paint_floppy_icon) {
                    save_preset_dialog(state, actions);
                }
                if preset_icon_button(ui, p, s.preset_load_tip, paint_folder_icon) {
                    load_preset_dialog(state, actions);
                }
            });
        });
    });
}

fn preset_icon_button(
    ui: &mut Ui,
    p: &Palette,
    tooltip: &str,
    paint: fn(&egui::Painter, egui::Rect, egui::Color32),
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(8), p.bg_card_alt);
        }
        let color = if response.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        };
        paint(ui.painter(), rect, color);
    }
    response.on_hover_text(tooltip).clicked()
}

fn load_preset_dialog(state: &mut UiState, actions: &mut UiActions) {
    let Some(path) = FileDialog::new()
        .add_filter("Preset OppLock", &["json"])
        .set_title("Carregar preset")
        .pick_file()
    else {
        return;
    };
    actions.interacted = true;
    match state.load_preset_from_path(&path) {
        Ok(()) => {
            actions.publish_hot = true;
            actions.apply_cold_now = true;
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("preset");
            state.set_toast(format!("Preset carregado: {name}"), false);
        }
        Err(err) => state.set_toast(err, true),
    }
}

fn save_preset_dialog(state: &mut UiState, actions: &mut UiActions) {
    let Some(mut path) = FileDialog::new()
        .add_filter("Preset OppLock", &["json"])
        .set_title("Salvar preset")
        .set_file_name("opplock-preset.json")
        .save_file()
    else {
        return;
    };
    if path.extension().is_none() {
        path.set_extension("json");
    }
    actions.interacted = true;
    match state.save_preset_to_path(&path) {
        Ok(()) => {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("preset");
            state.set_toast(format!("Preset salvo: {name}"), false);
        }
        Err(err) => state.set_toast(err, true),
    }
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

fn fmt_counter_gain(v: f32) -> String {
    format!("{:.0}%", opplock_core::shown_from_gain(v))
}

fn fmt_gyro(v: f32) -> String {
    format!("{:.0}%", (v / GYRO_MAX * 100.0).clamp(0.0, 100.0))
}

fn fmt_reaction(v: f32) -> String {
    format!("{:.0}%", (v * 100.0).clamp(0.0, 100.0))
}

fn fmt_curve(v: f32) -> String {
    format!("{v:.1}").replace('.', ",")
}

fn fmt_kmh(v: f32) -> String {
    format!("{v:.0} km/h")
}

/// Formata um valor percentual direto (0-100 -> `NN%`).
pub fn fmt_percent(v: f32) -> String {
    format!("{v:.0}%")
}

/// Linha de slider com rótulo, tooltip, valor tabular formatado e reset por duplo clique.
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
    format: fn(f32) -> String,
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
        format,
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
    format: fn(f32) -> String,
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
        format,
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
    format: fn(f32) -> String,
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

        let formatted = format(*value);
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
