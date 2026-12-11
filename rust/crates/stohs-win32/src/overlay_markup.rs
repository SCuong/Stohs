use stohs_core::config::{RegionDrawingShortcut, RegionDrawingShortcuts, SupportedLanguage};
use stohs_core::image_io::RgbaImage;
use stohs_editor::model::{
    Annotation, AnnotationKind, AnnotationStyle, ColorRgba, Point2f, Rect2f,
};
use stohs_editor::render::render_flattened;
use stohs_editor::session::EditorSession;

use crate::overlay_state::{MonitorInfo, ScreenPoint, ScreenRect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Region,
    Pen,
    Rectangle,
    Ellipse,
    Arrow,
    Highlight,
    Number,
}

pub(super) const COLORS: [(&str, ColorRgba); 5] = [
    ("Red", ColorRgba::PRIMARY_RED),
    ("Yellow", ColorRgba::new(252, 195, 46, 255)),
    ("Blue", ColorRgba::new(46, 155, 255, 255)),
    ("White", ColorRgba::WHITE),
    ("Black", ColorRgba::new(24, 28, 36, 255)),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Tool(Tool),
    Color(usize),
    Hold,
    Undo,
    Redo,
}

const BUTTONS: &[(Action, &str, &str)] = &[
    (Action::Tool(Tool::Region), "Region", "Chọn vùng"),
    (Action::Hold, "Annotate", "Giữ vùng"),
    (Action::Tool(Tool::Pen), "Pen", "Bút"),
    (Action::Tool(Tool::Rectangle), "Box", "Khung"),
    (Action::Tool(Tool::Ellipse), "Oval", "Elip"),
    (Action::Tool(Tool::Arrow), "Arrow", "Mũi tên"),
    (Action::Tool(Tool::Highlight), "Fill", "Tô màu"),
    (Action::Tool(Tool::Number), "Number", "Đánh số"),
    (Action::Color(0), "Red", "Đỏ"),
    (Action::Color(1), "Yellow", "Vàng"),
    (Action::Color(2), "Blue", "Xanh"),
    (Action::Color(3), "White", "Trắng"),
    (Action::Color(4), "Black", "Đen"),
    (Action::Undo, "Undo", "Hoàn tác"),
    (Action::Redo, "Redo", "Làm lại"),
];

pub(super) struct Markup {
    pub tool: Tool,
    pub color: usize,
    hold: bool,
    pub visible: bool,
    pub pressed: Option<Action>,
    pub marks: Vec<Annotation>,
    pub draft: Option<Annotation>,
    redo: Vec<Annotation>,
    start: Point2f,
    origin: ScreenPoint,
    anchor: MonitorInfo,
    language: SupportedLanguage,
    panel: ScreenRect,
    buttons: [ScreenRect; BUTTONS.len()],
    keys: [char; 8],
}

impl Markup {
    pub fn new(
        origin: ScreenPoint,
        anchor: MonitorInfo,
        quick_capture: bool,
        language: SupportedLanguage,
        shortcuts: &RegionDrawingShortcuts,
    ) -> Self {
        let scale = anchor.scale_factor();
        let area = anchor.bounds;
        let unit = (44.0 * scale).round() as i32;
        let margin = (12.0 * scale).round() as i32;
        let padding = (6.0 * scale).round() as i32;
        let columns =
            ((area.width - 2 * (margin + padding)) / unit).clamp(1, BUTTONS.len() as i32 + 1);
        let width = (columns * unit + 2 * padding).min(area.width);
        let x = area.x + (area.width - width) / 2;
        let y = area.y + margin;
        let mut row = 0;
        let mut column = 0;
        let buttons = std::array::from_fn(|i| {
            let span = if BUTTONS[i].0 == Action::Hold {
                2.min(columns)
            } else {
                1
            };
            if column + span > columns {
                column = 0;
                row += 1;
            }
            let rect = ScreenRect::new(
                x + padding + column * unit,
                y + padding + row * unit,
                span * unit,
                unit,
            );
            column += span;
            rect
        });
        Self {
            tool: Tool::Region,
            color: 0,
            hold: !quick_capture,
            visible: true,
            pressed: None,
            marks: Vec::new(),
            draft: None,
            redo: Vec::new(),
            start: Point2f::new(0.0, 0.0),
            origin,
            anchor,
            language,
            panel: ScreenRect::new(x, y, width, (row + 1) * unit + 2 * padding),
            buttons,
            keys: shortcuts.keys(),
        }
    }

    pub fn buttons(&self) -> impl Iterator<Item = (ScreenRect, Action, &'static str)> + '_ {
        BUTTONS
            .iter()
            .zip(self.buttons)
            .filter(|_| self.visible)
            .map(|(&(action, en, vi), bounds)| {
                let label = if self.language == SupportedLanguage::Vietnamese {
                    vi
                } else {
                    en
                };
                (bounds, action, label)
            })
    }

    pub fn panel(&self) -> ScreenRect {
        self.panel
    }

    pub fn covers(&self, point: ScreenPoint) -> bool {
        self.visible && self.panel.contains_point(point)
    }

    pub fn scale(&self) -> f32 {
        self.anchor.scale_factor()
    }

    pub fn finish_region_label(&self) -> &'static str {
        if self.language == SupportedLanguage::Vietnamese {
            "Hoàn tất vùng"
        } else {
            "Finish selection"
        }
    }

    pub fn shortcut_for(&self, action: Action) -> Option<char> {
        use RegionDrawingShortcut as Shortcut;
        let shortcut = match action {
            Action::Tool(Tool::Region) => Shortcut::Region,
            Action::Hold => Shortcut::Hold,
            Action::Tool(Tool::Pen) => Shortcut::Pen,
            Action::Tool(Tool::Rectangle) => Shortcut::Rectangle,
            Action::Tool(Tool::Ellipse) => Shortcut::Ellipse,
            Action::Tool(Tool::Arrow) => Shortcut::Arrow,
            Action::Tool(Tool::Highlight) => Shortcut::Fill,
            Action::Tool(Tool::Number) => Shortcut::Number,
            _ => return None,
        };
        Some(self.keys[shortcut as usize])
    }

    pub fn action_for_key(&self, vk: u16) -> Option<Action> {
        let key = char::from_u32(u32::from(vk))?;
        BUTTONS
            .iter()
            .map(|&(action, _, _)| action)
            .find(|&action| self.shortcut_for(action) == Some(key))
    }

    pub fn hit(&self, pt: ScreenPoint) -> Option<Action> {
        self.buttons()
            .find_map(|(rect, action, _)| rect.contains_point(pt).then_some(action))
    }

    pub fn enabled(&self, action: Action) -> bool {
        match action {
            Action::Undo => !self.marks.is_empty(),
            Action::Redo => !self.redo.is_empty(),
            _ => true,
        }
    }

    pub fn active(&self, action: Action) -> bool {
        matches!(action, Action::Tool(tool) if tool == self.tool)
            || matches!(action, Action::Color(index) if index == self.color)
            || (action == Action::Hold && self.hold)
    }

    pub fn holds_selection(&self) -> bool {
        self.hold || self.tool != Tool::Region
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Tool(tool) => {
                if tool == Tool::Region && self.tool != Tool::Region {
                    self.hold = false;
                }
                self.tool = tool;
            }
            Action::Color(index) => self.color = index,
            Action::Hold => self.hold = !self.hold,
            Action::Undo => self.redo.extend(self.marks.pop()),
            Action::Redo => self.marks.extend(self.redo.pop()),
        }
    }

    pub fn begin(&mut self, cursor: ScreenPoint) {
        if self.marks.len() >= 512 || self.tool == Tool::Region {
            return;
        }
        self.start = self.point(cursor);
        let p = self.start;
        let rect = Rect2f::from_points(p, p);
        let scale = self.anchor.scale_factor();
        let color = COLORS[self.color].1;
        let mut style = AnnotationStyle {
            stroke_color: color,
            stroke_width: 3.0 * scale,
            ..AnnotationStyle::default()
        };
        let kind = match self.tool {
            Tool::Region => return,
            Tool::Pen => AnnotationKind::Freehand { points: vec![p] },
            Tool::Rectangle => AnnotationKind::Rectangle { rect },
            Tool::Ellipse => AnnotationKind::Ellipse { rect },
            Tool::Arrow => AnnotationKind::Arrow { start: p, end: p },
            Tool::Highlight => {
                style.fill_color = ColorRgba { a: 84, ..color };
                style.stroke_color.a = 0;
                AnnotationKind::Rectangle { rect }
            }
            Tool::Number => {
                style.fill_color = color;
                style.text_color = if matches!(self.color, 1 | 3) {
                    COLORS[4].1
                } else {
                    ColorRgba::WHITE
                };
                let number = 1 + self
                    .marks
                    .iter()
                    .filter(|a| matches!(a.kind, AnnotationKind::Step { .. }))
                    .count() as u32;
                AnnotationKind::Step {
                    center: p,
                    radius: 13.0 * scale,
                    number,
                    tail: None,
                }
            }
        };
        self.draft = Some(Annotation {
            id: self.marks.len() as u64 + 1,
            style,
            kind,
        });
    }

    pub fn move_to(&mut self, cursor: ScreenPoint) {
        let p = self.point(cursor);
        if let Some(draft) = &mut self.draft {
            match &mut draft.kind {
                AnnotationKind::Freehand { points } => {
                    if points.last() != Some(&p) {
                        if points.len() == 4096 {
                            points.pop();
                        }
                        points.push(p);
                    }
                }
                AnnotationKind::Rectangle { rect } | AnnotationKind::Ellipse { rect } => {
                    *rect = Rect2f::from_points(self.start, p)
                }
                AnnotationKind::Arrow { end, .. } => *end = p,
                AnnotationKind::Step { center, .. } => *center = p,
                _ => {}
            }
        }
    }

    pub fn finish(&mut self, cursor: ScreenPoint) {
        self.move_to(cursor);
        if let Some(mark) = self.draft.take() {
            let bounds = mark.bounding_rect();
            if bounds.width > 0.0 || bounds.height > 0.0 {
                self.marks.push(mark);
                self.redo.clear();
            }
        }
    }

    fn point(&self, cursor: ScreenPoint) -> Point2f {
        Point2f::new(
            (cursor.x - self.origin.x) as f32,
            (cursor.y - self.origin.y) as f32,
        )
    }

    pub fn flatten(
        &self,
        image: RgbaImage,
        bounds: ScreenRect,
    ) -> stohs_editor::EditorResult<RgbaImage> {
        if self.marks.is_empty() {
            return Ok(image);
        }
        let mut editor = EditorSession::new(image);
        editor.annotations = self.marks.clone();
        let offset = self.point(ScreenPoint::new(bounds.x, bounds.y));
        for mark in &mut editor.annotations {
            mark.translate(-offset.x, -offset.y);
        }
        render_flattened(&editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_wraps_inside_a_mixed_dpi_monitor_and_sets_capture_mode() {
        let bounds = ScreenRect::new(-640, -120, 640, 480);
        let monitor = MonitorInfo {
            bounds,
            work_area: bounds,
            dpi_x: 144,
            primary: false,
        };
        let mut state = Markup::new(
            ScreenPoint::new(-640, -120),
            monitor,
            true,
            SupportedLanguage::Vietnamese,
            &RegionDrawingShortcuts::default(),
        );
        assert!(!state.hold);
        let buttons = state.buttons().collect::<Vec<_>>();
        assert!(
            buttons
                .iter()
                .all(|(button, _, _)| bounds.contains_rect(*button))
        );
        assert!(
            buttons
                .last()
                .is_some_and(|(button, _, _)| button.y > buttons[0].0.y)
        );
        let (pen, _, _) = buttons[2];
        assert_eq!(buttons[2].2, "Bút");
        assert_eq!(
            state.hit(ScreenPoint::new(pen.x + 1, pen.y + 1)),
            Some(Action::Tool(Tool::Pen))
        );
        state.apply(Action::Tool(Tool::Pen));
        assert!(state.holds_selection());
        state.apply(Action::Tool(Tool::Region));
        assert!(!state.holds_selection());
        state.visible = false;
        assert_eq!(state.buttons().count(), 0);

        for (width, wraps) in [(375, true), (1024, false), (1440, false)] {
            let bounds = ScreenRect::new(0, 0, width, 768);
            let monitor = MonitorInfo {
                bounds,
                work_area: bounds,
                dpi_x: 96,
                primary: true,
            };
            let state = Markup::new(
                ScreenPoint::new(0, 0),
                monitor,
                true,
                SupportedLanguage::English,
                &RegionDrawingShortcuts::default(),
            );
            assert!(bounds.contains_rect(state.panel()));
            let buttons = state.buttons().collect::<Vec<_>>();
            assert_eq!(buttons.len(), 15);
            assert!(buttons.iter().all(|(_, _, label)| *label != "Capture"));
            assert_eq!(buttons[0].0.y != buttons[14].0.y, wraps);
            assert!(buttons.iter().all(|(button, _, _)| {
                button.width >= 44 && button.height == 44 && state.panel().contains_rect(*button)
            }));
        }
    }

    #[test]
    fn region_key_stays_on_region_tool_and_rearms_quick_capture_after_drawing() {
        let bounds = ScreenRect::new(0, 0, 1024, 768);
        let monitor = MonitorInfo {
            bounds,
            work_area: bounds,
            dpi_x: 96,
            primary: true,
        };
        let mut shortcuts = RegionDrawingShortcuts::default();
        shortcuts.set(RegionDrawingShortcut::Region, 'G');
        let mut state = Markup::new(
            ScreenPoint::new(0, 0),
            monitor,
            true,
            SupportedLanguage::English,
            &shortcuts,
        );
        let key = u16::from(b'G');
        let region = Action::Tool(Tool::Region);
        assert_eq!(state.action_for_key(key), Some(region));
        let pen = Action::Tool(Tool::Pen);
        assert_eq!(state.action_for_key(u16::from(b'P')), Some(pen));
        state.apply(pen);
        assert!(state.holds_selection());
        assert_eq!(state.action_for_key(key), Some(region));
        assert_eq!(state.shortcut_for(region), Some('G'));
        state.apply(region);
        assert!(!state.holds_selection());

        state.apply(Action::Hold);
        state.apply(region);
        assert!(state.holds_selection());
        state.apply(pen);
        assert_eq!(state.action_for_key(key), Some(region));
        state.apply(region);
        assert!(!state.holds_selection());
    }

    #[test]
    fn capture_composites_marks_in_crop_coordinates_and_undo_restores_pixels()
    -> stohs_editor::EditorResult<()> {
        let bounds = ScreenRect::new(-512, -96, 1024, 768);
        let monitor = MonitorInfo {
            bounds,
            work_area: bounds,
            dpi_x: 96,
            primary: false,
        };
        let mut state = Markup::new(
            ScreenPoint::new(bounds.x, bounds.y),
            monitor,
            true,
            SupportedLanguage::English,
            &RegionDrawingShortcuts::default(),
        );
        assert_eq!(
            state.action_for_key(u16::from(b'F')),
            Some(Action::Tool(Tool::Highlight))
        );
        assert_eq!(state.action_for_key(u16::from(b'V')), None);
        let crop = ScreenRect::new(-160, 24, 56, 56);
        let mut input = RgbaImage::new(56, 56)?;
        input.pixels.fill(255);
        state.apply(Action::Tool(Tool::Rectangle));
        state.apply(Action::Color(2));
        state.begin(ScreenPoint::new(crop.x + 3, crop.y + 5));
        state.finish(ScreenPoint::new(crop.x + 42, crop.y + 31));
        let added = state.flatten(input.clone(), crop)?;
        let i = ((5 * 56) + 19) * 4;
        assert_eq!(&added.pixels[i..i + 4], &[46, 155, 255, 255]);
        assert_eq!(&added.pixels[..4], &[255; 4]);
        state.apply(Action::Undo);
        assert_eq!(state.flatten(input.clone(), crop)?, input);
        state.apply(Action::Redo);
        assert_eq!(state.flatten(input, crop)?, added);
        Ok(())
    }
}
