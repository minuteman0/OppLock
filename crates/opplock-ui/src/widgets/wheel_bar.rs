//! Custom-painted live Virtual FFB Wheel instrument showing Raw Stick vs Virtual Wheel (`theta`),
//! bidirectional Caster & Yaw Gyro torque meters, and pedal telemetry micro-bars.

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, StrokeKind, Ui, Vec2};
use opplock_engine::UiSnapshot;

use crate::i18n::Strings;
use crate::theme::{Palette, card_frame, mono_text, stroke};

/// Renders the hero Virtual FFB Wheel visualizer card.
pub fn show_wheel_visualizer(ui: &mut Ui, p: &Palette, s: &Strings, snap: &UiSnapshot) {
    card_frame(p).show(ui, |ui| {
        // ── Header row: Title + Gate Pill + Live Readouts ────────────────────
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(s.sec_virtual_wheel.to_uppercase())
                    .size(10.5)
                    .strong()
                    .color(p.text_muted),
            );

            // Live FFB gate pill
            let (gate_fill, gate_fg, gate_text) = if !snap.enabled {
                (p.bg_well, p.text_muted, s.gate_bypass.to_string())
            } else if snap.in_menu && !snap.physical_pad_cloaked {
                (p.amber_soft, p.amber, s.gate_menu_neutral.to_string())
            } else if !snap.telemetry_alive {
                (p.bg_well, p.text_muted, s.status_udp_idle.to_uppercase())
            } else if snap.speed_gate < 0.05 {
                (p.bg_well, p.text_secondary, s.gate_low_speed.to_string())
            } else {
                let pct = (snap.speed_gate * 100.0).round() as u32;
                (p.accent_soft, p.accent, format!("{} {pct}%", s.gate_active))
            };

            egui::Frame::NONE
                .fill(gate_fill)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(gate_text)
                            .size(9.5)
                            .strong()
                            .color(gate_fg),
                    );
                });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let wheel_pct = snap.wheel_theta.clamp(-1.0, 1.0) * 100.0;
                let stick_pct = snap.raw_stick_x.clamp(-1.0, 1.0) * 100.0;
                ui.label(mono_text(format!("{wheel_pct:+5.0}%"), 11.5, p.accent).strong());
                ui.label(
                    egui::RichText::new(s.lbl_virtual_wheel)
                        .size(10.5)
                        .color(p.text_muted),
                );
                ui.add_space(6.0);
                ui.label(mono_text(
                    format!("{stick_pct:+5.0}%"),
                    11.5,
                    p.stick_marker,
                ));
                ui.label(
                    egui::RichText::new(s.lbl_raw_stick)
                        .size(10.5)
                        .color(p.text_muted),
                );
            });
        });

        ui.add_space(6.0);

        // ── Dual Steering Track (Raw Stick + Virtual FFB Wheel) ─────────────
        paint_steering_track(ui, p, snap.raw_stick_x, snap.wheel_theta, snap.enabled);

        ui.add_space(8.0);

        // ── Bidirectional Force Meters: Caster Torque + Yaw Gyro Torque ─────
        ui.columns(2, |cols| {
            paint_torque_meter(
                &mut cols[0],
                p,
                s.lbl_caster_torque,
                snap.tau_caster,
                16.0,
                p.amber,
            );
            paint_torque_meter(
                &mut cols[1],
                p,
                s.lbl_yaw_torque,
                snap.tau_yaw,
                8.0,
                p.violet,
            );
        });

        ui.add_space(6.0);

        // ── Subtle Pedal Micro-Strip (Accel / Brake / Handbrake) ────────────
        paint_pedal_strip(ui, p, snap.accel, snap.brake, snap.handbrake);
    });
}

fn paint_steering_track(ui: &mut Ui, p: &Palette, raw_stick: f32, wheel_theta: f32, enabled: bool) {
    let desired = Vec2::new(ui.available_width(), 34.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter();
    let stick = raw_stick.clamp(-1.0, 1.0);
    let wheel = wheel_theta.clamp(-1.0, 1.0);
    let cx = rect.center().x;
    let half_w = (rect.width() * 0.5) - 6.0;

    // Outer recessed track
    painter.rect_filled(rect, CornerRadius::same(7), p.bg_well);
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        stroke(1.0, p.border),
        StrokeKind::Inside,
    );

    // Subtle quarter graduation marks (-75%, -50%, -25%, 0%, +25%, +50%, +75%)
    for step in [-0.75f32, -0.5, -0.25, 0.25, 0.5, 0.75] {
        let x = cx + step * half_w;
        painter.line_segment(
            [
                Pos2::new(x, rect.top() + 4.0),
                Pos2::new(x, rect.bottom() - 4.0),
            ],
            stroke(1.0, p.border),
        );
    }

    // Center datum line
    painter.line_segment(
        [
            Pos2::new(cx, rect.top() + 2.0),
            Pos2::new(cx, rect.bottom() - 2.0),
        ],
        stroke(1.4, p.border_strong),
    );

    // Upper sub-lane: Raw Stick translucent fill & crisp diamond marker
    let stick_x = cx + stick * half_w;
    let stick_lane = Rect::from_min_max(
        Pos2::new(cx.min(stick_x), rect.top() + 5.0),
        Pos2::new(cx.max(stick_x), rect.top() + 12.0),
    );
    if stick_lane.width() > 1.0 {
        let stick_fill = Color32::from_rgba_unmultiplied(
            p.stick_marker.r(),
            p.stick_marker.g(),
            p.stick_marker.b(),
            65,
        );
        painter.rect_filled(stick_lane, CornerRadius::same(3), stick_fill);
    }

    // Lower main lane: Virtual FFB Wheel glowing fill & solid needle
    let wheel_x = cx + wheel * half_w;
    let wheel_col = if enabled { p.accent } else { p.text_muted };
    let wheel_lane = Rect::from_min_max(
        Pos2::new(cx.min(wheel_x), rect.top() + 15.0),
        Pos2::new(cx.max(wheel_x), rect.bottom() - 5.0),
    );
    if wheel_lane.width() > 1.0 {
        let glow =
            Color32::from_rgba_unmultiplied(wheel_col.r(), wheel_col.g(), wheel_col.b(), 160);
        painter.rect_filled(wheel_lane, CornerRadius::same(4), glow);
    }

    // Virtual Wheel high-contrast vertical needle
    painter.rect_filled(
        Rect::from_center_size(Pos2::new(wheel_x, rect.top() + 22.0), Vec2::new(4.0, 16.0)),
        CornerRadius::same(2),
        wheel_col,
    );

    // Raw Stick diamond pointer along upper lane
    let cy_stick = rect.top() + 8.5;
    let d = 4.2;
    let diamond = vec![
        Pos2::new(stick_x, cy_stick - d),
        Pos2::new(stick_x + d, cy_stick),
        Pos2::new(stick_x, cy_stick + d),
        Pos2::new(stick_x - d, cy_stick),
    ];
    painter.add(egui::Shape::convex_polygon(
        diamond,
        p.stick_marker,
        stroke(1.0, p.bg_canvas),
    ));
}

fn paint_torque_meter(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    value: f32,
    full_scale: f32,
    color: Color32,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(label)
                    .size(10.5)
                    .color(p.text_secondary),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(mono_text(format!("{value:+5.2}"), 10.5, p.text_primary));
            });
        });

        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(4), p.bg_well);
            let norm = (value / full_scale.max(0.1)).clamp(-1.0, 1.0);
            let cx = rect.center().x;
            let tx = cx + norm * (rect.width() * 0.5 - 1.0);
            let bar = Rect::from_min_max(
                Pos2::new(cx.min(tx), rect.top() + 1.0),
                Pos2::new(cx.max(tx), rect.bottom() - 1.0),
            );
            if bar.width() > 0.8 {
                painter.rect_filled(bar, CornerRadius::same(3), color);
            }
            painter.line_segment(
                [Pos2::new(cx, rect.top()), Pos2::new(cx, rect.bottom())],
                stroke(1.0, p.border_strong),
            );
        }
    });
}

fn paint_pedal_strip(ui: &mut Ui, p: &Palette, accel: f32, brake: f32, handbrake: f32) {
    ui.columns(3, |cols| {
        mini_pedal(&mut cols[0], p, "THR", accel, p.emerald);
        mini_pedal(&mut cols[1], p, "BRK", brake, p.crimson);
        mini_pedal(&mut cols[2], p, "HBRK", handbrake, p.amber);
    });
}

fn mini_pedal(ui: &mut Ui, p: &Palette, tag: &str, value: f32, color: Color32) {
    let frac = value.clamp(0.0, 1.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(mono_text(tag, 9.5, p.text_muted));
        let w = ui.available_width().max(24.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 5.0), Sense::hover());
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(3), p.bg_well);
            if frac > 0.01 {
                let fill_rect = Rect::from_min_max(
                    rect.min,
                    Pos2::new(rect.left() + rect.width() * frac, rect.bottom()),
                );
                painter.rect_filled(fill_rect, CornerRadius::same(3), color);
            }
        }
    });
}
