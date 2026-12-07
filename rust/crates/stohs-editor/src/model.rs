//! Annotation types, styles, and all 21 editor tools matching `Stohs.ImageEditor`.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// All 21 tools from `Stohs.ImageEditor.Core.Annotations.EditorTool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum EditorTool {
    Select,
    #[default]
    Rectangle,
    Ellipse,
    Line,
    Arrow,
    Freehand,
    Text,
    SpeechBalloon,
    Step,
    Image,
    Clone,
    Emoji,
    Cursor,
    Highlight,
    SmartEraser,
    Blur,
    Pixelate,
    Magnify,
    Spotlight,
    Crop,
    CutOut,
}

impl EditorTool {
    pub const ALL: [Self; 21] = [
        Self::Select,
        Self::Rectangle,
        Self::Ellipse,
        Self::Line,
        Self::Arrow,
        Self::Freehand,
        Self::Text,
        Self::SpeechBalloon,
        Self::Step,
        Self::Image,
        Self::Clone,
        Self::Emoji,
        Self::Cursor,
        Self::Highlight,
        Self::SmartEraser,
        Self::Blur,
        Self::Pixelate,
        Self::Magnify,
        Self::Spotlight,
        Self::Crop,
        Self::CutOut,
    ];

    /// Keyboard shortcut letter matching `ToolbarCustomizationItemViewModel.cs`.
    pub fn shortcut_key(self) -> char {
        match self {
            Self::Select => 'V',
            Self::Rectangle => 'R',
            Self::Ellipse => 'E',
            Self::Line => 'L',
            Self::Arrow => 'A',
            Self::Freehand => 'F',
            Self::Text => 'T',
            Self::SpeechBalloon => 'O',
            Self::Step => 'N',
            Self::Image => 'I',
            Self::Clone => 'D',
            Self::Emoji => 'J',
            Self::Cursor => 'K',
            Self::Highlight => 'H',
            Self::SmartEraser => 'W',
            Self::Blur => 'B',
            Self::Pixelate => 'P',
            Self::Magnify => 'M',
            Self::Spotlight => 'S',
            Self::Crop => 'C',
            Self::CutOut => 'U',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BorderStyle {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
    DashDotDot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArrowStyle {
    #[default]
    Classic,
    Modern,
    Double,
    Basic,
    Line,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StepType {
    #[default]
    Numeric,
    UppercaseLetter,
    LowercaseLetter,
    UppercaseRoman,
    LowercaseRoman,
}

impl StepType {
    /// Format a 1-based step index identically to `StepTypeFormatter.Format` in C#.
    pub fn format(self, value: u32) -> String {
        if value == 0 {
            return "0".to_string();
        }
        match self {
            Self::Numeric => value.to_string(),
            Self::UppercaseLetter => format_alpha(value, true),
            Self::LowercaseLetter => format_alpha(value, false),
            Self::UppercaseRoman => format_roman(value, true),
            Self::LowercaseRoman => format_roman(value, false),
        }
    }
}

fn format_alpha(mut current: u32, upper: bool) -> String {
    let mut chars = Vec::new();
    while current > 0 {
        current -= 1;
        let letter = (b'A' + (current % 26) as u8) as char;
        chars.push(if upper {
            letter
        } else {
            letter.to_ascii_lowercase()
        });
        current /= 26;
    }
    chars.into_iter().rev().collect()
}

fn format_roman(mut remaining: u32, upper: bool) -> String {
    const TABLE: &[(u32, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in TABLE {
        while remaining >= val {
            out.push_str(sym);
            remaining -= val;
        }
    }
    if upper { out } else { out.to_ascii_lowercase() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);
    pub const PRIMARY_RED: Self = Self::new(242, 60, 60, 255);
    pub const WHITE: Self = Self::new(250, 250, 250, 255);
    pub const BLACK: Self = Self::new(0, 0, 0, 255);
    pub const YELLOW_HIGHLIGHT: Self = Self::new(255, 255, 0, 128);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point2f {
    pub x: f32,
    pub y: f32,
}

impl Point2f {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Rectangle in canvas coordinates (may be inverted during user drag; `normalized()` fixes it).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect2f {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect2f {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_points(a: Point2f, b: Point2f) -> Self {
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = a.x.max(b.x);
        let max_y = a.y.max(b.y);
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        }
    }

    pub fn normalized(self) -> Self {
        let x = if self.width < 0.0 {
            self.x + self.width
        } else {
            self.x
        };
        let y = if self.height < 0.0 {
            self.y + self.height
        } else {
            self.y
        };
        Self {
            x,
            y,
            width: self.width.abs(),
            height: self.height.abs(),
        }
    }

    pub fn contains(self, pt: Point2f, pad: f32) -> bool {
        let r = self.normalized();
        pt.x >= r.x - pad
            && pt.x <= r.x + r.width + pad
            && pt.y >= r.y - pad
            && pt.y <= r.y + r.height + pad
    }

    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnotationStyle {
    pub stroke_color: ColorRgba,
    pub fill_color: ColorRgba,
    pub text_color: ColorRgba,
    pub stroke_width: f32,
    pub corner_radius: f32,
    pub border_style: BorderStyle,
    pub arrow_style: ArrowStyle,
    pub font_size: f32,
    pub blur_radius: f32,
    pub pixel_size: f32,
    pub magnify_factor: f32,
    pub spotlight_dim_alpha: u8,
    pub step_type: StepType,
    pub shadow: bool,
}

impl Default for AnnotationStyle {
    fn default() -> Self {
        Self {
            stroke_color: ColorRgba::PRIMARY_RED,
            fill_color: ColorRgba::TRANSPARENT,
            text_color: ColorRgba::WHITE,
            stroke_width: 4.0,
            corner_radius: 4.0,
            border_style: BorderStyle::Solid,
            arrow_style: ArrowStyle::Classic,
            font_size: 24.0,
            blur_radius: 15.0,
            pixel_size: 16.0,
            magnify_factor: 2.0,
            spotlight_dim_alpha: 160,
            step_type: StepType::Numeric,
            shadow: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnnotationKind {
    Rectangle {
        rect: Rect2f,
    },
    Ellipse {
        rect: Rect2f,
    },
    Line {
        start: Point2f,
        end: Point2f,
    },
    Arrow {
        start: Point2f,
        end: Point2f,
    },
    Freehand {
        points: Vec<Point2f>,
    },
    Highlight {
        rect: Rect2f,
    },
    SmartEraser {
        rect: Rect2f,
    },
    Blur {
        rect: Rect2f,
    },
    Pixelate {
        rect: Rect2f,
    },
    Magnify {
        rect: Rect2f,
        ellipse: bool,
    },
    Spotlight {
        rect: Rect2f,
        ellipse: bool,
    },
    Step {
        center: Point2f,
        radius: f32,
        number: u32,
        tail: Option<Point2f>,
    },
    Text {
        rect: Rect2f,
        text: String,
    },
    SpeechBalloon {
        rect: Rect2f,
        text: String,
        tail: Option<Point2f>,
    },
    CloneStamp {
        src_origin: Point2f,
        dst_rect: Rect2f,
    },
    StickerEmoji {
        rect: Rect2f,
        label: String,
    },
    OverlayImage {
        rect: Rect2f,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    pub style: AnnotationStyle,
    pub kind: AnnotationKind,
}

impl Annotation {
    pub fn bounding_rect(&self) -> Rect2f {
        match &self.kind {
            AnnotationKind::Rectangle { rect }
            | AnnotationKind::Ellipse { rect }
            | AnnotationKind::Highlight { rect }
            | AnnotationKind::SmartEraser { rect }
            | AnnotationKind::Blur { rect }
            | AnnotationKind::Pixelate { rect }
            | AnnotationKind::Magnify { rect, .. }
            | AnnotationKind::Spotlight { rect, .. }
            | AnnotationKind::Text { rect, .. }
            | AnnotationKind::SpeechBalloon { rect, .. }
            | AnnotationKind::StickerEmoji { rect, .. }
            | AnnotationKind::OverlayImage { rect, .. } => rect.normalized(),
            AnnotationKind::CloneStamp { dst_rect, .. } => dst_rect.normalized(),
            AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
                Rect2f::from_points(*start, *end)
            }
            AnnotationKind::Step { center, radius, .. } => Rect2f::new(
                center.x - *radius,
                center.y - *radius,
                radius * 2.0,
                radius * 2.0,
            ),
            AnnotationKind::Freehand { points } => {
                if points.is_empty() {
                    return Rect2f::new(0.0, 0.0, 0.0, 0.0);
                }
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for p in points {
                    min_x = min_x.min(p.x);
                    min_y = min_y.min(p.y);
                    max_x = max_x.max(p.x);
                    max_y = max_y.max(p.y);
                }
                Rect2f::new(min_x, min_y, max_x - min_x, max_y - min_y)
            }
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match &mut self.kind {
            AnnotationKind::Rectangle { rect }
            | AnnotationKind::Ellipse { rect }
            | AnnotationKind::Highlight { rect }
            | AnnotationKind::SmartEraser { rect }
            | AnnotationKind::Blur { rect }
            | AnnotationKind::Pixelate { rect }
            | AnnotationKind::Magnify { rect, .. }
            | AnnotationKind::Spotlight { rect, .. }
            | AnnotationKind::Text { rect, .. }
            | AnnotationKind::StickerEmoji { rect, .. }
            | AnnotationKind::OverlayImage { rect, .. } => *rect = rect.translate(dx, dy),
            AnnotationKind::SpeechBalloon { rect, tail, .. } => {
                *rect = rect.translate(dx, dy);
                if let Some(t) = tail {
                    t.x += dx;
                    t.y += dy;
                }
            }
            AnnotationKind::CloneStamp {
                src_origin: _,
                dst_rect,
            } => *dst_rect = dst_rect.translate(dx, dy),
            AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
                start.x += dx;
                start.y += dy;
                end.x += dx;
                end.y += dy;
            }
            AnnotationKind::Step { center, tail, .. } => {
                center.x += dx;
                center.y += dy;
                if let Some(t) = tail {
                    t.x += dx;
                    t.y += dy;
                }
            }
            AnnotationKind::Freehand { points } => {
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
        }
    }

    /// Update bounding rect from a move/resize operation in Select mode.
    pub fn set_bounding_rect(&mut self, new_rect: Rect2f) {
        let old = self.bounding_rect();
        let r = new_rect.normalized();
        match &mut self.kind {
            AnnotationKind::Rectangle { rect }
            | AnnotationKind::Ellipse { rect }
            | AnnotationKind::Highlight { rect }
            | AnnotationKind::SmartEraser { rect }
            | AnnotationKind::Blur { rect }
            | AnnotationKind::Pixelate { rect }
            | AnnotationKind::Magnify { rect, .. }
            | AnnotationKind::Spotlight { rect, .. }
            | AnnotationKind::Text { rect, .. }
            | AnnotationKind::SpeechBalloon { rect, .. }
            | AnnotationKind::StickerEmoji { rect, .. }
            | AnnotationKind::OverlayImage { rect, .. } => *rect = r,
            AnnotationKind::CloneStamp { dst_rect, .. } => *dst_rect = r,
            AnnotationKind::Step { center, radius, .. } => {
                *center = Point2f::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
                *radius = (r.width.min(r.height) * 0.5).max(4.0);
            }
            AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
                *start = Point2f::new(r.x, r.y);
                *end = Point2f::new(r.x + r.width, r.y + r.height);
            }
            AnnotationKind::Freehand { points } => {
                let dx = r.x - old.x;
                let dy = r.y - old.y;
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
        }
    }
}

/// Optional Beautify / Padding / Gradient frame around the captured image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeautifyConfig {
    pub enabled: bool,
    pub padding: u32,
    pub corner_radius: f32,
    pub shadow_alpha: u8,
    pub shadow_offset_y: i32,
    pub bg_color_start: ColorRgba,
    pub bg_color_end: ColorRgba,
}

impl Default for BeautifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            padding: 40,
            corner_radius: 16.0,
            shadow_alpha: 90,
            shadow_offset_y: 8,
            bg_color_start: ColorRgba::new(221, 36, 118, 255),
            bg_color_end: ColorRgba::new(255, 81, 47, 255),
        }
    }
}
