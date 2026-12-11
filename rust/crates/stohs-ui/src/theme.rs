//! Refined Windows 11-inspired Light and Dark themes for Stohs (`egui 0.38.0`).
//!
//! Prioritizes crisp typographic hierarchy, accessible WCAG 4.5:1 text contrast,
//! subtle hairline borders, and unmistakable primary action emphasis without visual noise.

use egui::{
    Button, Color32, Context, CornerRadius, FontFamily, FontId, Frame, Margin, RichText, Stroke,
    TextStyle, Ui, Visuals,
};
use stohs_core::CoreResult;
use stohs_core::image_io::{MAX_IMAGE_DIM, RgbaImage, generate_thumbnail};

#[derive(Clone, Copy)]
pub struct ThemeTokens {
    pub bg_canvas: Color32,
    pub bg_nav: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_input: Color32,
    pub border_hairline: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub accent: Color32,
    pub accent_fg: Color32,
    pub danger: Color32,
}

impl ThemeTokens {
    pub const DARK: Self = Self {
        bg_canvas: Color32::from_rgb(24, 24, 27),
        bg_nav: Color32::from_rgb(30, 30, 34),
        bg_card: Color32::from_rgb(37, 37, 42),
        bg_card_hover: Color32::from_rgb(47, 47, 54),
        bg_input: Color32::from_rgb(20, 20, 23),
        border_hairline: Color32::from_rgb(56, 56, 64),
        text_primary: Color32::from_rgb(244, 244, 247),
        text_secondary: Color32::from_rgb(168, 171, 180),
        accent: Color32::from_rgb(0, 120, 212),
        accent_fg: Color32::WHITE,
        danger: Color32::from_rgb(235, 87, 87),
    };

    pub const LIGHT: Self = Self {
        bg_canvas: Color32::from_rgb(243, 244, 247),
        bg_nav: Color32::from_rgb(235, 237, 241),
        bg_card: Color32::from_rgb(255, 255, 255),
        bg_card_hover: Color32::from_rgb(241, 244, 249),
        bg_input: Color32::from_rgb(255, 255, 255),
        border_hairline: Color32::from_rgb(214, 218, 226),
        text_primary: Color32::from_rgb(24, 25, 28),
        text_secondary: Color32::from_rgb(92, 97, 108),
        accent: Color32::from_rgb(0, 103, 192),
        accent_fg: Color32::WHITE,
        danger: Color32::from_rgb(196, 43, 28),
    };

    pub fn for_ui(ui: &Ui) -> Self {
        if ui.visuals().dark_mode {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }
}

/// Apply Stohs typographic scale and high-contrast Light/Dark `Visuals` to `ctx`.
pub fn apply_stohs_theme(ctx: &Context, dark: bool) {
    let tokens = if dark {
        ThemeTokens::DARK
    } else {
        ThemeTokens::LIGHT
    };
    let mut visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = tokens.bg_canvas;
    visuals.window_fill = tokens.bg_card;
    visuals.faint_bg_color = tokens.bg_nav;
    visuals.extreme_bg_color = tokens.bg_input;
    // Leave `override_text_color` as `None` so selected tabs / `selectable_value` honor
    // `visuals.selection.stroke.color` (white on blue accent) instead of forcing dark text.
    visuals.override_text_color = None;
    visuals.error_fg_color = tokens.danger;

    visuals.selection.bg_fill = tokens.accent;
    visuals.selection.stroke = Stroke::new(1.0, tokens.accent_fg);
    visuals.hyperlink_color = if dark {
        Color32::from_rgb(96, 189, 255)
    } else {
        Color32::from_rgb(0, 95, 184)
    };

    visuals.window_stroke = Stroke::new(1.0, tokens.border_hairline);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.slider_trailing_fill = true;

    visuals.widgets.noninteractive.bg_fill = tokens.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = tokens.bg_nav;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens.border_hairline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = if dark {
        Color32::from_rgb(56, 56, 65)
    } else {
        Color32::from_rgb(225, 229, 237)
    };
    visuals.widgets.inactive.weak_bg_fill = tokens.bg_nav;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border_hairline);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = tokens.bg_card_hover;
    visuals.widgets.hovered.weak_bg_fill = tokens.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, tokens.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = if dark {
        Color32::from_rgb(35, 76, 118)
    } else {
        Color32::from_rgb(208, 224, 245)
    };
    visuals.widgets.active.weak_bg_fill = visuals.widgets.active.bg_fill;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, tokens.accent);
    // NOTE: In egui, `Visuals::strong_text_color()` returns `widgets.active.fg_stroke.color`.
    // Keep this `tokens.text_primary` so `.strong()` headings/labels stay high-contrast in Light mode.
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, tokens.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 6.0);
        style.spacing.indent = 16.0;
        style.animation_time = 0.12;
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(19.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(13.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
        ]
        .into();
    });
}

pub fn action_width(ui: &Ui, count: u8) -> f32 {
    let count = f32::from(count);
    ((ui.available_width() - ui.spacing().item_spacing.x * (count - 1.0)) / count)
        .clamp(44.0, 112.0)
}

pub fn action_button(ui: &mut Ui, label: &str, width: f32, primary: bool) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    let button = if primary {
        accent_button(label, tokens)
    } else {
        Button::new(label)
    };
    ui.add_sized(
        egui::vec2(width, 44.0),
        button.corner_radius(8.0).truncate(),
    )
    .on_hover_text(label)
}

pub fn action_name(response: egui::Response, name: &str) -> egui::Response {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name));
    response.on_hover_text(name)
}

/// Draw a primary call-to-action button filled with the accent color and high-contrast text.
pub fn primary_button(ui: &mut Ui, label: &str) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    ui.add(accent_button(label, tokens).min_size(egui::vec2(44.0, 44.0)))
}

fn accent_button(label: &str, tokens: ThemeTokens) -> Button<'_> {
    Button::new(RichText::new(label).color(tokens.accent_fg).strong())
        .fill(tokens.accent)
        .stroke(Stroke::new(1.0, tokens.accent))
        .corner_radius(CornerRadius::same(8))
}

/// Framed card container for grouped controls or empty states.
pub fn section_card_frame(ui: &Ui) -> Frame {
    let tokens = ThemeTokens::for_ui(ui);
    Frame::NONE
        .fill(tokens.bg_card)
        .stroke(Stroke::new(1.0, tokens.border_hairline))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
}

/// Helper to convert `stohs_core::image_io::RgbaImage` directly to an `egui::ColorImage`.
pub fn rgba_to_color_image(img: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.pixels)
}

pub(crate) fn rgba_preview(ctx: &Context, image: &RgbaImage) -> CoreResult<egui::ColorImage> {
    let max_side = ctx
        .input(|input| input.max_texture_side)
        .clamp(1, MAX_IMAGE_DIM as usize) as i32;
    let (width, height) = if image.width >= image.height {
        (max_side, 0)
    } else {
        (0, max_side)
    };
    let bounded = generate_thumbnail(image, width, height, true)?;
    Ok(rgba_to_color_image(bounded.as_ref().unwrap_or(image)))
}
