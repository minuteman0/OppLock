//! Presets bar, per-drivetrain quick toggle, and the 5 primary Virtual FFB Wheel sliders
//! with lock-free live publishing and physics tooltips.

use std::ops::RangeInclusive;

use eframe::egui::{self, CornerRadius, Ui, Vec2};
use opplock_core::constants::{
    GAME_DZ_DEFAULT, GAME_DZ_MAX, GAME_DZ_MIN, SELF_ALIGN_DEFAULT, SELF_ALIGN_MAX, SELF_ALIGN_MIN,
    WHEEL_WEIGHT_DEFAULT, WHEEL_WEIGHT_MAX, WHEEL_WEIGHT_MIN, YAW_DAMPING_DEFAULT, YAW_DAMPING_MAX,
    YAW_DAMPING_MIN,
};

use crate::state::{TuningScope, UiActions, UiState};
use crate::theme::{Palette, card_frame, chip_button, mono_text, stroke, toggle_switch};

/// Renders the Presets bar, Per-Drivetrain scope selector, and 5 primary Virtual FFB sliders.
pub fn show_ffb_controls(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();

    card_frame(p).show(ui, |ui| {
        // ── Header + Per-Drivetrain Toggle ──────────────────────────────────
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.sec_ffb_tuning.to_uppercase())
                    .size(10.5)
                    .strong()
                    .color(p.text_muted),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(s.btn_reset)
                                .size(10.5)
                                .color(p.text_secondary),
                        )
                        .fill(p.bg_well)
                        .stroke(stroke(1.0, p.border))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .on_hover_text("Reset current scope sliders to defaults")
                    .clicked()
                {
                    state.reset_visible_tuning();
                    actions.publish_hot = true;
                    actions.apply_cold_now = true;
                    actions.interacted = true;
                }

                ui.add_space(4.0);
                let mut ov_on = state.config.drivetrain_overrides_enabled;
                if toggle_switch(ui, p, &mut ov_on).changed() {
                    state.config.drivetrain_overrides_enabled = ov_on;
                    if !ov_on {
                        state.tuning_scope = TuningScope::Global;
                    }
                    actions.publish_hot = true;
                    actions.apply_cold_now = true;
                    actions.interacted = true;
                }
                ui.label(
                    egui::RichText::new(s.lbl_drivetrain_overrides)
                        .size(10.5)
                        .color(p.text_secondary),
                );
            });
        });

        // ── Per-Drivetrain Scope Selector (shown when overrides enabled) ─────
        if state.config.drivetrain_overrides_enabled {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for scope in [
                    TuningScope::Global,
                    TuningScope::Rwd,
                    TuningScope::Awd,
                    TuningScope::Fwd,
                ] {
                    let has_ov = match scope {
                        TuningScope::Global => false,
                        TuningScope::Rwd => state.config.rwd_override.is_some(),
                        TuningScope::Awd => state.config.awd_override.is_some(),
                        TuningScope::Fwd => state.config.fwd_override.is_some(),
                    };
                    let base = scope.label(s.scope_global);
                    let label = if has_ov {
                        format!("{base} *")
                    } else {
                        base.to_string()
                    };
                    if chip_button(ui, p, state.tuning_scope == scope, &label).clicked() {
                        state.tuning_scope = scope;
                        actions.interacted = true;
                    }
                }

                if state.tuning_scope != TuningScope::Global && state.scope_has_override() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("Clear").size(10.0).color(p.text_muted),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            state.clear_scope_override();
                            actions.publish_hot = true;
                            actions.apply_cold_now = true;
                            actions.interacted = true;
                        }
                    });
                }
            });
        }

        ui.add_space(6.0);

        // ── Presets Strip ───────────────────────────────────────────────────
        let preset_names: Vec<String> = state
            .config
            .presets
            .iter()
            .map(|pr| pr.name.clone())
            .collect();
        let active_name = state.config.active_preset.clone();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for name in &preset_names {
                let selected = state.tuning_scope == TuningScope::Global && active_name == *name;
                if chip_button(ui, p, selected, name).clicked() {
                    state.apply_preset(name);
                    actions.publish_hot = true;
                    actions.apply_cold_now = true;
                    actions.interacted = true;
                }
            }

            if chip_button(ui, p, state.preset_save_open, s.btn_save_preset).clicked() {
                state.preset_save_open = !state.preset_save_open;
                actions.interacted = true;
            }
        });

        // Inline save / delete preset drawer
        if state.preset_save_open {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_preset_name)
                        .hint_text("Preset name...")
                        .desired_width(170.0),
                );
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(s.btn_apply)
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        )
                        .fill(p.accent_soft)
                        .stroke(stroke(1.0, p.accent))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    let name = state.new_preset_name.clone();
                    if state.save_current_preset(&name) {
                        state.new_preset_name.clear();
                        state.preset_save_open = false;
                        state.set_toast(format!("Saved preset \"{name}\""), false);
                        actions.apply_cold_now = true;
                    } else {
                        state.set_toast("Enter a valid preset name (1-32 chars)", true);
                    }
                    actions.interacted = true;
                }

                if state.config.presets.len() > 1
                    && ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(s.btn_remove)
                                    .size(10.5)
                                    .color(p.crimson),
                            )
                            .fill(p.crimson_soft)
                            .stroke(stroke(1.0, p.crimson))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .on_hover_text("Delete currently active preset")
                        .clicked()
                {
                    let target = state.config.active_preset.clone();
                    if state.delete_preset(&target) {
                        state.set_toast(format!("Deleted preset \"{target}\""), false);
                        actions.apply_cold_now = true;
                    }
                    actions.interacted = true;
                }
            });
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);

        // ── 4 Primary Decoupled Virtual FFB Sliders ─────────────────────────
        let mut tuning = state.visible_tuning();
        let mut changed = false;

        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_self_align,
            s.tip_self_align,
            &mut tuning.self_align,
            SELF_ALIGN_MIN..=SELF_ALIGN_MAX,
            SELF_ALIGN_DEFAULT,
            "%",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_yaw_damping,
            s.tip_yaw_damping,
            &mut tuning.yaw_damping,
            YAW_DAMPING_MIN..=YAW_DAMPING_MAX,
            YAW_DAMPING_DEFAULT,
            "%",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_wheel_weight,
            s.tip_wheel_weight,
            &mut tuning.wheel_weight,
            WHEEL_WEIGHT_MIN..=WHEEL_WEIGHT_MAX,
            WHEEL_WEIGHT_DEFAULT,
            "%",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_game_dz,
            s.tip_game_dz,
            &mut tuning.game_dz,
            GAME_DZ_MIN..=GAME_DZ_MAX,
            GAME_DZ_DEFAULT,
            "%",
            0,
        );
        ui.label(
            egui::RichText::new(s.hint_game_dz)
                .size(10.0)
                .color(p.text_muted),
        );

        if changed {
            tuning.sanitize();
            *state.visible_tuning_mut() = tuning;
            actions.publish_hot = true;
            actions.mark_cold_dirty = true;
            actions.interacted = true;
        }
    });
}

/// Reusable sleek slider row with hover tooltip, tabular value badge, and double-click reset.
#[allow(clippy::too_many_arguments)]
pub fn ffb_slider_row(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    tooltip: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    decimals: usize,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let lbl_resp = ui
            .allocate_ui_with_layout(
                Vec2::new(124.0, 20.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(label).size(11.5).color(p.text_primary),
                        )
                        .sense(egui::Sense::click()),
                    )
                },
            )
            .inner
            .on_hover_text(format!("{tooltip}\n\n(Double-click label to reset)"));

        if lbl_resp.double_clicked() {
            *value = default_val;
            changed = true;
        }

        let val_w = 60.0;
        let slider_w = (ui.available_width() - val_w - 10.0).max(90.0);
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
            format!("{:.decimals$}{suffix}", *value)
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(mono_text(formatted, 11.5, p.accent).strong());
        });
    });
    changed
}
