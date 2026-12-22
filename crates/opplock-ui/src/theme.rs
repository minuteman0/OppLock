//! Tema all-black do `OppLock`, paleta semântica e primitivos visuais customizados.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, Frame, Margin, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use opplock_core::ThemeMode;

/// Paleta semântica. O tema escuro é o all-black atual; o tema claro fica reservado para o futuro.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_rail: Color32,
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
    /// Retorna a paleta do tema solicitado.
    pub const fn for_theme(theme: ThemeMode) -> Self {
        match theme {
            ThemeMode::Dark => Self {
                dark: true,
                bg_canvas: Color32::from_rgb(5, 5, 6),
                bg_rail: Color32::from_rgb(8, 8, 10),
                bg_card: Color32::from_rgb(12, 12, 14),
                bg_card_alt: Color32::from_rgb(16, 16, 19),
                bg_well: Color32::from_rgb(8, 8, 10),
                border: Color32::from_rgb(30, 30, 34),
                border_strong: Color32::from_rgb(42, 42, 48),
                text_primary: Color32::from_rgb(245, 245, 247),
                text_secondary: Color32::from_rgb(160, 160, 170),
                text_muted: Color32::from_rgb(106, 106, 116),
                accent: Color32::from_rgb(34, 211, 238),
                accent_soft: Color32::from_rgba_premultiplied(8, 38, 44, 200),
                amber: Color32::from_rgb(245, 158, 11),
                amber_soft: Color32::from_rgba_premultiplied(56, 38, 8, 190),
                emerald: Color32::from_rgb(52, 211, 153),
                emerald_soft: Color32::from_rgba_premultiplied(10, 48, 38, 190),
                crimson: Color32::from_rgb(239, 68, 68),
                crimson_soft: Color32::from_rgba_premultiplied(62, 18, 22, 200),
                violet: Color32::from_rgb(167, 139, 250),
                stick_marker: Color32::from_rgb(203, 213, 225),
            },
            ThemeMode::Light => Self {
                dark: false,
                bg_canvas: Color32::from_rgb(246, 247, 249),
                bg_rail: Color32::from_rgb(238, 240, 243),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_alt: Color32::from_rgb(246, 248, 252),
                bg_well: Color32::from_rgb(236, 239, 244),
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

/// Helper para construir um `Stroke` com largura `f32` concreta.
pub const fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

/// Aplica o tema visual e o zoom ao contexto `egui`.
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
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = stroke(1.0, p.border);
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = stroke(1.0, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_well;
    visuals.widgets.noninteractive.bg_stroke = stroke(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = stroke(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.border;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card_alt;
    visuals.widgets.inactive.bg_stroke = stroke(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = stroke(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.border_strong;
    visuals.widgets.hovered.weak_bg_fill = p.bg_card_alt;
    visuals.widgets.hovered.bg_stroke = stroke(1.0, p.accent);
    visuals.widgets.hovered.fg_stroke = stroke(1.5, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = stroke(1.5, p.accent);
    visuals.widgets.active.fg_stroke = stroke(1.5, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.slider_width = 220.0;
    style.spacing.slider_rail_height = 4.0;
    style.spacing.interact_size.y = 24.0;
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

/// Cartão elevado com borda fina de 1px.
pub fn card_frame(p: &Palette) -> Frame {
    Frame::NONE
        .fill(p.bg_card)
        .stroke(stroke(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 14))
}

/// Poço interno compacto (inputs, segmentos, avisos).
pub fn well_frame(p: &Palette) -> Frame {
    Frame::NONE
        .fill(p.bg_well)
        .stroke(stroke(1.0, p.border))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 8))
}

/// Texto monoespaçado tabular para valores numéricos.
pub fn mono_text(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text)
        .family(FontFamily::Monospace)
        .size(size)
        .color(color)
}

/// Interpola linearmente duas cores sRGB.
pub fn lerp_color(from: Color32, to: Color32, factor: f32) -> Color32 {
    let t = factor.clamp(0.0, 1.0);
    let red = egui::lerp(f32::from(from.r())..=f32::from(to.r()), t).round() as u8;
    let green = egui::lerp(f32::from(from.g())..=f32::from(to.g()), t).round() as u8;
    let blue = egui::lerp(f32::from(from.b())..=f32::from(to.b()), t).round() as u8;
    let alpha = egui::lerp(f32::from(from.a())..=f32::from(to.a()), t).round() as u8;
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// Interruptor deslizante padrão (`36 x 20`).
pub fn toggle_switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    toggle_switch_sized(ui, p, on, Vec2::new(36.0, 20.0))
}

/// Interruptor deslizante com tamanho customizável.
pub fn toggle_switch_sized(ui: &mut Ui, p: &Palette, on: &mut bool, size: Vec2) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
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
        let knob_color = if *on { p.bg_canvas } else { p.text_secondary };
        painter.circle_filled(Pos2::new(cx, rect.center().y), knob_r, knob_color);
    }

    response
}

/// Ponto de status com brilho suave e pulsação leve (0.0..=1.0).
pub fn status_dot(ui: &mut Ui, color: Color32, diameter: f32, pulse: f32) -> Response {
    let box_size = diameter + 10.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(box_size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let center = rect.center();
        let painter = ui.painter();
        let glow_alpha = (36.0 + 64.0 * pulse.clamp(0.0, 1.0)).round() as u8;
        let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), glow_alpha);
        painter.circle_filled(center, diameter * 0.5 + 3.0 + 1.2 * pulse, glow);
        painter.circle_filled(center, diameter * 0.5, color);
    }
    response
}

/// Desenha a marca vetorial do `OppLock` (aro branco, raios e cubo ciano) em `rect`.
pub fn paint_brand_mark(painter: &egui::Painter, rect: Rect, p: &Palette, active: bool) {
    let center = rect.center();
    let r = rect.width().min(rect.height()) * 0.42;
    let ring_col = if active { p.text_primary } else { p.text_muted };

    painter.circle_stroke(center, r, stroke(2.0, ring_col));
    painter.line_segment(
        [
            Pos2::new(center.x - r * 0.68, center.y + r * 0.20),
            Pos2::new(center.x + r * 0.68, center.y + r * 0.20),
        ],
        stroke(1.8, ring_col),
    );
    painter.line_segment(
        [center, Pos2::new(center.x, center.y + r * 0.92)],
        stroke(1.8, ring_col),
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - r * 0.92),
            Pos2::new(center.x, center.y - r * 0.25),
        ],
        stroke(1.8, ring_col),
    );
    painter.circle_filled(center, r * 0.24, p.accent);
}

/// Desenha um ícone de engrenagem vetorial centralizado em `rect`.
pub fn paint_gear_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let r_outer = rect.width().min(rect.height()) * 0.34;
    let r_inner = r_outer * 0.56;
    let tooth_len = r_outer * 0.42;
    let tooth_w = (r_outer * 0.34).max(1.6);

    painter.circle_stroke(center, r_inner, stroke(1.7, color));
    painter.circle_stroke(center, r_outer * 0.88, stroke(1.7, color));
    painter.circle_filled(center, r_outer * 0.20, color);

    for i in 0..8 {
        let angle = (i as f32) * core::f32::consts::FRAC_PI_4;
        let dir = Vec2::new(angle.cos(), angle.sin());
        let perp = Vec2::new(-dir.y, dir.x);
        let base = center + dir * (r_outer * 0.88);
        let tip = center + dir * (r_outer * 0.88 + tooth_len);
        let half = perp * (tooth_w * 0.5);
        painter.line_segment([base + half, tip + half * 0.72], stroke(1.7, color));
        painter.line_segment([base - half, tip - half * 0.72], stroke(1.7, color));
        painter.line_segment([tip - half * 0.72, tip + half * 0.72], stroke(1.7, color));
    }
}

/// Desenha um ícone de pasta vetorial centralizado em `rect`.
pub fn paint_folder_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let w = rect.width() * 0.62;
    let h = rect.height() * 0.44;
    let left = c.x - w * 0.5;
    let right = c.x + w * 0.5;
    let top = c.y - h * 0.55;
    let bottom = c.y + h * 0.55;
    let s = stroke(1.6, color);

    let p1 = Pos2::new(left, bottom);
    let p2 = Pos2::new(left, top);
    let p3 = Pos2::new(left + w * 0.34, top);
    let p4 = Pos2::new(left + w * 0.42, top + h * 0.20);
    let p5 = Pos2::new(right, top + h * 0.20);
    let p6 = Pos2::new(right, bottom);
    for (a, b) in [(p1, p2), (p2, p3), (p3, p4), (p4, p5), (p5, p6), (p6, p1)] {
        painter.line_segment([a, b], s);
    }
    painter.line_segment(
        [
            Pos2::new(left + 3.0, top + h * 0.46),
            Pos2::new(right - 3.0, top + h * 0.46),
        ],
        stroke(1.2, color),
    );
}

/// Desenha um ícone de disquete vetorial centralizado em `rect`.
pub fn paint_floppy_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let w = rect.width() * 0.58;
    let h = rect.height() * 0.58;
    let left = c.x - w * 0.5;
    let right = c.x + w * 0.5;
    let top = c.y - h * 0.5;
    let bottom = c.y + h * 0.5;
    let cut = w * 0.22;
    let s = stroke(1.6, color);

    let pts = [
        Pos2::new(left, top),
        Pos2::new(right - cut, top),
        Pos2::new(right, top + cut),
        Pos2::new(right, bottom),
        Pos2::new(left, bottom),
    ];
    for i in 0..pts.len() {
        painter.line_segment([pts[i], pts[(i + 1) % pts.len()]], s);
    }

    let top_label = Rect::from_min_max(
        Pos2::new(left + w * 0.24, top),
        Pos2::new(right - cut * 0.9, top + h * 0.34),
    );
    painter.rect_stroke(top_label, CornerRadius::same(1), s, StrokeKind::Inside);

    let bottom_label = Rect::from_min_max(
        Pos2::new(left + w * 0.20, top + h * 0.58),
        Pos2::new(right - w * 0.20, bottom),
    );
    painter.rect_stroke(bottom_label, CornerRadius::same(1), s, StrokeKind::Inside);
}

/// Botão de navegação lateral para a janela de Configurações.
pub fn nav_item(ui: &mut Ui, p: &Palette, selected: bool, label: &str) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, CornerRadius::same(8), p.bg_card_alt);
            let bar = Rect::from_min_max(
                Pos2::new(rect.left() + 1.0, rect.top() + 8.0),
                Pos2::new(rect.left() + 3.5, rect.bottom() - 8.0),
            );
            painter.rect_filled(bar, CornerRadius::same(2), p.accent);
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(8), p.bg_card_alt);
        }
        let text_col = if selected {
            p.text_primary
        } else {
            p.text_secondary
        };
        painter.text(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.5),
            text_col,
        );
    }
    response
}
