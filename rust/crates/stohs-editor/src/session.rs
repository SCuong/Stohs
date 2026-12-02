//! Interactive editor session state: selection, z-order, crop/cutout, undo/redo, and auto-copy guard.

use stohs_core::image_io::{PixelRect, RgbaImage};

use crate::history::{EditorCommand, EditorHistory};
use crate::model::{
    Annotation, AnnotationKind, AnnotationStyle, BeautifyConfig, EditorTool, Point2f, Rect2f,
};
use crate::{EditorError, EditorResult};

/// The 8 resize handles around a selected annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl ResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    pub fn position(self, r: Rect2f) -> Point2f {
        let r = r.normalized();
        match self {
            Self::TopLeft => Point2f::new(r.x, r.y),
            Self::Top => Point2f::new(r.x + r.width * 0.5, r.y),
            Self::TopRight => Point2f::new(r.x + r.width, r.y),
            Self::Right => Point2f::new(r.x + r.width, r.y + r.height * 0.5),
            Self::BottomRight => Point2f::new(r.x + r.width, r.y + r.height),
            Self::Bottom => Point2f::new(r.x + r.width * 0.5, r.y + r.height),
            Self::BottomLeft => Point2f::new(r.x, r.y + r.height),
            Self::Left => Point2f::new(r.x, r.y + r.height * 0.5),
        }
    }

    pub fn apply_drag(self, r: Rect2f, dx: f32, dy: f32) -> Rect2f {
        let n = r.normalized();
        let (mut x0, mut y0, mut x1, mut y1) = (n.x, n.y, n.x + n.width, n.y + n.height);
        match self {
            Self::TopLeft => {
                x0 += dx;
                y0 += dy;
            }
            Self::Top => y0 += dy,
            Self::TopRight => {
                x1 += dx;
                y0 += dy;
            }
            Self::Right => x1 += dx,
            Self::BottomRight => {
                x1 += dx;
                y1 += dy;
            }
            Self::Bottom => y1 += dy,
            Self::BottomLeft => {
                x0 += dx;
                y1 += dy;
            }
            Self::Left => x0 += dx,
        }
        Rect2f::from_points(Point2f::new(x0, y0), Point2f::new(x1, y1))
    }
}

/// Complete state for one image editing session (embedded in region overlay or standalone window).
#[derive(Debug)]
pub struct EditorSession {
    base_image: RgbaImage,
    pub active_tool: EditorTool,
    pub default_style: AnnotationStyle,
    pub annotations: Vec<Annotation>,
    pub selected_id: Option<u64>,
    pub crop: Option<PixelRect>,
    pub cutouts: Vec<PixelRect>,
    pub beautify: BeautifyConfig,
    pub is_task_mode: bool,
    pub auto_copy_image_to_clipboard: bool,
    pub suppress_auto_copy_to_clipboard: bool,
    history: EditorHistory,
    next_id: u64,
    next_step_number: u32,
}

impl EditorSession {
    pub fn new(base_image: RgbaImage) -> Self {
        Self {
            base_image,
            active_tool: EditorTool::Rectangle,
            default_style: AnnotationStyle::default(),
            annotations: Vec::new(),
            selected_id: None,
            crop: None,
            cutouts: Vec::new(),
            beautify: BeautifyConfig::default(),
            is_task_mode: false,
            auto_copy_image_to_clipboard: false,
            suppress_auto_copy_to_clipboard: false,
            history: EditorHistory::default(),
            next_id: 1,
            next_step_number: 1,
        }
    }

    pub fn base_image(&self) -> &RgbaImage {
        &self.base_image
    }

    /// Replace the backing screenshot (used when reusing `RegionCaptureWindow` + `EditorView`).
    pub fn reset_with_image(&mut self, base_image: RgbaImage) {
        self.base_image = base_image;
        self.annotations.clear();
        self.selected_id = None;
        self.crop = None;
        self.cutouts.clear();
        self.beautify = BeautifyConfig::default();
        self.history.clear();
        self.next_id = 1;
        self.next_step_number = 1;
    }

    pub fn is_dirty(&self) -> bool {
        !self.annotations.is_empty()
            || self.crop.is_some()
            || !self.cutouts.is_empty()
            || self.beautify.enabled
    }

    /// Strictly respects `after-capture-copy-regression.md`:
    /// - Task-mode auto-copy MUST NOT run when `suppress_auto_copy_to_clipboard` is true.
    /// - Explicit user Copy / Ctrl+C always succeeds independently of this check.
    pub fn should_auto_copy_on_change(&self) -> bool {
        if !self.auto_copy_image_to_clipboard {
            return false;
        }
        !(self.is_task_mode && self.suppress_auto_copy_to_clipboard)
    }

    pub fn add_annotation(&mut self, kind: AnnotationKind, style: Option<AnnotationStyle>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let annotation = Annotation {
            id,
            style: style.unwrap_or_else(|| self.default_style.clone()),
            kind,
        };
        let index = self.annotations.len();
        self.annotations.push(annotation.clone());
        self.selected_id = Some(id);
        self.history
            .push(EditorCommand::AddAnnotation { index, annotation });
        id
    }

    pub fn allocate_step_number(&mut self) -> u32 {
        let n = self.next_step_number;
        self.next_step_number = self.next_step_number.saturating_add(1);
        n
    }

    pub fn select_at(&mut self, pt: Point2f, hit_pad: f32) -> Option<u64> {
        // Top-most annotation (highest z-order = end of Vec) wins.
        for ann in self.annotations.iter().rev() {
            if ann.bounding_rect().contains(pt, hit_pad) {
                self.selected_id = Some(ann.id);
                return Some(ann.id);
            }
        }
        self.selected_id = None;
        None
    }

    pub fn hit_test_resize_handle(&self, pt: Point2f, tolerance: f32) -> Option<ResizeHandle> {
        let sel_id = self.selected_id?;
        let ann = self.annotations.iter().find(|a| a.id == sel_id)?;
        let rect = ann.bounding_rect();
        for handle in ResizeHandle::ALL {
            let hp = handle.position(rect);
            if (hp.x - pt.x).abs() <= tolerance && (hp.y - pt.y).abs() <= tolerance {
                return Some(handle);
            }
        }
        None
    }

    pub fn update_selected_annotation(&mut self, mut mutate: impl FnMut(&mut Annotation)) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some((index, slot)) = self
            .annotations
            .iter_mut()
            .enumerate()
            .find(|(_, a)| a.id == sel_id)
        else {
            return false;
        };
        let before = slot.clone();
        mutate(slot);
        let after = slot.clone();
        if before != after {
            self.history.push(EditorCommand::UpdateAnnotation {
                index,
                before,
                after,
            });
            true
        } else {
            false
        }
    }

    pub fn nudge_selected(&mut self, dx: f32, dy: f32) -> bool {
        self.update_selected_annotation(|ann| ann.translate(dx, dy))
    }

    pub fn delete_selected(&mut self) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some(index) = self.annotations.iter().position(|a| a.id == sel_id) else {
            return false;
        };
        let removed = self.annotations.remove(index);
        self.selected_id = None;
        self.history.push(EditorCommand::RemoveAnnotation {
            index,
            annotation: removed,
        });
        true
    }

    pub fn duplicate_selected(&mut self, offset: f32) -> Option<u64> {
        let sel_id = self.selected_id?;
        let orig = self.annotations.iter().find(|a| a.id == sel_id)?.clone();
        let mut copy = orig;
        copy.translate(offset, offset);
        let id = self.next_id;
        self.next_id += 1;
        copy.id = id;
        let index = self.annotations.len();
        self.annotations.push(copy.clone());
        self.selected_id = Some(id);
        self.history.push(EditorCommand::AddAnnotation {
            index,
            annotation: copy,
        });
        Some(id)
    }

    pub fn bring_to_front(&mut self) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some(from) = self.annotations.iter().position(|a| a.id == sel_id) else {
            return false;
        };
        let to = self.annotations.len().saturating_sub(1);
        self.reorder(from, to)
    }

    pub fn send_to_back(&mut self) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some(from) = self.annotations.iter().position(|a| a.id == sel_id) else {
            return false;
        };
        self.reorder(from, 0)
    }

    pub fn bring_forward(&mut self) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some(from) = self.annotations.iter().position(|a| a.id == sel_id) else {
            return false;
        };
        let to = (from + 1).min(self.annotations.len().saturating_sub(1));
        self.reorder(from, to)
    }

    pub fn send_backward(&mut self) -> bool {
        let Some(sel_id) = self.selected_id else {
            return false;
        };
        let Some(from) = self.annotations.iter().position(|a| a.id == sel_id) else {
            return false;
        };
        let to = from.saturating_sub(1);
        self.reorder(from, to)
    }

    fn reorder(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.annotations.len() || to >= self.annotations.len() {
            return false;
        }
        let item = self.annotations.remove(from);
        self.annotations.insert(to, item);
        self.history
            .push(EditorCommand::ReorderAnnotation { from, to });
        true
    }

    pub fn set_crop(&mut self, rect: PixelRect) -> EditorResult<()> {
        let x0 = rect.x.min(self.base_image.width);
        let y0 = rect.y.min(self.base_image.height);
        let x1 = rect.x.saturating_add(rect.width).min(self.base_image.width);
        let y1 = rect
            .y
            .saturating_add(rect.height)
            .min(self.base_image.height);
        let w = x1.saturating_sub(x0);
        let h = y1.saturating_sub(y0);
        if w == 0 || h == 0 {
            return Err(EditorError::InvalidCrop {
                width: w as i32,
                height: h as i32,
            });
        }
        let before = self.crop;
        let after = Some(PixelRect {
            x: x0,
            y: y0,
            width: w,
            height: h,
        });
        self.crop = after;
        self.history.push(EditorCommand::SetCrop { before, after });
        Ok(())
    }

    pub fn add_cutout(&mut self, rect: PixelRect) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let index = self.cutouts.len();
        self.cutouts.push(rect);
        self.history.push(EditorCommand::AddCutOut { index, rect });
    }

    pub fn set_beautify(&mut self, cfg: BeautifyConfig) {
        if cfg != self.beautify {
            let before = self.beautify.clone();
            self.beautify = cfg.clone();
            self.history
                .push(EditorCommand::SetBeautify { before, after: cfg });
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) -> bool {
        let Some(cmd) = self.history.pop_undo() else {
            return false;
        };
        match cmd {
            EditorCommand::AddAnnotation { index, .. } => {
                if index < self.annotations.len() {
                    self.annotations.remove(index);
                }
                self.selected_id = None;
            }
            EditorCommand::RemoveAnnotation { index, annotation } => {
                let idx = index.min(self.annotations.len());
                self.selected_id = Some(annotation.id);
                self.annotations.insert(idx, annotation);
            }
            EditorCommand::UpdateAnnotation { index, before, .. } => {
                if let Some(slot) = self.annotations.get_mut(index) {
                    *slot = before;
                }
            }
            EditorCommand::ReorderAnnotation { from, to } => {
                if to < self.annotations.len() && from <= self.annotations.len() {
                    let item = self.annotations.remove(to);
                    self.annotations
                        .insert(from.min(self.annotations.len()), item);
                }
            }
            EditorCommand::SetCrop { before, .. } => self.crop = before,
            EditorCommand::AddCutOut { index, .. } => {
                if index < self.cutouts.len() {
                    self.cutouts.remove(index);
                }
            }
            EditorCommand::SetBeautify { before, .. } => self.beautify = before,
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(cmd) = self.history.pop_redo() else {
            return false;
        };
        match cmd {
            EditorCommand::AddAnnotation { index, annotation } => {
                let idx = index.min(self.annotations.len());
                self.selected_id = Some(annotation.id);
                self.annotations.insert(idx, annotation);
            }
            EditorCommand::RemoveAnnotation { index, .. } => {
                if index < self.annotations.len() {
                    self.annotations.remove(index);
                }
                self.selected_id = None;
            }
            EditorCommand::UpdateAnnotation { index, after, .. } => {
                if let Some(slot) = self.annotations.get_mut(index) {
                    *slot = after;
                }
            }
            EditorCommand::ReorderAnnotation { from, to } => {
                if from < self.annotations.len() {
                    let item = self.annotations.remove(from);
                    self.annotations
                        .insert(to.min(self.annotations.len()), item);
                }
            }
            EditorCommand::SetCrop { after, .. } => self.crop = after,
            EditorCommand::AddCutOut { index, rect } => {
                let idx = index.min(self.cutouts.len());
                self.cutouts.insert(idx, rect);
            }
            EditorCommand::SetBeautify { after, .. } => self.beautify = after,
        }
        true
    }
}
