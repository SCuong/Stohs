//! Crisp geometric vector icons (`1.5 px` strokes on a `16x16` grid) + Stohs brand mark.
//!
//! Avoids Unicode/emoji font fallback drift across Windows/Linux while keeping
//! UIA accessibility names exact (`WidgetInfo::labeled(Role::Button, ...)`).

use egui::{
    Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind,
    Ui, WidgetInfo, pos2, vec2,
};

use crate::theme::ThemeTokens;

/// Draw the Stohs Interlocking Crop-Aperture brand mark inside `rect` (square).
pub fn draw_stohs_brand_mark(painter: &Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let sq = Rect::from_center_size(rect.center(), vec2(s, s));
    let rounding = CornerRadius::same((s * 0.22).round().clamp(3.0, 14.0) as u8);

    painter.rect_filled(sq, rounding, Color32::from_rgb(20, 26, 37));
    painter.rect_stroke(
        sq,
        rounding,
        Stroke::new((s * 0.03).clamp(1.0, 2.0), Color32::from_rgb(58, 72, 96)),
        StrokeKind::Inside,
    );

    let p = |nx: f32, ny: f32| -> Pos2 { pos2(sq.left() + nx * s, sq.top() + ny * s) };
    let thick = (s * 0.115).max(2.0);
    let r = (s * 0.035).round().clamp(1.0, 4.0) as u8;

    // Top-left titanium-white crop L-blade
    let white = Color32::from_rgb(248, 250, 252);
    painter.rect_filled(
        Rect::from_min_max(p(0.24, 0.24), p(0.60, 0.24).add_y(thick)),
        r,
        white,
    );
    painter.rect_filled(
        Rect::from_min_max(p(0.24, 0.24), p(0.24, 0.60).add_x(thick)),
        r,
        white,
    );

    // Bottom-right Fluent cerulean crop L-blade
    let cerulean = Color32::from_rgb(14, 165, 233);
    painter.rect_filled(
        Rect::from_min_max(
            pos2(sq.left() + 0.40 * s, sq.top() + 0.76 * s - thick),
            p(0.76, 0.76),
        ),
        r,
        cerulean,
    );
    painter.rect_filled(
        Rect::from_min_max(
            pos2(sq.left() + 0.76 * s - thick, sq.top() + 0.40 * s),
            p(0.76, 0.76),
        ),
        r,
        cerulean,
    );

    // Center luminous sky focus reticle
    let ret = s * 0.16;
    painter.rect_filled(
        Rect::from_center_size(sq.center(), vec2(ret, ret)),
        CornerRadius::same((r / 2).max(1)),
        Color32::from_rgb(56, 189, 248),
    );
}

trait PosExt {
    fn add_x(self, dx: f32) -> Self;
    fn add_y(self, dy: f32) -> Self;
}

impl PosExt for Pos2 {
    fn add_x(self, dx: f32) -> Self {
        pos2(self.x + dx, self.y)
    }

    fn add_y(self, dy: f32) -> Self {
        pos2(self.x, self.y + dy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiIcon {
    Capture,
    AfterCapture,
    Tools,
    History,
    Folder,
    AppSettings,
    TaskSettings,
    Hotkeys,
    About,
    Region,
    Window,
    Monitor,
    Record,
    Gif,
}

impl UiIcon {
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let s = rect.width().min(rect.height());
        let box_rect = Rect::from_center_size(rect.center(), vec2(s, s));
        let p = |x: f32, y: f32| pos2(box_rect.left() + x * s, box_rect.top() + y * s);
        let stroke = Stroke::new((s * 0.095).clamp(1.2, 1.8), color);

        match self {
            Self::Capture => {
                // 4 corner viewfinder brackets + center dot
                for (cx, cy, dx, dy) in [
                    (0.16, 0.16, 0.24, 0.24),
                    (0.84, 0.16, -0.24, 0.24),
                    (0.16, 0.84, 0.24, -0.24),
                    (0.84, 0.84, -0.24, -0.24),
                ] {
                    painter.line_segment([p(cx + dx, cy), p(cx, cy)], stroke);
                    painter.line_segment([p(cx, cy), p(cx, cy + dy)], stroke);
                }
                painter.circle_filled(box_rect.center(), s * 0.11, color);
            }
            Self::AfterCapture => {
                // Rounded card with checklist ticks
                painter.rect_stroke(
                    Rect::from_min_max(p(0.16, 0.16), p(0.84, 0.84)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.32, 0.48), p(0.45, 0.62)], stroke);
                painter.line_segment([p(0.45, 0.62), p(0.70, 0.36)], stroke);
            }
            Self::Tools => {
                // Precision sliders / studio controls
                for y in [0.28, 0.50, 0.72] {
                    painter.line_segment([p(0.15, y), p(0.85, y)], stroke);
                }
                painter.circle_filled(p(0.35, 0.28), s * 0.10, color);
                painter.circle_filled(p(0.66, 0.50), s * 0.10, color);
                painter.circle_filled(p(0.42, 0.72), s * 0.10, color);
            }
            Self::History => {
                // Clock dial with 90° hands
                painter.circle_stroke(box_rect.center(), s * 0.36, stroke);
                painter.line_segment([p(0.50, 0.28), p(0.50, 0.52)], stroke);
                painter.line_segment([p(0.50, 0.52), p(0.68, 0.62)], stroke);
            }
            Self::Folder => {
                // Clean architectural folder outline
                let pts = vec![
                    p(0.14, 0.24),
                    p(0.42, 0.24),
                    p(0.50, 0.34),
                    p(0.86, 0.34),
                    p(0.86, 0.80),
                    p(0.14, 0.80),
                    p(0.14, 0.24),
                ];
                painter.add(egui::Shape::line(pts, stroke));
            }
            Self::AppSettings => {
                // Hexagonal nut / settings outline + center ring
                let pts = vec![
                    p(0.50, 0.13),
                    p(0.82, 0.31),
                    p(0.82, 0.69),
                    p(0.50, 0.87),
                    p(0.18, 0.69),
                    p(0.18, 0.31),
                    p(0.50, 0.13),
                ];
                painter.add(egui::Shape::line(pts, stroke));
                painter.circle_stroke(box_rect.center(), s * 0.14, stroke);
            }
            Self::TaskSettings => {
                // Workflow bullet & check rows
                for y in [0.30, 0.52, 0.74] {
                    painter.circle_filled(p(0.24, y), s * 0.065, color);
                    painter.line_segment([p(0.40, y), p(0.84, y)], stroke);
                }
            }
            Self::Hotkeys => {
                // Keycap with modifier indicator
                painter.rect_stroke(
                    Rect::from_min_max(p(0.12, 0.22), p(0.88, 0.78)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.32, 0.58), p(0.68, 0.58)], stroke);
                painter.circle_filled(p(0.34, 0.40), s * 0.06, color);
                painter.circle_filled(p(0.50, 0.40), s * 0.06, color);
                painter.circle_filled(p(0.66, 0.40), s * 0.06, color);
            }
            Self::About => {
                painter.circle_stroke(box_rect.center(), s * 0.36, stroke);
                painter.circle_filled(p(0.50, 0.32), s * 0.065, color);
                painter.line_segment([p(0.50, 0.46), p(0.50, 0.70)], stroke);
            }
            Self::Region => {
                // Dotted marquee selection box + bottom-right drag node
                for seg in [
                    (p(0.16, 0.18), p(0.42, 0.18)),
                    (p(0.56, 0.18), p(0.82, 0.18)),
                    (p(0.16, 0.82), p(0.42, 0.82)),
                    (p(0.16, 0.18), p(0.16, 0.44)),
                    (p(0.16, 0.56), p(0.16, 0.82)),
                    (p(0.82, 0.18), p(0.82, 0.44)),
                ] {
                    painter.line_segment([seg.0, seg.1], stroke);
                }
                painter.line_segment([p(0.62, 0.72), p(0.88, 0.72)], stroke);
                painter.line_segment([p(0.75, 0.59), p(0.75, 0.85)], stroke);
            }
            Self::Window => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.14, 0.20), p(0.86, 0.80)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.15, 0.38), p(0.85, 0.38)], stroke);
            }
            Self::Monitor => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.12, 0.18), p(0.88, 0.68)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.50, 0.68), p(0.50, 0.82)], stroke);
                painter.line_segment([p(0.32, 0.82), p(0.68, 0.82)], stroke);
            }
            Self::Record => {
                painter.circle_stroke(box_rect.center(), s * 0.36, stroke);
                painter.circle_filled(box_rect.center(), s * 0.17, color);
            }
            Self::Gif => {
                // Play triangle inside crisp frame
                painter.rect_stroke(
                    Rect::from_min_max(p(0.14, 0.20), p(0.86, 0.80)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                let tri = vec![p(0.41, 0.34), p(0.66, 0.50), p(0.41, 0.66)];
                painter.add(egui::Shape::convex_polygon(tri, color, Stroke::NONE));
            }
        }
    }
}

/// Draw an accessible left-aligned navigation or action button with a crisp `15x15` vector icon.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    ui: &mut Ui,
    icon: UiIcon,
    label: &str,
    width: Option<f32>,
    height: f32,
    fill: Color32,
    text_color: Color32,
    border: Stroke,
    center_content: bool,
) -> Response {
    let tokens = ThemeTokens::for_ui(ui);
    let icon_sz = if height >= 54.0 { 22.0 } else { 17.0 };
    let gap = if label.is_empty() {
        0.0
    } else if center_content {
        6.5
    } else {
        9.0
    };
    let pad_x = if center_content { 10.0 } else { 11.0 };
    let chrome_width = icon_sz + gap + pad_x * 2.0;
    let mut text = egui::text::LayoutJob::simple(
        label.to_owned(),
        FontId::proportional(if height >= 54.0 { 16.0 } else { 14.0 }),
        Color32::PLACEHOLDER,
        width.map_or(f32::INFINITY, |width| (width - chrome_width).max(0.0)),
    );
    text.wrap.max_rows = 1;
    text.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(text);
    let content_w = icon_sz + gap + galley.size().x;
    let desired = vec2(width.unwrap_or(chrome_width + galley.size().x), height);

    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        let active_fill = if pressed && fill == tokens.accent {
            fill.lerp_to_gamma(Color32::BLACK, 0.18)
        } else if pressed {
            tokens.accent
        } else if hovered && fill == tokens.accent {
            fill.lerp_to_gamma(Color32::BLACK, 0.09)
        } else if hovered {
            tokens.bg_card_hover
        } else {
            fill
        };
        let active_text_color = if pressed {
            tokens.accent_fg
        } else {
            text_color
        };

        let active_stroke = if resp.has_focus() {
            Stroke::new(2.0, ui.visuals().hyperlink_color)
        } else if hovered && border == Stroke::NONE && fill == Color32::TRANSPARENT {
            Stroke::NONE
        } else if hovered || pressed {
            Stroke::new(1.0, tokens.accent)
        } else {
            border
        };

        let corner = CornerRadius::same(if height >= 54.0 { 10 } else { 8 });
        ui.painter()
            .rect(rect, corner, active_fill, active_stroke, StrokeKind::Inside);

        let start_x = if center_content {
            rect.center().x - content_w * 0.5
        } else {
            rect.left() + pad_x
        };
        let icon_rect = Rect::from_min_size(
            pos2(start_x, rect.center().y - icon_sz * 0.5),
            vec2(icon_sz, icon_sz),
        );
        icon.paint(ui.painter(), icon_rect, active_text_color);

        let text_pos = pos2(
            start_x + icon_sz + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter()
            .galley(text_pos, galley.clone(), active_text_color);
    }

    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    if galley.elided {
        resp.on_hover_text(label)
    } else {
        resp
    }
}
