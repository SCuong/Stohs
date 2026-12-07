//! Interactive editor session state: selection, z-order, crop/cutout, undo/redo, and auto-copy guard.

use std::sync::Arc;

use stohs_core::image_io::{PixelRect, RgbaImage};

use crate::history::{CanvasSnapshot, EditorCommand, EditorHistory};
use crate::model::{
    Annotation, AnnotationKind, AnnotationStyle, BeautifyConfig, EditorTool, Point2f, Rect2f,
};
use crate::photo_filter::PhotoFilter;
use crate::photo_project::{PhotoLayer, PhotoProject};
use crate::photo_selection::{MarqueeShape, SelectionEdit, SelectionMode};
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
    base_image: Arc<RgbaImage>,
    original_image: Arc<RgbaImage>,
    photo_project: Option<Arc<PhotoProject>>,
    original_photo_project: Option<Arc<PhotoProject>>,
    pub photo_selection: Option<Arc<RgbaImage>>,
    pub last_photo_selection: Option<Arc<RgbaImage>>,
    pub active_tool: EditorTool,
    pub default_style: AnnotationStyle,
    pub annotations: Vec<Annotation>,
    pub selected_id: Option<u64>,
    pub crop: Option<PixelRect>,
    pub beautify: BeautifyConfig,
    initial_beautify: BeautifyConfig,
    pub is_task_mode: bool,
    pub auto_copy_image_to_clipboard: bool,
    pub suppress_auto_copy_to_clipboard: bool,
    history: EditorHistory,
    next_id: u64,
    next_step_number: u32,
}

impl EditorSession {
    pub fn new(base_image: RgbaImage) -> Self {
        let base_image = Arc::new(base_image);
        Self {
            original_image: Arc::clone(&base_image),
            base_image,
            photo_project: None,
            original_photo_project: None,
            photo_selection: None,
            last_photo_selection: None,
            active_tool: EditorTool::Rectangle,
            default_style: AnnotationStyle::default(),
            annotations: Vec::new(),
            selected_id: None,
            crop: None,
            beautify: BeautifyConfig::default(),
            initial_beautify: BeautifyConfig::default(),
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

    pub fn open_photo_project(&mut self, project: PhotoProject) {
        self.photo_selection.clone_from(&project.selection);
        let project = Arc::new(project);
        self.original_photo_project = Some(Arc::clone(&project));
        self.photo_project = Some(project);
    }

    pub fn photo_project(&self) -> Option<&PhotoProject> {
        self.photo_project.as_deref()
    }

    pub fn select_photo_layer(&mut self, index: usize) {
        if let Some(project) = &mut self.photo_project
            && index < project.layers.len()
            && index != project.active
        {
            Arc::make_mut(project).active = index;
        }
    }

    pub fn edit_photo_layers(&mut self, apply: impl FnOnce(&mut PhotoProject) -> bool) -> bool {
        let before = Arc::new(self.snapshot());
        let active = self.photo_project.get_or_insert_with(|| {
            let mut project = PhotoProject::from_image(Arc::clone(&self.base_image));
            project.selection.clone_from(&self.photo_selection);
            Arc::new(project)
        });
        if !apply(Arc::make_mut(active)) {
            self.restore(&before);
            return false;
        }
        let after = Arc::new(self.snapshot());
        self.history
            .push(EditorCommand::ReplaceCanvas { before, after });
        true
    }

    pub fn import_photo_layer(&mut self, image: RgbaImage, name: String) -> bool {
        self.edit_photo_layers(|project| {
            if project.layers.len() >= crate::photo_project::MAX_LAYERS
                || !project.fits_layer_bytes(image.pixels.len(), 0)
            {
                return false;
            }
            let x = (project.width as i32 - image.width as i32) / 2;
            let y = (project.height as i32 - image.height as i32) / 2;
            let mut layer = PhotoLayer::new(name, Arc::new(image));
            layer.x = x;
            layer.y = y;
            project.insert_above(layer);
            true
        })
    }

    pub fn select_photo_rect(&mut self, rect: Rect2f) -> EditorResult<bool> {
        self.select_photo_marquee(rect, MarqueeShape::Rectangle, SelectionMode::Replace)
    }

    pub fn select_photo_marquee(
        &mut self,
        rect: Rect2f,
        shape: MarqueeShape,
        mode: SelectionMode,
    ) -> EditorResult<bool> {
        let width = self.base_image.width;
        let height = self.base_image.height;
        let rect = match shape {
            MarqueeShape::Row => Rect2f::new(0.0, rect.y.floor(), width as f32, 1.0),
            MarqueeShape::Column => Rect2f::new(rect.x.floor(), 0.0, 1.0, height as f32),
            _ => rect,
        };
        let rect = rect.normalized();
        let left = rect.x.floor().clamp(0.0, width as f32) as u32;
        let top = rect.y.floor().clamp(0.0, height as f32) as u32;
        let right = (rect.x + rect.width).ceil().clamp(0.0, width as f32) as u32;
        let bottom = (rect.y + rect.height).ceil().clamp(0.0, height as f32) as u32;
        if left >= right || top >= bottom {
            return Ok(false);
        }
        if self.photo_selection.is_none()
            && matches!(mode, SelectionMode::Subtract | SelectionMode::Intersect)
        {
            return Ok(false);
        }
        let mut mask = self.new_photo_selection_mask()?;
        if shape == MarqueeShape::Ellipse {
            let (Some(rect), Some(mut pixmap)) = (
                tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height),
                tiny_skia::PixmapMut::from_bytes(&mut mask.pixels, width, height),
            ) else {
                return Ok(false);
            };
            let mut path = tiny_skia::PathBuilder::new();
            path.push_oval(rect);
            let Some(path) = path.finish() else {
                return Ok(false);
            };
            let mut paint = tiny_skia::Paint::default();
            paint.set_color(tiny_skia::Color::WHITE);
            pixmap.fill_path(
                &path,
                &paint,
                tiny_skia::FillRule::Winding,
                tiny_skia::Transform::identity(),
                None,
            );
            for pixel in mask.pixels.as_chunks_mut::<4>().0 {
                pixel[..3].fill(255);
            }
        } else {
            for row in mask
                .pixels
                .chunks_exact_mut(width as usize * 4)
                .take(bottom as usize)
                .skip(top as usize)
            {
                row[left as usize * 4..right as usize * 4].fill(255);
            }
        }
        let nonempty = match (mode, &self.photo_selection) {
            (SelectionMode::Replace, _) | (_, None) => true,
            (_, Some(current)) => mode.combine(&mut mask, current),
        };
        Ok(self.set_photo_selection(nonempty.then(|| Arc::new(mask))))
    }

    fn new_photo_selection_mask(&self) -> EditorResult<RgbaImage> {
        let (width, height) = (self.base_image.width, self.base_image.height);
        let bytes = width as usize * height as usize * 4;
        if let Some(project) = self.photo_project() {
            let existing = project
                .selection
                .as_ref()
                .map_or(0, |mask| mask.pixels.len());
            if !project.fits_layer_bytes(bytes, existing) {
                return Err(EditorError::LayeredCanvasOperation);
            }
        }
        Ok(RgbaImage::new(width, height)?)
    }

    pub fn modify_photo_selection(
        &mut self,
        edit: SelectionEdit,
        radius: f32,
    ) -> EditorResult<bool> {
        let mut mask = match &self.photo_selection {
            Some(mask) => mask.as_ref().clone(),
            None if edit == SelectionEdit::Inverse => self.new_photo_selection_mask()?,
            None => return Ok(false),
        };
        let nonempty = edit.apply(&mut mask, radius);
        Ok(self.set_photo_selection(nonempty.then(|| Arc::new(mask))))
    }

    pub fn set_photo_selection(&mut self, selection: Option<Arc<RgbaImage>>) -> bool {
        if self.photo_selection == selection {
            return false;
        }
        let before = Arc::new(self.snapshot());
        if self.photo_selection.is_some() {
            self.last_photo_selection.clone_from(&self.photo_selection);
        }
        self.photo_selection = selection;
        if let Some(project) = &mut self.photo_project {
            Arc::make_mut(project)
                .selection
                .clone_from(&self.photo_selection);
        }
        let after = Arc::new(self.snapshot());
        self.history
            .push(EditorCommand::ReplaceCanvas { before, after });
        true
    }

    pub fn reselect_photo(&mut self) -> bool {
        self.last_photo_selection
            .clone()
            .is_some_and(|selection| self.set_photo_selection(Some(selection)))
    }

    pub fn new_photo_layer(&mut self) -> bool {
        self.edit_photo_layers(|project| {
            let bytes = project.width as usize * project.height as usize * 4;
            if project.layers.len() >= crate::photo_project::MAX_LAYERS
                || !project.fits_layer_bytes(bytes, 0)
            {
                return false;
            }
            let Ok(image) = RgbaImage::new(project.width, project.height) else {
                return false;
            };
            let name = format!("Layer {}", project.layers.len() + 1);
            project.insert_above(PhotoLayer::new(name, Arc::new(image)));
            true
        })
    }

    pub fn duplicate_photo_layer(&mut self) -> bool {
        self.edit_photo_layers(|project| {
            let end = project.subtree_end(project.active);
            let subtree = &project.layers[project.active..end];
            if project.layers.len() + subtree.len() > crate::photo_project::MAX_LAYERS
                || !project.fits_layer_bytes(subtree.iter().map(PhotoLayer::pixel_bytes).sum(), 0)
            {
                return false;
            }
            let mut duplicate = subtree.to_vec();
            duplicate[0].name.push_str(" copy");
            duplicate
                .iter_mut()
                .for_each(|layer| layer.background = false);
            project.layers.splice(end..end, duplicate);
            project.active = end;
            true
        })
    }

    pub fn new_photo_group(&mut self, wrap_active: bool) -> bool {
        self.edit_photo_layers(|project| {
            if project.layers.len() >= crate::photo_project::MAX_LAYERS {
                return false;
            }
            let number = 1 + project
                .layers
                .iter()
                .filter(|layer| layer.is_group())
                .count();
            let mut group = PhotoLayer::group(format!("Group {number}"));
            if wrap_active {
                let start = project.active;
                let end = project.subtree_end(start);
                if project.layers[start].lock_all
                    || project.layers[start..end]
                        .iter()
                        .any(|layer| layer.depth >= 16)
                {
                    return false;
                }
                group.depth = project.layers[start].depth;
                for child in &mut project.layers[start..end] {
                    child.depth += 1;
                }
                project.layers.insert(start, group);
            } else {
                project.insert_above(group);
            }
            true
        })
    }

    pub fn ungroup_photo_layer(&mut self) -> bool {
        self.edit_photo_layers(|project| {
            let start = project.active;
            let end = project.subtree_end(start);
            let group = &project.layers[start];
            if !group.is_group() || group.lock_all || project.layers.len() == 1 {
                return false;
            }
            for child in &mut project.layers[start + 1..end] {
                child.depth -= 1;
            }
            project.layers.remove(start);
            project.active = start.min(project.layers.len() - 1);
            true
        })
    }

    pub fn paint_photo_layer(&mut self, points: &[Point2f]) -> EditorResult<bool> {
        let Some(project) = &self.photo_project else {
            return Ok(false);
        };
        if !self.can_adjust_photo_layer() {
            return Ok(false);
        }
        let layer = &project.layers[project.active];
        let output = crate::render::paint_photo_stroke(
            layer,
            points,
            &self.default_style,
            self.photo_selection.as_deref(),
        )?;
        if layer.image.as_deref() == Some(&output) {
            return Ok(false);
        }
        Ok(self.edit_photo_layers(|project| {
            project.layers[project.active].image = Some(Arc::new(output));
            true
        }))
    }

    pub fn replace_photo_mask(&mut self, image: RgbaImage) -> bool {
        self.edit_photo_layers(|project| {
            let layer = &project.layers[project.active];
            let removed = layer.mask.as_ref().map_or(0, |mask| mask.pixels.len());
            if (image.width, image.height) != (project.width, project.height)
                || layer.lock_all
                || !project.fits_layer_bytes(image.pixels.len(), removed)
            {
                return false;
            }
            let layer = &mut project.layers[project.active];
            layer.mask = Some(Arc::new(image));
            layer.mask_enabled = true;
            true
        })
    }

    pub fn photo_adjustment_image(&self) -> &RgbaImage {
        self.photo_project
            .as_ref()
            .and_then(|project| project.layers[project.active].image.as_deref())
            .unwrap_or(&self.base_image)
    }

    pub fn can_adjust_photo_layer(&self) -> bool {
        self.photo_project.as_ref().is_none_or(|project| {
            let layer = &project.layers[project.active];
            !layer.is_group() && layer.visible && !layer.lock_all && !layer.lock_pixels
        })
    }

    /// Replace the backing screenshot (used when reusing `RegionCaptureWindow` + `EditorView`).
    pub fn reset_with_image(&mut self, base_image: RgbaImage) {
        self.base_image = Arc::new(base_image);
        self.original_image = Arc::clone(&self.base_image);
        self.photo_project = None;
        self.original_photo_project = None;
        self.photo_selection = None;
        self.last_photo_selection = None;
        self.annotations.clear();
        self.selected_id = None;
        self.crop = None;
        self.beautify = BeautifyConfig::default();
        self.initial_beautify = BeautifyConfig::default();
        self.history.clear();
        self.next_id = 1;
        self.next_step_number = 1;
    }

    pub fn is_dirty(&self) -> bool {
        !self.annotations.is_empty()
            || self.crop.is_some()
            || !Arc::ptr_eq(&self.original_image, &self.base_image)
            || self.photo_project.as_deref().map(|project| &project.layers)
                != self
                    .original_photo_project
                    .as_deref()
                    .map(|project| &project.layers)
            || (self.photo_project.is_some()
                && self.photo_selection.as_ref()
                    != self
                        .original_photo_project
                        .as_ref()
                        .and_then(|project| project.selection.as_ref()))
            || ((self.beautify.enabled || self.initial_beautify.enabled)
                && self.beautify != self.initial_beautify)
    }

    /// Show the initial task preview without counting it as a user's edit.
    pub fn enable_initial_beautify(&mut self) {
        self.beautify.enabled = true;
        self.initial_beautify = self.beautify.clone();
    }

    pub fn apply_photo_adjustment(
        &mut self,
        adjustment: stohs_core::image_effects::PhotoAdjustment,
    ) {
        if !self.can_adjust_photo_layer() {
            return;
        }
        self.edit_photo_pixels(|image, selection, x, y| {
            let mut output = image.clone();
            apply_in_selection(adjustment, &mut output, selection, x, y);
            output
        });
    }

    pub fn apply_photo_filter(&mut self, filter: PhotoFilter) -> bool {
        self.can_adjust_photo_layer()
            && self.edit_photo_pixels(|image, selection, x, y| {
                filter.apply(image, |px, py| {
                    selection.map_or(255, |mask| {
                        crate::photo_project::selection_coverage(
                            mask,
                            i64::from(px) + i64::from(x),
                            i64::from(py) + i64::from(y),
                        )
                    })
                })
            })
    }

    fn edit_photo_pixels(
        &mut self,
        edit: impl FnOnce(&RgbaImage, Option<&RgbaImage>, i32, i32) -> RgbaImage,
    ) -> bool {
        if self.photo_project.is_some() {
            let selection = self.photo_selection.clone();
            return self.edit_photo_layers(|project| {
                let layer = &mut project.layers[project.active];
                let Some(image) = layer.image.as_deref() else {
                    return false;
                };
                let output = edit(image, selection.as_deref(), layer.x, layer.y);
                if output == *image {
                    return false;
                }
                layer.image = Some(Arc::new(output));
                true
            });
        }
        let adjusted = edit(&self.base_image, self.photo_selection.as_deref(), 0, 0);
        if adjusted == *self.base_image {
            return false;
        }
        let before = Arc::new(self.snapshot());
        self.base_image = Arc::new(adjusted);
        let after = Arc::new(self.snapshot());
        self.history
            .push(EditorCommand::ReplaceCanvas { before, after });
        true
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
        let index = self.annotations.len();
        let annotation = self.append_annotation(kind, style);
        let id = annotation.id;
        self.history
            .push(EditorCommand::AddAnnotation { index, annotation });
        id
    }

    fn append_annotation(
        &mut self,
        kind: AnnotationKind,
        style: Option<AnnotationStyle>,
    ) -> Annotation {
        let id = self.next_id;
        self.next_id += 1;
        let annotation = Annotation {
            id,
            style: style.unwrap_or_else(|| self.default_style.clone()),
            kind,
        };
        self.annotations.push(annotation.clone());
        self.selected_id = Some(id);
        annotation
    }

    pub fn add_image_annotation(&mut self, image: RgbaImage, rect: Rect2f) {
        self.add_annotation(image_annotation(image, rect), None);
    }

    pub fn insert_image(
        &mut self,
        image: RgbaImage,
        placement: ImagePlacement,
    ) -> EditorResult<()> {
        if self.photo_project.is_some() && placement != ImagePlacement::Center {
            return Err(EditorError::LayeredCanvasOperation);
        }
        let canvas = self.crop.unwrap_or(PixelRect {
            x: 0,
            y: 0,
            width: self.base_image.width,
            height: self.base_image.height,
        });
        let (w, h) = (image.width, image.height);
        if placement == ImagePlacement::Center {
            let x = canvas.x as f32 + (canvas.width as f32 - w as f32) * 0.5;
            let y = canvas.y as f32 + (canvas.height as f32 - h as f32) * 0.5;
            self.add_image_annotation(image, Rect2f::new(x, y, w as f32, h as f32));
            return Ok(());
        }
        let (width, height, x, y) = if placement == ImagePlacement::Below {
            (canvas.width.max(w), canvas.height + h, 0, canvas.height)
        } else {
            (canvas.width + w, canvas.height.max(h), canvas.width, 0)
        };
        let mut expanded = RgbaImage::new(width, height)?;
        let base = &self.base_image;
        let source_stride = base.width as usize * 4;
        let target_stride = width as usize * 4;
        let row_bytes = canvas.width as usize * 4;
        for (source, dest) in base
            .pixels
            .chunks_exact(source_stride)
            .skip(canvas.y as usize)
            .take(canvas.height as usize)
            .zip(expanded.pixels.chunks_exact_mut(target_stride))
        {
            let start = canvas.x as usize * 4;
            dest[..row_bytes].copy_from_slice(&source[start..start + row_bytes]);
        }
        let before = Arc::new(self.snapshot());
        if self.crop.take().is_some() {
            self.annotations.retain_mut(|item| {
                let rect = item.bounding_rect().normalized();
                if rect.x >= (canvas.x + canvas.width) as f32
                    || rect.y >= (canvas.y + canvas.height) as f32
                    || rect.x + rect.width <= canvas.x as f32
                    || rect.y + rect.height <= canvas.y as f32
                {
                    return false;
                }
                item.translate(-(canvas.x as f32), -(canvas.y as f32));
                true
            });
        }
        self.base_image = Arc::new(expanded);
        self.photo_selection = None;
        self.last_photo_selection = None;
        let rect = Rect2f::new(x as f32, y as f32, w as f32, h as f32);
        self.append_annotation(image_annotation(image, rect), None);
        let after = Arc::new(self.snapshot());
        self.history
            .push(EditorCommand::ReplaceCanvas { before, after });
        Ok(())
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

    pub fn cut_out(&mut self, axis: CutAxis, start: u32, end: u32) -> EditorResult<()> {
        if self.photo_project.is_some() {
            return Err(EditorError::LayeredCanvasOperation);
        }
        let base = &self.base_image;
        let limit = if axis == CutAxis::Columns {
            base.width
        } else {
            base.height
        };
        if start >= end || end > limit || end - start == limit {
            return Err(EditorError::InvalidCut);
        }
        let cut = CanvasCut {
            axis,
            start: start as f32,
            end: end as f32,
        };
        let crop = self.crop.map(|crop| {
            let rect = cut.rect(Rect2f::new(
                crop.x as f32,
                crop.y as f32,
                crop.width as f32,
                crop.height as f32,
            ));
            PixelRect {
                x: rect.x as u32,
                y: rect.y as u32,
                width: rect.width as u32,
                height: rect.height as u32,
            }
        });
        if crop.is_some_and(|crop| crop.width == 0 || crop.height == 0) {
            return Err(EditorError::InvalidCut);
        }

        let count = end - start;
        let width = if axis == CutAxis::Columns {
            base.width - count
        } else {
            base.width
        };
        let height = if axis == CutAxis::Rows {
            base.height - count
        } else {
            base.height
        };
        let mut out = RgbaImage::new(width, height)?;
        let stride = base.width as usize * 4;
        if axis == CutAxis::Rows {
            let top = start as usize * stride;
            out.pixels[..top].copy_from_slice(&base.pixels[..top]);
            out.pixels[top..].copy_from_slice(&base.pixels[end as usize * stride..]);
        } else {
            let left = start as usize * 4;
            let right = end as usize * 4;
            for (out, source) in out
                .pixels
                .chunks_exact_mut(width as usize * 4)
                .zip(base.pixels.chunks_exact(stride))
            {
                out[..left].copy_from_slice(&source[..left]);
                out[left..].copy_from_slice(&source[right..]);
            }
        }

        let before = Arc::new(self.snapshot());
        self.base_image = Arc::new(out);
        self.photo_selection = None;
        self.last_photo_selection = None;
        self.crop = crop;
        self.annotations
            .retain_mut(|annotation| cut.annotation(annotation));
        if self
            .selected_id
            .is_some_and(|id| !self.annotations.iter().any(|item| item.id == id))
        {
            self.selected_id = None;
        }
        let after = Arc::new(self.snapshot());
        self.history
            .push(EditorCommand::ReplaceCanvas { before, after });
        Ok(())
    }

    fn snapshot(&self) -> CanvasSnapshot {
        CanvasSnapshot {
            image: Arc::clone(&self.base_image),
            annotations: self.annotations.clone(),
            crop: self.crop,
            selected_id: self.selected_id,
            photo_project: self.photo_project.clone(),
            photo_selection: self.photo_selection.clone(),
            last_photo_selection: self.last_photo_selection.clone(),
        }
    }

    fn restore(&mut self, state: &CanvasSnapshot) {
        self.base_image = Arc::clone(&state.image);
        self.annotations.clone_from(&state.annotations);
        self.crop = state.crop;
        self.selected_id = state.selected_id;
        self.photo_project.clone_from(&state.photo_project);
        self.photo_selection.clone_from(&state.photo_selection);
        self.last_photo_selection
            .clone_from(&state.last_photo_selection);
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
            EditorCommand::ReplaceCanvas { before, .. } => self.restore(&before),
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
            EditorCommand::ReplaceCanvas { after, .. } => self.restore(&after),
            EditorCommand::SetBeautify { after, .. } => self.beautify = after,
        }
        true
    }
}

fn apply_in_selection(
    adjustment: stohs_core::image_effects::PhotoAdjustment,
    image: &mut RgbaImage,
    selection: Option<&RgbaImage>,
    x: i32,
    y: i32,
) {
    if let Some(selection) = selection {
        adjustment.apply_weighted(image, |px, py| {
            crate::photo_project::selection_coverage(
                selection,
                i64::from(px) + i64::from(x),
                i64::from(py) + i64::from(y),
            )
        });
    } else {
        adjustment.apply(image);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagePlacement {
    Center,
    Below,
    Right,
}

fn image_annotation(image: RgbaImage, rect: Rect2f) -> AnnotationKind {
    AnnotationKind::OverlayImage {
        rect,
        width: image.width,
        height: image.height,
        rgba: image.pixels.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutAxis {
    Columns,
    Rows,
}

struct CanvasCut {
    axis: CutAxis,
    start: f32,
    end: f32,
}

impl CanvasCut {
    fn point(&self, mut p: Point2f) -> Point2f {
        let coordinate = if self.axis == CutAxis::Columns {
            &mut p.x
        } else {
            &mut p.y
        };
        *coordinate -= (*coordinate - self.start).clamp(0.0, self.end - self.start);
        p
    }

    fn rect(&self, r: Rect2f) -> Rect2f {
        let r = r.normalized();
        Rect2f::from_points(
            self.point(Point2f::new(r.x, r.y)),
            self.point(Point2f::new(r.x + r.width, r.y + r.height)),
        )
    }

    fn annotation(&self, annotation: &mut Annotation) -> bool {
        let r = annotation.bounding_rect().normalized();
        let (start, end) = if self.axis == CutAxis::Columns {
            (r.x, r.x + r.width)
        } else {
            (r.y, r.y + r.height)
        };
        if start >= self.start && end <= self.end {
            return false;
        }
        match &mut annotation.kind {
            AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
                *start = self.point(*start);
                *end = self.point(*end);
            }
            AnnotationKind::Freehand { points } => {
                for point in points {
                    *point = self.point(*point);
                }
            }
            AnnotationKind::Step { center, tail, .. } => {
                *center = self.point(*center);
                *tail = tail.map(|point| self.point(point));
            }
            AnnotationKind::SpeechBalloon { rect, tail, .. } => {
                *rect = self.rect(*rect);
                *tail = tail.map(|point| self.point(point));
            }
            AnnotationKind::CloneStamp {
                src_origin,
                dst_rect,
            } => {
                *src_origin = self.point(*src_origin);
                *dst_rect = self.rect(*dst_rect);
            }
            _ => annotation.set_bounding_rect(self.rect(r)),
        }
        true
    }
}
