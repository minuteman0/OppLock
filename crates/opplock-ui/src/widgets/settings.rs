//! Categorized `Settings` tab covering Real-Time Loop (`Hz` & `PacingMode`),
//! Forza UDP retuning, Controller/HidHide/Yield/Rumble, Advanced FFB Dynamics,
//! Companion Apps whitelist, Appearance/Scale/Language, Maintenance, and Kernel Drivers.

use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Ui, Vec2};
use opplock_core::constants::{
    BRAKE_RELEASE_DEFAULT, BRAKE_RELEASE_MAX, BRAKE_RELEASE_MIN, CONTROL_HZ_STEPS,
    DRIVER_GRIP_DEFAULT, DRIVER_GRIP_MAX, DRIVER_GRIP_MIN, LEAD_TIME_MS_DEFAULT, LEAD_TIME_MS_MAX,
    LEAD_TIME_MS_MIN, MIN_SPEED_DEFAULT, MIN_SPEED_MAX, MIN_SPEED_MIN, RUMBLE_STRENGTH_DEFAULT,
    RUMBLE_STRENGTH_MAX, RUMBLE_STRENGTH_MIN, SPEED_SENS_DEFAULT, SPEED_SENS_MAX, SPEED_SENS_MIN,
    STEER_EXPO_DEFAULT, STEER_EXPO_MAX, STEER_EXPO_MIN, TRIGGER_HAPTICS_STRENGTH_DEFAULT,
    TRIGGER_HAPTICS_STRENGTH_MAX, TRIGGER_HAPTICS_STRENGTH_MIN, UI_SCALE_DEFAULT, UI_SCALE_MAX,
    UI_SCALE_MIN, XINPUT_A, XINPUT_B, XINPUT_LB, XINPUT_RB, XINPUT_X, XINPUT_Y,
};
use opplock_core::{AppConfig, InputBackend, PacingMode, SharedPadPolicy, ThemeMode};
use opplock_engine::UiSnapshot;

use crate::i18n::Language;
use crate::state::{UiActions, UiState};
use crate::theme::{
    Palette, card_frame, chip_button, mono_text, section_title, segmented_button, stroke,
    toggle_switch, well_frame,
};
use crate::widgets::controls::ffb_slider_row;
use crate::widgets::tiles::show_hardware_and_drivers_card;

/// Renders the complete `Settings` tab.
pub fn show_settings_tab(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    // ── 1. Real-Time Control Loop (Live Hz + PacingMode) ────────────────────
    show_realtime_loop_card(ui, p, state, actions);
    ui.add_space(8.0);

    // ── 2. Telemetry & UDP Port Live Retune ─────────────────────────────────
    show_telemetry_udp_card(ui, p, state, snap, actions);
    ui.add_space(8.0);

    // ── 3. Controller, HidHide, Yield Mode & Rumble ─────────────────────────
    show_controller_rumble_card(ui, p, state, snap, actions);
    ui.add_space(8.0);

    // ── 4. Advanced FFB Dynamics ────────────────────────────────────────────
    show_advanced_ffb_card(ui, p, state, actions);
    ui.add_space(8.0);

    // ── 5. HidHide Application Allowlist ────────────────────────────────────
    show_hidhide_allowlist_card(ui, p, state, actions);
    ui.add_space(8.0);

    // ── 6. Appearance & Language ────────────────────────────────────────────
    show_appearance_card(ui, p, state, actions);
    ui.add_space(8.0);

    // ── 7. Debug CSV & Maintenance ──────────────────────────────────────────
    show_maintenance_card(ui, p, state, actions);
    ui.add_space(8.0);

    // ── 8. Privileges & Kernel Drivers ──────────────────────────────────────
    let s = state.strings();
    show_hardware_and_drivers_card(ui, p, s, &state.driver_probe, snap, actions);
}

fn show_realtime_loop_card(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_realtime_loop, Some("Live — zero restart"));
        ui.add_space(6.0);

        // Control Hz segmented bar
        ui.horizontal(|ui| {
            left_label(ui, p, 112.0, s.lbl_control_hz);
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for hz in CONTROL_HZ_STEPS {
                            let selected = state.config.control_hz == hz;
                            if segmented_button(ui, p, selected, &format!("{hz} Hz")).clicked()
                                && !selected
                            {
                                state.config.control_hz = hz;
                                actions.set_loop_timing = Some((hz, state.config.pacing_mode));
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });
        });

        ui.add_space(5.0);

        // PacingMode segmented bar
        ui.horizontal(|ui| {
            left_label(ui, p, 112.0, s.lbl_pacing_mode);
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (mode, label) in [
                            (PacingMode::Eco, "Eco (0 us)"),
                            (PacingMode::Balanced, "Balanced (150 us)"),
                            (PacingMode::Ultra, "Ultra (500 us)"),
                        ] {
                            let selected = state.config.pacing_mode == mode;
                            if segmented_button(ui, p, selected, label).clicked() && !selected {
                                state.config.pacing_mode = mode;
                                actions.set_loop_timing = Some((state.config.control_hz, mode));
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });
        });

        ui.add_space(4.0);
        let tip = match state.config.pacing_mode {
            PacingMode::Eco => s.tip_pacing_eco,
            PacingMode::Balanced => s.tip_pacing_balanced,
            PacingMode::Ultra => s.tip_pacing_ultra,
        };
        ui.label(egui::RichText::new(tip).size(10.5).color(p.text_muted));
    });
}

fn show_telemetry_udp_card(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(
            ui,
            p,
            s.sec_telemetry_udp,
            Some(&format!("Active :{}", snap.udp_port)),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.lbl_udp_port)
                    .size(11.5)
                    .color(p.text_primary),
            );
            let edit = ui.add(
                egui::TextEdit::singleline(&mut state.udp_port_draft)
                    .desired_width(82.0)
                    .font(egui::TextStyle::Monospace),
            );
            let submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if submit
                || ui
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
                match state.apply_udp_port_draft() {
                    Ok(port) => {
                        actions.set_udp_port = Some(port);
                        actions.apply_cold_now = true;
                        state.set_toast(format!("UDP listener retuned to port {port}"), false);
                    }
                    Err(msg) => {
                        state.set_toast(msg, true);
                    }
                }
                actions.interacted = true;
            }
        });

        ui.add_space(3.0);
        ui.label(
            egui::RichText::new(s.hint_forza_udp)
                .size(10.5)
                .color(p.text_muted),
        );
    });
}

fn show_controller_rumble_card(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_controller_rumble, None);
        ui.add_space(6.0);

        // Rumble Passthrough toggle + live motor preview
        ui.horizontal(|ui| {
            let mut rumble_on = state.config.rumble;
            if toggle_switch(ui, p, &mut rumble_on).changed() {
                state.config.rumble = rumble_on;
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
            ui.label(
                egui::RichText::new(s.lbl_rumble_passthrough)
                    .size(11.5)
                    .color(p.text_primary),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                paint_rumble_preview(ui, p, snap.pad_rumble_left, snap.pad_rumble_right);
            });
        });

        // Rumble Strength slider (0-100%)
        let mut rumble_str = state.config.rumble_strength;
        if ui
            .add_enabled_ui(state.config.rumble, |ui| {
                ffb_slider_row(
                    ui,
                    p,
                    s.lbl_rumble_strength,
                    s.tip_rumble_strength,
                    &mut rumble_str,
                    RUMBLE_STRENGTH_MIN..=RUMBLE_STRENGTH_MAX,
                    RUMBLE_STRENGTH_DEFAULT,
                    "%",
                    0,
                )
            })
            .inner
        {
            state.config.rumble_strength = rumble_str;
            actions.publish_hot = true;
            actions.mark_cold_dirty = true;
            actions.interacted = true;
        }

        ui.add_space(4.0);

        // Trigger Haptics toggle + live LT/RT preview
        ui.horizontal(|ui| {
            let mut trig_on = state.config.trigger_haptics;
            if toggle_switch(ui, p, &mut trig_on).changed() {
                state.config.trigger_haptics = trig_on;
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
            ui.label(
                egui::RichText::new(s.lbl_trigger_haptics)
                    .size(11.5)
                    .color(p.text_primary),
            )
            .on_hover_text(s.tip_trigger_haptics);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                paint_trigger_preview(ui, p, snap.pad_trigger_left, snap.pad_trigger_right);
            });
        });

        // Trigger Haptics Strength slider (0-100%)
        let mut trig_str = state.config.trigger_haptics_strength;
        if ui
            .add_enabled_ui(state.config.trigger_haptics, |ui| {
                ffb_slider_row(
                    ui,
                    p,
                    s.lbl_trigger_haptics_strength,
                    s.tip_trigger_haptics_strength,
                    &mut trig_str,
                    TRIGGER_HAPTICS_STRENGTH_MIN..=TRIGGER_HAPTICS_STRENGTH_MAX,
                    TRIGGER_HAPTICS_STRENGTH_DEFAULT,
                    "%",
                    0,
                )
            })
            .inner
        {
            state.config.trigger_haptics_strength = trig_str;
            actions.publish_hot = true;
            actions.mark_cold_dirty = true;
            actions.interacted = true;
        }

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        // Auto-Hide (HidHide)
        ui.horizontal(|ui| {
            let mut auto_hide = state.config.auto_hide;
            if toggle_switch(ui, p, &mut auto_hide).changed() {
                state.config.auto_hide = auto_hide;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
            ui.label(
                egui::RichText::new(s.lbl_auto_hide)
                    .size(11.5)
                    .color(p.text_primary),
            )
            .on_hover_text(s.tip_auto_hide);
        });

        ui.add_space(4.0);

        // Input Backend (XInput vs Native HID)
        ui.horizontal(|ui| {
            left_label(ui, p, 124.0, s.lbl_input_backend);
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (backend, label) in [
                            (InputBackend::XInput, "XInput (Xbox)"),
                            (InputBackend::Hid, "Native HID (DS4 / DualSense)"),
                        ] {
                            let selected = state.config.input_backend == backend;
                            if segmented_button(ui, p, selected, label).clicked() && !selected {
                                state.config.input_backend = backend;
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });
        });

        ui.add_space(4.0);

        // Uncloaked Shared Pad Policy
        ui.horizontal(|ui| {
            left_label(ui, p, 124.0, s.lbl_shared_policy);
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (policy, label) in [
                            (SharedPadPolicy::SteerOnly, "Steer Only"),
                            (SharedPadPolicy::ForwardSelected, "Selected"),
                            (SharedPadPolicy::ForwardUnconditional, "Always"),
                        ] {
                            let selected = state.config.shared_pad_policy == policy;
                            if segmented_button(ui, p, selected, label).clicked() && !selected {
                                state.config.shared_pad_policy = policy;
                                actions.publish_hot = true;
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });
        });

        if state.config.shared_pad_policy != SharedPadPolicy::SteerOnly {
            ui.add_space(4.0);

            // Uncloaked Passthrough Buttons chips
            ui.horizontal_wrapped(|ui| {
                left_label(ui, p, 124.0, s.lbl_passthrough_buttons);
                for (mask, name) in [
                    (XINPUT_A, "A (Hbrk)"),
                    (XINPUT_LB, "LB (Clutch)"),
                    (XINPUT_B, "B"),
                    (XINPUT_X, "X"),
                    (XINPUT_Y, "Y"),
                    (XINPUT_RB, "RB"),
                ] {
                    let active = (state.config.passthrough_mask & mask) != 0;
                    if chip_button(ui, p, active, name).clicked() {
                        state.config.passthrough_mask ^= mask;
                        actions.publish_hot = true;
                        actions.apply_cold_now = true;
                        actions.interacted = true;
                    }
                }
            });
        }
    });
}

fn show_advanced_ffb_card(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_advanced_ffb, Some("Double-click to reset"));
        ui.add_space(6.0);

        let mut tuning = state.visible_tuning();
        let mut changed = false;

        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_driver_grip,
            s.tip_driver_grip,
            &mut tuning.driver_grip,
            DRIVER_GRIP_MIN..=DRIVER_GRIP_MAX,
            DRIVER_GRIP_DEFAULT,
            "%",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_min_speed,
            s.tip_min_speed,
            &mut tuning.min_speed,
            MIN_SPEED_MIN..=MIN_SPEED_MAX,
            MIN_SPEED_DEFAULT,
            " km/h",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_lead_time,
            s.tip_lead_time,
            &mut tuning.lead_time_ms,
            LEAD_TIME_MS_MIN..=LEAD_TIME_MS_MAX,
            LEAD_TIME_MS_DEFAULT,
            " ms",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_brake_release,
            s.tip_brake_release,
            &mut tuning.brake_release,
            BRAKE_RELEASE_MIN..=BRAKE_RELEASE_MAX,
            BRAKE_RELEASE_DEFAULT,
            "%",
            0,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_steer_expo,
            s.tip_steer_expo,
            &mut tuning.steer_expo,
            STEER_EXPO_MIN..=STEER_EXPO_MAX,
            STEER_EXPO_DEFAULT,
            "x",
            2,
        );
        changed |= ffb_slider_row(
            ui,
            p,
            s.lbl_speed_sens,
            s.tip_speed_sens,
            &mut tuning.speed_sens,
            SPEED_SENS_MIN..=SPEED_SENS_MAX,
            SPEED_SENS_DEFAULT,
            "%",
            0,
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

fn show_hidhide_allowlist_card(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_hidhide_allowlist, None);
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(s.hint_hidhide_allowlist)
                .size(10.5)
                .color(p.text_muted),
        );
        ui.add_space(5.0);

        ui.horizontal(|ui| {
            let w = (ui.available_width() - 68.0).max(160.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut state.allowlist_draft)
                    .hint_text(r"C:\Program Files\...\app.exe")
                    .desired_width(w),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (enter
                || ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(s.btn_add)
                                .size(11.0)
                                .strong()
                                .color(p.accent),
                        )
                        .fill(p.accent_soft)
                        .stroke(stroke(1.0, p.accent))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked())
                && state.add_allowlisted_app()
            {
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
        });

        let mut remove_idx: Option<usize> = None;
        for (idx, path) in state.config.hidhide_allowlist.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(mono_text(path, 10.5, p.text_secondary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(s.btn_remove)
                                    .size(10.0)
                                    .color(p.crimson),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        remove_idx = Some(idx);
                    }
                });
            });
        }
        if let Some(idx) = remove_idx {
            state.remove_allowlisted_app(idx);
            actions.apply_cold_now = true;
            actions.interacted = true;
        }
    });
}

fn show_appearance_card(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_appearance, None);
        ui.add_space(6.0);

        // Theme + Language row
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.lbl_theme)
                    .size(11.5)
                    .color(p.text_primary),
            );
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for (mode, label) in [
                            (ThemeMode::Dark, s.theme_dark),
                            (ThemeMode::Light, s.theme_light),
                        ] {
                            let selected = state.config.theme == mode;
                            if segmented_button(ui, p, selected, label).clicked() && !selected {
                                state.config.theme = mode;
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });

            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(s.lbl_language)
                    .size(11.5)
                    .color(p.text_primary),
            );
            let cur_lang = state.language();
            well_frame(p)
                .inner_margin(egui::Margin::same(2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        for lang in [Language::En, Language::PtBr] {
                            let selected = cur_lang == lang;
                            if segmented_button(ui, p, selected, lang.label()).clicked()
                                && !selected
                            {
                                state.set_language(lang);
                                actions.apply_cold_now = true;
                                actions.interacted = true;
                            }
                        }
                    });
                });
        });

        ui.add_space(6.0);

        // UI Scale slider
        let mut scale = state.config.ui_scale;
        if ffb_slider_row(
            ui,
            p,
            s.lbl_ui_scale,
            "Adjusts interface zoom factor without affecting Windows DPI awareness.",
            &mut scale,
            UI_SCALE_MIN..=UI_SCALE_MAX,
            UI_SCALE_DEFAULT,
            "x",
            2,
        ) {
            state.config.ui_scale = scale;
            actions.mark_cold_dirty = true;
            actions.interacted = true;
        }
    });
}

fn show_maintenance_card(ui: &mut Ui, p: &Palette, state: &mut UiState, actions: &mut UiActions) {
    let s = state.strings();
    card_frame(p).show(ui, |ui| {
        section_title(ui, p, s.sec_maintenance, None);
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            let mut csv = state.config.debug_csv;
            if toggle_switch(ui, p, &mut csv).changed() {
                state.config.debug_csv = csv;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
            ui.label(
                egui::RichText::new(s.lbl_debug_csv)
                    .size(11.5)
                    .color(p.text_primary),
            )
            .on_hover_text(
                "Streams per-tick FFB physics telemetry to %APPDATA%\\OppLock\\debug_trace.csv",
            );
        });

        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if secondary_action_btn(ui, p, s.btn_reset_ffb).clicked() {
                actions.reset_ffb = true;
                actions.interacted = true;
            }
            if secondary_action_btn(ui, p, s.btn_reset_odo).clicked() {
                actions.reset_odometer = true;
                actions.interacted = true;
            }
            if secondary_action_btn(ui, p, s.btn_save_now).clicked() {
                actions.save_settings_now = true;
                actions.interacted = true;
            }
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(s.btn_restore_defaults)
                            .size(11.0)
                            .color(p.crimson),
                    )
                    .fill(p.crimson_soft)
                    .stroke(stroke(1.0, p.crimson))
                    .corner_radius(CornerRadius::same(6)),
                )
                .clicked()
            {
                let window = state.config.window;
                let odo = state.config.odometer_m;
                state.config = AppConfig {
                    window,
                    odometer_m: odo,
                    ..AppConfig::default()
                };
                state.udp_port_draft = state.config.udp_port.to_string();
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.set_loop_timing = Some((state.config.control_hz, state.config.pacing_mode));
                actions.set_udp_port = Some(state.config.udp_port);
                state.set_toast("Restored default settings", false);
                actions.interacted = true;
            }
        });
    });
}

fn left_label(ui: &mut Ui, p: &Palette, width: f32, text: &str) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 22.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(egui::RichText::new(text).size(11.5).color(p.text_primary));
        },
    );
}

fn secondary_action_btn(ui: &mut Ui, p: &Palette, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.0).color(p.text_primary))
            .fill(p.bg_well)
            .stroke(stroke(1.0, p.border_strong))
            .corner_radius(CornerRadius::same(6)),
    )
}

fn paint_rumble_preview(ui: &mut Ui, p: &Palette, left: u8, right: u8) {
    let lf = f32::from(left) / 255.0;
    let rf = f32::from(right) / 255.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        mini_motor_bar(ui, p, "R", rf, p.amber);
        mini_motor_bar(ui, p, "L", lf, p.accent);
    });
}

fn paint_trigger_preview(ui: &mut Ui, p: &Palette, left_trigger: u8, right_trigger: u8) {
    let ltf = f32::from(left_trigger) / 255.0;
    let rtf = f32::from(right_trigger) / 255.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        mini_motor_bar(ui, p, "RT", rtf, p.emerald);
        mini_motor_bar(ui, p, "LT", ltf, p.crimson);
    });
}

fn mini_motor_bar(ui: &mut Ui, p: &Palette, tag: &str, frac: f32, col: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 7.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(3), p.bg_well);
        if frac > 0.01 {
            let fill = Rect::from_min_max(
                rect.min,
                Pos2::new(
                    rect.left() + rect.width() * frac.clamp(0.0, 1.0),
                    rect.bottom(),
                ),
            );
            painter.rect_filled(fill, CornerRadius::same(3), col);
        }
    }
    ui.label(mono_text(tag, 9.5, p.text_muted));
}
