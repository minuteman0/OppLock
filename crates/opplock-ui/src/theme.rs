//! Sleek motorsport telemetry theme, color tokens, and custom cockpit primitives.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, Frame, Margin, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use opplock_core::ThemeMode;

/// Semantic color palette for Dark ("Carbon Telemetry") and Light ("Anodized Studio") themes.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_card: Color32,
    pub bg_card_alt: Color32,
    pub bg_well: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub amber: Color32,
    pub amber_soft: Color32,
    pub emerald: Color32,
    pub emerald_soft: Color32,
    pub crimson: Color32,
    pub crimson_soft: Color32,
    pub violet: Color32,
    pub stick_marker: Color32,
}

impl Palette {
    /// Returns the semantic color palette for the requested [`ThemeMode`].
    pub const fn for_theme(theme: ThemeMode) -> Self {
        match theme {
            ThemeMode::Dark => Self {
                dark: true,
                bg_canvas: Color32::from_rgb(11, 14, 20),
                bg_card: Color32::from_rgb(19, 24, 34),
                bg_card_alt: Color32::from_rgb(25, 31, 44),
                bg_well: Color32::from_rgb(10, 13, 19),
                border: Color32::from_rgb(36, 44, 60),
                border_strong: Color32::from_rgb(56, 68, 92),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_secondary: Color32::from_rgb(152, 164, 184),
                text_muted: Color32::from_rgb(96, 108, 130),
                accent: Color32::from_rgb(34, 211, 238),
                accent_soft: Color32::from_rgba_premultiplied(12, 58, 68, 175),
                amber: Color32::from_rgb(245, 158, 11),
                amber_soft: Color32::from_rgba_premultiplied(64, 42, 8, 180),
                emerald: Color32::from_rgb(16, 185, 129),
                emerald_soft: Color32::from_rgba_premultiplied(10, 56, 42, 180),
                crimson: Color32::from_rgb(239, 68, 68),
                crimson_soft: Color32::from_rgba_premultiplied(68, 18, 22, 190),
                violet: Color32::from_rgb(167, 139, 250),
                stick_marker: Color32::from_rgb(203, 213, 225),
            },
            ThemeMode::Light => Self {
                dark: false,
                bg_canvas: Color32::from_rgb(242, 245, 250),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_alt: Color32::from_rgb(246, 248, 252),
                bg_well: Color32::from_rgb(232, 237, 245),
                border: Color32::from_rgb(214, 222, 234),
                border_strong: Color32::from_rgb(176, 188, 206),
                text_primary: Color32::from_rgb(15, 23, 42),
                text_secondary: Color32::from_rgb(71, 85, 105),
                text_muted: Color32::from_rgb(122, 136, 156),
                accent: Color32::from_rgb(8, 145, 178),
                accent_soft: Color32::from_rgb(220, 244, 250),
                amber: Color32::from_rgb(217, 119, 6),
                amber_soft: Color32::from_rgb(254, 243, 199),
                emerald: Color32::from_rgb(5, 150, 105),
                emerald_soft: Color32::from_rgb(209, 250, 229),
                crimson: Color32::from_rgb(220, 38, 38),
                crimson_soft: Color32::from_rgb(254, 226, 226),
                violet: Color32::from_rgb(124, 58, 237),
                stick_marker: Color32::from_rgb(71, 85, 105),
            },
        }
    }
}

/// Helper constructing an `egui::Stroke` with a concrete `f32` width (avoids `Into<f32>` fallback lint).
pub const fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

/// Applies the `OppLock` visual theme and zoom factor to the `egui` context.
pub fn apply_theme(ctx: &egui::Context, theme: ThemeMode, ui_scale: f32) -> Palette {
    let p = Palette::for_theme(theme);
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    visuals.panel_fill = p.bg_canvas;
    visuals.window_fill = p.bg_card;
    visuals.extreme_bg_color = p.bg_well;
    visuals.faint_bg_color = p.bg_card_alt;
    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.amber;
    visuals.error_fg_color = p.crimson;
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = stroke(1.0, p.border);
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = stroke(1.0, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_well;
    visuals.widgets.noninteractive.bg_stroke = stroke(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = stroke(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    visuals.widgets.inactive.bg_fill = p.bg_well;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card_alt;
    visuals.widgets.inactive.bg_stroke = stroke(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = stroke(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    visuals.widgets.hovered.bg_fill = p.bg_card_alt;
    visuals.widgets.hovered.weak_bg_fill = p.bg_card_alt;
    visuals.widgets.hovered.bg_stroke = stroke(1.0, p.accent);
    visuals.widgets.hovered.fg_stroke = stroke(1.5, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = stroke(1.5, p.accent);
    visuals.widgets.active.fg_stroke = stroke(1.5, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.slider_width = 180.0;
    style.spacing.slider_rail_height = 5.0;
    style.spacing.interact_size.y = 22.0;
    ctx.set_style(style);

    let scale = ui_scale.clamp(
        opplock_core::constants::UI_SCALE_MIN,
        opplock_core::constants::UI_SCALE_MAX,
    );
    if (ctx.zoom_factor() - scale).abs() > 0.005 {
        ctx.set_zoom_factor(scale);
    }

    p
}

/// Standard elevated telemetry card frame with crisp 1px hairline border.
pub fn card_frame(p: &Palette) -> Frame {
    Frame::NONE
        .fill(p.bg_card)
        .stroke(stroke(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 10))
}

/// Compact nested well frame (for segmented controls, inset charts, and alerts).
pub fn well_frame(p: &Palette) -> Frame {
    Frame::NONE
        .fill(p.bg_well)
        .stroke(stroke(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 6))
}

/// Renders a crisp uppercase section title with optional subtle right-side hint.
pub fn section_title(ui: &mut Ui, p: &Palette, title: &str, right_hint: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title.to_uppercase())
                .size(10.5)
                .strong()
                .color(p.text_muted),
        );
        if let Some(hint) = right_hint {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(hint).size(10.5).color(p.text_muted));
            });
        }
    });
}

/// Sleek status pill with leading live dot and optional hover tooltip.
pub fn status_pill(
    ui: &mut Ui,
    p: &Palette,
    dot_color: Color32,
    fill_color: Color32,
    text: &str,
    tooltip: &str,
) -> Response {
    let resp = Frame::NONE
        .fill(fill_color)
        .stroke(stroke(1.0, p.border))
        .corner_radius(CornerRadius::same(100))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.2, dot_color);
                ui.label(
                    egui::RichText::new(text)
                        .size(11.0)
                        .strong()
                        .color(p.text_primary),
                );
            });
        })
        .response;
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

/// Animated cockpit toggle switch (sliding pill). Returns `true` when toggled.
pub fn toggle_switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    let desired_size = Vec2::new(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let radius = rect.height() * 0.5;
        let bg_off = p.bg_well;
        let bg_on = p.accent;
        let fill = lerp_color(bg_off, bg_on, how_on);
        let stroke_col = if response.hovered() || *on {
            p.accent
        } else {
            p.border_strong
        };

        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(radius as u8), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius as u8),
            stroke(1.0, stroke_col),
            StrokeKind::Inside,
        );

        let knob_r = radius - 3.0;
        let cx = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_color = if *on {
            Color32::from_rgb(10, 14, 20)
        } else {
            p.text_secondary
        };
        painter.circle_filled(Pos2::new(cx, rect.center().y), knob_r, knob_color);
    }

    response
}

/// Crisp segmented pill button used for tab navigation, Hz steps, and `PacingMode`.
pub fn segmented_button(ui: &mut Ui, p: &Palette, selected: bool, label: &str) -> Response {
    let (fill, text_col, border) = if selected {
        (p.accent_soft, p.accent, stroke(1.0, p.accent))
    } else {
        (Color32::TRANSPARENT, p.text_secondary, Stroke::NONE)
    };

    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(11.5)
            .strong()
            .color(text_col),
    )
    .fill(fill)
    .stroke(border)
    .corner_radius(CornerRadius::same(7));
    ui.add(btn)
}

/// Fixed-size segmented pill button for full-width equal-split bars (never expands vertically).
pub fn segmented_button_sized(
    ui: &mut Ui,
    p: &Palette,
    selected: bool,
    label: &str,
    size: Vec2,
) -> Response {
    let (fill, text_col, border) = if selected {
        (p.accent_soft, p.accent, stroke(1.0, p.accent))
    } else {
        (Color32::TRANSPARENT, p.text_secondary, Stroke::NONE)
    };

    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(11.5)
            .strong()
            .color(text_col),
    )
    .fill(fill)
    .stroke(border)
    .corner_radius(CornerRadius::same(7));
    ui.add_sized(size, btn)
}

/// Small selectable chip (used for presets and mirrored hold buttons).
pub fn chip_button(ui: &mut Ui, p: &Palette, selected: bool, label: &str) -> Response {
    let (fill, text_col, border) = if selected {
        (p.accent_soft, p.accent, stroke(1.0, p.accent))
    } else {
        (p.bg_well, p.text_secondary, stroke(1.0, p.border))
    };

    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(11.0)
            .strong()
            .color(text_col),
    )
    .fill(fill)
    .stroke(border)
    .corner_radius(CornerRadius::same(6));
    ui.add(btn)
}

/// Subtle tabular monospace text helper so live telemetry digits never jitter horizontally.
pub fn mono_text(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .family(FontFamily::Monospace)
        .size(size)
        .color(color)
}

/// Draws the custom vector `OppLock` steering-lock mark inside `rect`.
pub fn paint_brand_mark(painter: &egui::Painter, rect: Rect, p: &Palette, active: bool) {
    let center = rect.center();
    let r = rect.width().min(rect.height()) * 0.44;
    let ring_col = if active { p.accent } else { p.text_muted };

    // Outer wheel ring
    painter.circle_stroke(center, r, stroke(2.2, ring_col));
    // Top center 12-o'clock racing stripe
    let top_a = Pos2::new(center.x, center.y - r - 1.5);
    let top_b = Pos2::new(center.x, center.y - r + 4.0);
    painter.line_segment([top_a, top_b], stroke(2.4, p.amber));
    // T-spokes
    painter.line_segment(
        [
            Pos2::new(center.x - r * 0.72, center.y),
            Pos2::new(center.x + r * 0.72, center.y),
        ],
        stroke(1.8, ring_col),
    );
    painter.line_segment(
        [center, Pos2::new(center.x, center.y + r * 0.78)],
        stroke(1.8, ring_col),
    );
    // Center hub
    painter.circle_filled(center, 2.4, ring_col);
}

/// Motorsport performance class badge color (`D..X`).
pub const fn forza_class_color(car_class: i32) -> Color32 {
    match car_class {
        0 => Color32::from_rgb(56, 189, 248),  // D — Sky
        1 => Color32::from_rgb(250, 204, 21),  // C — Yellow
        2 => Color32::from_rgb(251, 146, 60),  // B — Orange
        3 => Color32::from_rgb(248, 113, 113), // A — Red
        4 => Color32::from_rgb(168, 85, 247),  // S1 — Purple
        5 => Color32::from_rgb(59, 130, 246),  // S2 — Royal Blue
        6 => Color32::from_rgb(52, 211, 153),  // R — Emerald
        7 => Color32::from_rgb(16, 185, 129),  // X — Neon Emerald
        _ => Color32::from_rgb(148, 163, 184), // Unknown
    }
}

/// Linearly interpolates between two sRGB colors.
pub fn lerp_color(from: Color32, to: Color32, factor: f32) -> Color32 {
    let t = factor.clamp(0.0, 1.0);
    let red = egui::lerp(f32::from(from.r())..=f32::from(to.r()), t).round() as u8;
    let green = egui::lerp(f32::from(from.g())..=f32::from(to.g()), t).round() as u8;
    let blue = egui::lerp(f32::from(from.b())..=f32::from(to.b()), t).round() as u8;
    let alpha = egui::lerp(f32::from(from.a())..=f32::from(to.a()), t).round() as u8;
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}
