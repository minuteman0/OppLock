//! Top brand header, segmented tab bar, master FFB switch, live status pills,
//! contextual bad-launch-order banner, and transient toast strip.

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, Sense, Ui, Vec2};
use opplock_core::InputBackend;
use opplock_engine::{ForzaTitle, UiSnapshot};

use crate::state::{PrivilegeAction, UiActions, UiState, UiTab, primary_heal_action};
use crate::theme::{
    Palette, paint_brand_mark, segmented_button_sized, status_pill, stroke, well_frame,
};

/// Renders the persistent top header, live status pills, bad-launch-order banner, and toasts.
pub fn show_header(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();

    // ── Row 1: Brand + Segmented Tabs + Master FFB Switch ───────────────────
    ui.horizontal(|ui| {
        // Brand mark & title
        let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
        paint_brand_mark(ui.painter(), logo_rect, p, state.config.enabled);

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(
                    egui::RichText::new("OPPLOCK")
                        .size(14.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    egui::RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .size(10.0)
                        .color(p.text_muted),
                );
                if snap.is_admin {
                    badge_tag(ui, p.amber_soft, p.amber, "ADMIN");
                }
                if state.dry_run {
                    badge_tag(ui, p.accent_soft, p.accent, "DRY");
                }
                if state.synthetic {
                    badge_tag(ui, p.accent_soft, p.violet, "SIM");
                }
            });
        });

        // Right-aligned Master FFB Pill Switch
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let enabled = state.config.enabled;
            let (fill, text_col, border, label) = if enabled {
                (
                    p.emerald_soft,
                    p.emerald,
                    stroke(1.2, p.emerald),
                    s.ffb_active,
                )
            } else {
                (
                    p.bg_well,
                    p.text_muted,
                    stroke(1.0, p.border_strong),
                    s.ffb_bypass,
                )
            };

            let resp = ui.add(
                egui::Button::new(
                    egui::RichText::new(label)
                        .size(11.0)
                        .strong()
                        .color(text_col),
                )
                .fill(fill)
                .stroke(border)
                .corner_radius(CornerRadius::same(100)),
            );
            if resp.clicked() {
                state.config.enabled = !state.config.enabled;
                actions.publish_hot = true;
                actions.apply_cold_now = true;
                actions.interacted = true;
            }
        });
    });

    ui.add_space(4.0);

    // ── Row 2: Segmented Tab Switcher (Compact 28px Full-Width Rail) ────────
    well_frame(p).inner_margin(Margin::same(3)).show(ui, |ui| {
        let gap = 4.0_f32;
        let tab_w = ((ui.available_width() - gap * 2.0) / 3.0).max(72.0);
        let tab_size = Vec2::new(tab_w, 26.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (tab, label) in [
                (UiTab::Drive, s.tab_drive),
                (UiTab::Settings, s.tab_settings),
                (UiTab::Diagnostics, s.tab_diagnostics),
            ] {
                if segmented_button_sized(ui, p, state.tab == tab, label, tab_size).clicked() {
                    state.tab = tab;
                    actions.interacted = true;
                }
            }
        });
    });

    ui.add_space(4.0);

    // ── Row 3: Live Status Pill Strip ───────────────────────────────────────
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

        // 1. Forza Game pill
        let (game_dot, game_fill, game_label, game_tip) = if snap.game_running {
            let title = snap.game_title.map_or("Forza", ForzaTitle::short_label);
            (
                p.emerald,
                p.emerald_soft,
                title,
                "Forza Horizon process detected",
            )
        } else {
            (
                p.text_muted,
                p.bg_card,
                s.status_waiting_game,
                "Launch Forza Horizon to start driving",
            )
        };
        status_pill(ui, p, game_dot, game_fill, game_label, game_tip);

        // 2. Telemetry UDP pill
        let (udp_dot, udp_fill, udp_text, udp_tip) = if snap.telemetry_alive {
            (
                p.emerald,
                p.emerald_soft,
                format!("{} :{}", s.status_udp_live, snap.udp_port),
                format!("Receiving Forza telemetry ({} packets)", snap.udp_packets),
            )
        } else if snap.in_menu {
            (
                p.amber,
                p.amber_soft,
                format!("{} :{}", s.status_udp_menu, snap.udp_port),
                "Forza is in menus/pause — virtual pad held menu-neutral".to_string(),
            )
        } else {
            (
                p.text_muted,
                p.bg_card,
                format!("{} :{}", s.status_udp_idle, snap.udp_port),
                format!("Listening on UDP port {}", snap.udp_port),
            )
        };
        status_pill(ui, p, udp_dot, udp_fill, &udp_text, &udp_tip);

        // 3. Physical Controller pill
        let (pad_dot, pad_fill, pad_text, pad_tip) = if snap.pad_connected {
            let label = match (snap.pad_backend, snap.pad_slot) {
                (Some(InputBackend::XInput), Some(slot)) => format!("XInput #{slot}"),
                (Some(InputBackend::Hid), _) => "Native HID".to_string(),
                _ => "Pad Connected".to_string(),
            };
            let vigem_info = if snap.vigem_connected {
                snap.vigem_slot
                    .map_or_else(|| "ViGEm active".to_string(), |s| format!("ViGEm #{s}"))
            } else if state.dry_run {
                "Dry-run mode".to_string()
            } else {
                "ViGEmBus unavailable".to_string()
            };
            (p.emerald, p.emerald_soft, label, vigem_info)
        } else {
            (
                p.amber,
                p.amber_soft,
                s.status_pad_none.to_string(),
                "Connect an Xbox, DualShock 4, or DualSense controller".to_string(),
            )
        };
        status_pill(ui, p, pad_dot, pad_fill, &pad_text, &pad_tip);

        // 4. HidHide pill
        let (hh_dot, hh_fill, hh_text, hh_tip) = if snap.hidhide_active {
            (
                p.emerald,
                p.emerald_soft,
                s.status_hidhide_cloaked,
                "Physical pad hidden from Forza; full passthrough active",
            )
        } else if !state.config.auto_hide {
            (
                p.text_muted,
                p.bg_card,
                s.status_hidhide_off,
                "Auto-hide disabled in Settings",
            )
        } else if snap.hidhide_available {
            (
                p.amber,
                p.amber_soft,
                s.status_hidhide_off,
                "HidHide driver ready — waiting for a physical controller",
            )
        } else {
            (
                p.text_muted,
                p.bg_card,
                s.status_hidhide_missing,
                "HidHide driver not detected; running in shared-pad mode",
            )
        };
        status_pill(ui, p, hh_dot, hh_fill, hh_text, hh_tip);
    });

    // ── Non-blocking Late Cloaking Banner ───────────────────────────────────
    if snap.cloak_applied_after_game {
        ui.add_space(6.0);
        Frame::NONE
            .fill(p.amber_soft)
            .stroke(stroke(1.0, p.amber))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(s.banner_late_cloak_title)
                            .size(12.0)
                            .strong()
                            .color(p.amber),
                    );
                    ui.label(
                        egui::RichText::new(s.banner_late_cloak_desc)
                            .size(11.0)
                            .color(p.text_primary),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if snap.heal_in_progress {
                            ui.spinner();
                            ui.label(egui::RichText::new(s.healing_usb).size(11.0).color(p.amber));
                        } else {
                            let primary = primary_heal_action(snap.is_admin);
                            let primary_label = match primary {
                                PrivilegeAction::HealUsbInPlace => s.btn_heal_usb_now,
                                _ => s.btn_elevate_heal_usb,
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(primary_label)
                                            .size(11.0)
                                            .strong()
                                            .color(Color32::from_rgb(12, 16, 22)),
                                    )
                                    .fill(p.amber)
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                actions.privilege_action = Some(primary);
                                actions.interacted = true;
                            }

                            if !snap.is_admin
                                && ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(s.btn_relaunch_admin)
                                                .size(11.0)
                                                .color(p.text_primary),
                                        )
                                        .fill(p.bg_card)
                                        .stroke(stroke(1.0, p.border_strong))
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                            {
                                actions.privilege_action =
                                    Some(PrivilegeAction::RelaunchElevatedAutoHeal);
                                actions.interacted = true;
                            }
                        }
                    });
                });
            });
    }

    // ── Transient Toast Notification ────────────────────────────────────────
    if let Some(toast) = &state.toast {
        ui.add_space(5.0);
        let (fill, border_col, text_col) = if toast.is_error {
            (p.crimson_soft, p.crimson, p.crimson)
        } else {
            (p.accent_soft, p.accent, p.accent)
        };
        Frame::NONE
            .fill(fill)
            .stroke(stroke(1.0, border_col))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&toast.message)
                            .size(11.0)
                            .strong()
                            .color(text_col),
                    );
                });
            });
    }
}

fn badge_tag(ui: &mut Ui, fill: Color32, fg: Color32, text: &str) {
    Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(9.5).strong().color(fg));
        });
}
