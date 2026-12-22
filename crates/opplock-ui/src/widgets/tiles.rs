//! Live telemetry tiles (Drift, Speed/RPM/Gear, Drift Odometer), Current Car strip,
//! compact real-time footer, full Diagnostics view, and async Kernel Driver card.

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, Pos2, Rect, Sense, Ui, Vec2};
use opplock_core::{Drivetrain, InputBackend, class_name};
use opplock_engine::{DriverStatus, LatencyHistogram, UiSnapshot};

use crate::i18n::Strings;
use crate::state::{
    AsyncDriverProbe, PrivilegeAction, UiActions, UiState, UiTab, format_distance, format_gear,
    format_latency_ns, primary_heal_action,
};
use crate::theme::{
    Palette, card_frame, forza_class_color, lerp_color, mono_text, section_title, stroke,
    well_frame,
};

/// Renders the 3 live telemetry KPI tiles + Current Car strip on the `Drive` tab.
pub fn show_telemetry_tiles(
    ui: &mut Ui,
    p: &Palette,
    state: &UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();

    // ── 3 Balanced Telemetry Tiles ──────────────────────────────────────────
    ui.columns(3, |cols| {
        // Tile 1: Drift Angle + Peak + Transitions
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(74.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(s.tile_drift_angle.to_uppercase())
                        .size(9.5)
                        .strong()
                        .color(p.text_muted),
                );
                if snap.drift.active {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dir = match snap.drift.direction.cmp(&0) {
                            std::cmp::Ordering::Greater => "R",
                            std::cmp::Ordering::Less => "L",
                            std::cmp::Ordering::Equal => "",
                        };
                        ui.label(mono_text(format!("DRIFT {dir}"), 9.5, p.amber).strong());
                    });
                }
            });

            let angle_col = if snap.drift.active {
                p.amber
            } else {
                p.text_primary
            };
            ui.label(
                mono_text(
                    format!("{:+5.1}°", snap.drift.current_angle_deg),
                    22.0,
                    angle_col,
                )
                .strong(),
            );

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(mono_text(
                    format!("{} {:4.1}°", s.tile_peak, snap.drift.peak_angle_deg),
                    10.0,
                    p.text_secondary,
                ));
                ui.label(mono_text(
                    format!("{} {}", s.tile_transitions, snap.drift.transitions),
                    10.0,
                    p.text_muted,
                ));
            });
        });

        // Tile 2: Speed + Gear Badge + Live RPM Gradient Bar
        card_frame(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(74.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(s.tile_speed_rpm.to_uppercase())
                        .size(9.5)
                        .strong()
                        .color(p.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let gear_str = if snap.telemetry_receiving {
                        format_gear(snap.gear)
                    } else {
                        "-"
                    };
                    Frame::NONE
                        .fill(p.accent_soft)
                        .stroke(stroke(1.0, p.accent))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 0))
                        .show(ui, |ui| {
                            ui.label(mono_text(gear_str, 11.0, p.accent).strong());
                        });
                });
            });

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(
                    mono_text(format!("{:3.0}", snap.speed_kmh), 22.0, p.text_primary).strong(),
                );
                ui.label(egui::RichText::new("km/h").size(10.5).color(p.text_muted));
            });

            let rpm_frac = if snap.rpm_top > 100.0 {
                (snap.rpm / snap.rpm_top).clamp(0.0, 1.0)
            } else {
                0.0
            };
            paint_rpm_bar(ui, p, rpm_frac);
        });

        // Tile 3: Drift Odometer + Current Run + Quick Reset
        card_frame(p).show(&mut cols[2], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(74.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(s.tile_odometer.to_uppercase())
                        .size(9.5)
                        .strong()
                        .color(p.text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(s.btn_reset)
                                    .size(9.5)
                                    .color(p.text_muted),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Reset persistent drift odometer")
                        .clicked()
                    {
                        actions.reset_odometer = true;
                        actions.interacted = true;
                    }
                });
            });

            let odo_m = if snap.drift.odometer_m > 0.0 {
                snap.drift.odometer_m
            } else {
                state.config.odometer_m
            };
            ui.label(mono_text(format_distance(odo_m), 20.0, p.text_primary).strong());

            ui.label(mono_text(
                format!(
                    "{}: +{}",
                    s.tile_run,
                    format_distance(snap.drift.run_distance_m)
                ),
                10.0,
                if snap.drift.active {
                    p.emerald
                } else {
                    p.text_muted
                },
            ));
        });
    });

    ui.add_space(6.0);

    // ── Current Vehicle Strip ───────────────────────────────────────────────
    card_frame(p)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if snap.car_ordinal > 0 || !snap.car_name.is_empty() {
                    let cls_name = class_name(snap.car_class);
                    let cls_col = forza_class_color(snap.car_class);
                    Frame::NONE
                        .fill(cls_col)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                mono_text(
                                    format!("{cls_name} {}", snap.car_pi.max(0)),
                                    10.5,
                                    Color32::from_rgb(12, 16, 22),
                                )
                                .strong(),
                            );
                        });

                    let car_label = if snap.car_name.is_empty() {
                        format!("Vehicle #{}", snap.car_ordinal)
                    } else {
                        snap.car_name.as_str().to_string()
                    };
                    ui.label(
                        egui::RichText::new(car_label)
                            .size(12.5)
                            .strong()
                            .color(p.text_primary),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dt_label = snap.drivetrain.as_str();
                        let has_override = state.config.drivetrain_overrides_enabled
                            && match snap.drivetrain {
                                Drivetrain::Rwd => state.config.rwd_override.is_some(),
                                Drivetrain::Awd => state.config.awd_override.is_some(),
                                Drivetrain::Fwd => state.config.fwd_override.is_some(),
                                Drivetrain::Unknown => false,
                            };
                        let (fill, fg) = if has_override {
                            (p.accent_soft, p.accent)
                        } else {
                            (p.bg_well, p.text_secondary)
                        };
                        Frame::NONE
                            .fill(fill)
                            .stroke(stroke(1.0, p.border))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                let txt = if has_override {
                                    format!("{dt_label} *")
                                } else {
                                    dt_label.to_string()
                                };
                                ui.label(mono_text(txt, 10.5, fg).strong());
                            });
                    });
                } else {
                    ui.label(
                        egui::RichText::new(s.tile_no_car)
                            .size(11.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.label(
                        egui::RichText::new(format!("— {}", s.tile_waiting_udp_hint))
                            .size(10.5)
                            .color(p.text_muted),
                    );
                }
            });
        });
}

/// Compact clickable real-time telemetry/performance footer strip on the `Drive` tab.
pub fn show_compact_rt_strip(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let jitter_p999 = snap.jitter_hist.p999_ns();
    let compute_p99 = snap.compute_hist.p99_ns();
    let jitter_ok = jitter_p999 < 500_000 || snap.jitter_hist.count() == 0;

    let resp = well_frame(p)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let dot_col = if snap.dropped_ticks > 0 {
                    p.crimson
                } else if jitter_ok {
                    p.emerald
                } else {
                    p.amber
                };
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                ui.painter().circle_filled(dot_r.center(), 3.0, dot_col);

                let hz_text = if snap.actual_hz > 1.0 {
                    format!("{:.0}/{} Hz", snap.actual_hz, snap.target_hz)
                } else {
                    format!("{} Hz", snap.target_hz)
                };
                ui.label(mono_text(
                    format!(
                        "{hz_text} ({})  |  Compute p99 {}  |  Jitter p99.9 {}  |  Drops {}",
                        snap.pacing_mode.label(),
                        format_latency_ns(compute_p99),
                        format_latency_ns(jitter_p999),
                        snap.dropped_ticks
                    ),
                    10.0,
                    p.text_secondary,
                ));
            });
        })
        .response;

    if resp
        .interact(Sense::click())
        .on_hover_text("Click to open full Diagnostics")
        .clicked()
    {
        state.tab = UiTab::Diagnostics;
        actions.interacted = true;
    }
}

/// Renders the full `Diagnostics` tab (histograms, live FFB physics inspector, hardware & drivers).
pub fn show_diagnostics_tab(
    ui: &mut Ui,
    p: &Palette,
    state: &mut UiState,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    let s = state.strings();

    // ── Card 1: Real-Time Loop Performance & Latency Histograms ─────────────
    card_frame(p).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.sec_rt_performance.to_uppercase())
                    .size(10.5)
                    .strong()
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(s.btn_reset_hist)
                                .size(10.5)
                                .color(p.text_primary),
                        )
                        .fill(p.bg_well)
                        .stroke(stroke(1.0, p.border))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    actions.reset_histograms = true;
                    actions.interacted = true;
                }
            });
        });

        ui.add_space(6.0);

        // KPI Grid
        ui.columns(4, |cols| {
            diag_kpi(
                &mut cols[0],
                p,
                "LOOP RATE",
                &format!("{:.1} Hz", snap.actual_hz),
                &format!(
                    "Target {} Hz ({})",
                    snap.target_hz,
                    snap.pacing_mode.label()
                ),
                p.accent,
            );
            diag_kpi(
                &mut cols[1],
                p,
                "TICKS",
                &format!("{}", snap.tick_count),
                &format!("Dropped: {}", snap.dropped_ticks),
                if snap.dropped_ticks == 0 {
                    p.emerald
                } else {
                    p.crimson
                },
            );
            diag_kpi(
                &mut cols[2],
                p,
                "UDP PACKETS",
                &format!("{}", snap.udp_packets),
                &format!("Port :{}", snap.udp_port),
                p.text_primary,
            );
            diag_kpi(
                &mut cols[3],
                p,
                "RING DROPS",
                &format!("{}", snap.dropped_events),
                "SPSC overflow",
                if snap.dropped_events == 0 {
                    p.emerald
                } else {
                    p.amber
                },
            );
        });

        ui.add_space(8.0);
        paint_histogram_block(
            ui,
            p,
            "Compute Time (target < 20 us p99)",
            &snap.compute_hist,
            20_000,
            p.accent,
        );
        ui.add_space(6.0);
        paint_histogram_block(
            ui,
            p,
            "Frame-Pacing Jitter (target < 500 us p99.9)",
            &snap.jitter_hist,
            500_000,
            p.emerald,
        );
    });

    ui.add_space(8.0);

    // ── Card 2: Live Virtual FFB Physics Inspector ──────────────────────────
    card_frame(p).show(ui, |ui| {
        section_title(
            ui,
            p,
            s.sec_physics_inspector,
            Some("2nd-Order Mass-Spring-Damper"),
        );
        ui.add_space(6.0);

        ui.columns(3, |cols| {
            kv_mono(
                &mut cols[0],
                p,
                "raw_stick_x",
                &format!("{:+.4}", snap.raw_stick_x),
            );
            kv_mono(
                &mut cols[0],
                p,
                "wheel_theta",
                &format!("{:+.4}", snap.wheel_theta),
            );
            kv_mono(
                &mut cols[0],
                p,
                "wheel_omega",
                &format!("{:+.3} /s", snap.wheel_omega),
            );

            kv_mono(
                &mut cols[1],
                p,
                "tau_driver",
                &format!("{:+.3}", snap.tau_driver),
            );
            kv_mono(
                &mut cols[1],
                p,
                "tau_caster",
                &format!("{:+.3}", snap.tau_caster),
            );
            kv_mono(&mut cols[1], p, "tau_yaw", &format!("{:+.3}", snap.tau_yaw));

            kv_mono(
                &mut cols[2],
                p,
                "beta_pred",
                &format!("{:+.2}°", snap.beta_pred.to_degrees()),
            );
            kv_mono(
                &mut cols[2],
                p,
                "steer_out_i16",
                &format!("{}", snap.steer_out_i16),
            );
            kv_mono(
                &mut cols[2],
                p,
                "rumble G->P",
                &format!(
                    "{}/{} -> {}/{}",
                    snap.game_rumble_large,
                    snap.game_rumble_small,
                    snap.pad_rumble_left,
                    snap.pad_rumble_right
                ),
            );
            kv_mono(
                &mut cols[2],
                p,
                "triggers LT/RT",
                &format!("{}/{}", snap.pad_trigger_left, snap.pad_trigger_right),
            );
        });
    });

    ui.add_space(8.0);

    // ── Card 3: Privileges, Hardware & Kernel Drivers ───────────────────────
    show_hardware_and_drivers_card(ui, p, s, &state.driver_probe, snap, actions);
}

/// Reusable card displaying process privileges, active controller/ViGEm slots, USB heal actions,
/// and non-blocking async Windows driver probe results (`ViGEmBus` + `HidHide`).
pub fn show_hardware_and_drivers_card(
    ui: &mut Ui,
    p: &Palette,
    s: &Strings,
    probe: &AsyncDriverProbe,
    snap: &UiSnapshot,
    actions: &mut UiActions,
) {
    card_frame(p).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.sec_hardware_drivers.to_uppercase())
                    .size(10.5)
                    .strong()
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if probe.is_probing() {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new(s.probing_drivers)
                            .size(10.5)
                            .color(p.text_muted),
                    );
                } else if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(s.btn_recheck_drivers)
                                .size(10.5)
                                .color(p.text_primary),
                        )
                        .fill(p.bg_well)
                        .stroke(stroke(1.0, p.border))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    actions.recheck_drivers = true;
                    actions.interacted = true;
                }
            });
        });

        ui.add_space(6.0);

        // Privilege & live runtime status
        well_frame(p).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(s.lbl_privilege)
                        .size(11.0)
                        .color(p.text_secondary),
                );
                let (priv_col, priv_text) = if snap.is_admin {
                    (p.amber, s.priv_admin)
                } else {
                    (p.emerald, s.priv_standard)
                };
                ui.label(
                    egui::RichText::new(priv_text)
                        .size(11.0)
                        .strong()
                        .color(priv_col),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let act = primary_heal_action(snap.is_admin);
                    let lbl = match act {
                        PrivilegeAction::HealUsbInPlace => s.btn_heal_usb_now,
                        _ => s.btn_elevate_heal_usb,
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(lbl).size(10.5).color(p.text_primary),
                            )
                            .fill(p.bg_card)
                            .stroke(stroke(1.0, p.border_strong))
                            .corner_radius(CornerRadius::same(6)),
                        )
                        .clicked()
                    {
                        actions.privilege_action = Some(act);
                        actions.interacted = true;
                    }
                    if !snap.is_admin
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(s.btn_relaunch_admin)
                                        .size(10.5)
                                        .color(p.text_secondary),
                                )
                                .fill(p.bg_card)
                                .stroke(stroke(1.0, p.border))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                    {
                        actions.privilege_action = Some(PrivilegeAction::RelaunchElevatedAutoHeal);
                        actions.interacted = true;
                    }
                });
            });

            ui.add_space(4.0);
            ui.columns(2, |cols| {
                let pad_desc = match (snap.pad_backend, snap.pad_slot) {
                    (Some(InputBackend::XInput), Some(slot)) => format!("XInput slot #{slot}"),
                    (Some(InputBackend::Hid), _) => "Native HID gamepad".to_string(),
                    _ => "None".to_string(),
                };
                let vigem_desc = if snap.vigem_connected {
                    snap.vigem_slot.map_or_else(
                        || "Connected".to_string(),
                        |s| format!("Connected (slot #{s})"),
                    )
                } else {
                    "Disconnected".to_string()
                };
                kv_mono(&mut cols[0], p, "Physical Pad", &pad_desc);
                kv_mono(
                    &mut cols[0],
                    p,
                    s.lbl_haptic_backend,
                    snap.haptic_backend.label(),
                );
                kv_mono(&mut cols[1], p, "Virtual Xbox", &vigem_desc);
                kv_mono(
                    &mut cols[1],
                    p,
                    "Trigger Haptics",
                    &format!(
                        "LT {} / RT {}",
                        snap.pad_trigger_left, snap.pad_trigger_right
                    ),
                );
            });
        });

        ui.add_space(6.0);

        // Async DriverProbe results
        if let Some(report) = probe.report() {
            ui.columns(2, |cols| {
                driver_status_box(&mut cols[0], p, s, "ViGEmBus", &report.vigem);
                driver_status_box(&mut cols[1], p, s, "HidHide", &report.hidhide);
            });
        } else {
            ui.label(
                egui::RichText::new(s.probing_drivers)
                    .size(11.0)
                    .color(p.text_muted),
            );
        }
    });
}

fn driver_status_box(ui: &mut Ui, p: &Palette, s: &Strings, name: &str, status: &DriverStatus) {
    well_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let dot = if status.installed { p.emerald } else { p.amber };
            let (r, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.2, dot);
            ui.label(
                egui::RichText::new(name)
                    .size(11.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let txt = if status.installed {
                    s.driver_installed
                } else {
                    s.driver_missing
                };
                ui.label(egui::RichText::new(txt).size(10.5).strong().color(dot));
            });
        });

        let ver = status.version.as_deref().unwrap_or("—");
        let detail = if name == "HidHide" {
            format!(
                "ver {ver} | link={}",
                if status.device_link_present {
                    "ok"
                } else {
                    "no"
                }
            )
        } else {
            format!(
                "ver {ver} | svc={}",
                if status.service_present { "ok" } else { "no" }
            )
        };
        ui.label(mono_text(detail, 10.0, p.text_muted));
    });
}

fn paint_rpm_bar(ui: &mut Ui, p: &Palette, frac: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), p.bg_well);

    let segments = 16usize;
    let gap = 1.5f32;
    let seg_w = (rect.width() - gap * (segments as f32 - 1.0)) / segments as f32;
    for i in 0..segments {
        let t = (i as f32 + 0.5) / segments as f32;
        if t <= frac {
            let col = if t > 0.86 {
                p.crimson
            } else if t > 0.68 {
                p.amber
            } else {
                lerp_color(p.accent, p.emerald, t * 1.2)
            };
            let x0 = rect.left() + i as f32 * (seg_w + gap);
            let seg_rect = Rect::from_min_max(
                Pos2::new(x0, rect.top() + 1.0),
                Pos2::new(x0 + seg_w, rect.bottom() - 1.0),
            );
            painter.rect_filled(seg_rect, CornerRadius::same(2), col);
        }
    }
}

fn paint_histogram_block(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    hist: &LatencyHistogram,
    target_ns: u64,
    bar_color: Color32,
) {
    well_frame(p).show(ui, |ui| {
        ui.label(
            egui::RichText::new(title)
                .size(11.0)
                .strong()
                .color(p.text_primary),
        );
        let p999 = hist.p999_ns();
        let badge_col = if hist.count() == 0 {
            p.text_muted
        } else if p999 <= target_ns {
            p.emerald
        } else {
            p.amber
        };
        ui.label(mono_text(
            format!(
                "p50 {}  p99 {}  p99.9 {}  max {}",
                format_latency_ns(hist.p50_ns()),
                format_latency_ns(hist.p99_ns()),
                format_latency_ns(p999),
                format_latency_ns(hist.max_ns()),
            ),
            10.0,
            badge_col,
        ));

        ui.add_space(4.0);
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let buckets = hist.buckets();
            let max_c = buckets.iter().copied().max().unwrap_or(0).max(1);
            let n = buckets.len();
            let gap = 1.5f32;
            let bw = ((rect.width() - gap * (n as f32 - 1.0)) / n as f32).max(1.0);

            for (i, &count) in buckets.iter().enumerate() {
                if count == 0 {
                    continue;
                }
                // Log-like visual scaling so rare p99.9 outliers remain visible
                let h_frac =
                    ((count as f32 + 1.0).ln() / (max_c as f32 + 1.0).ln()).clamp(0.12, 1.0);
                let x = rect.left() + i as f32 * (bw + gap);
                let y = rect.bottom() - rect.height() * h_frac;
                let col = if i >= 21 { p.amber } else { bar_color };
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(x, y), Pos2::new(x + bw, rect.bottom())),
                    CornerRadius::same(2),
                    col,
                );
            }
        }
    });
}

fn diag_kpi(ui: &mut Ui, p: &Palette, label: &str, value: &str, sub: &str, value_color: Color32) {
    well_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(label)
                .size(9.0)
                .strong()
                .color(p.text_muted),
        );
        ui.label(mono_text(value, 14.0, value_color).strong());
        ui.label(egui::RichText::new(sub).size(9.5).color(p.text_muted));
    });
}

fn kv_mono(ui: &mut Ui, p: &Palette, key: &str, val: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(key).size(10.5).color(p.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(mono_text(val, 10.5, p.text_primary));
        });
    });
}
