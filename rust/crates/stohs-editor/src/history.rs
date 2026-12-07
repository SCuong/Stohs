//! Lightweight command-based Undo/Redo history for `EditorSession`.
//!
//! Stores vector annotation mutations and crop rectangles rather than cloning full RGBA buffers
//! on every stroke, keeping memory footprint flat across dozens of edits.

use std::sync::Arc;

use stohs_core::image_io::{PixelRect, RgbaImage};

use crate::model::{Annotation, BeautifyConfig};
use crate::photo_project::PhotoProject;

#[derive(Debug, Clone)]
pub enum EditorCommand {
    AddAnnotation {
        index: usize,
        annotation: Annotation,
    },
    RemoveAnnotation {
        index: usize,
        annotation: Annotation,
    },
    UpdateAnnotation {
        index: usize,
        before: Annotation,
        after: Annotation,
    },
    ReorderAnnotation {
        from: usize,
        to: usize,
    },
    SetCrop {
        before: Option<PixelRect>,
        after: Option<PixelRect>,
    },
    ReplaceCanvas {
        before: Arc<CanvasSnapshot>,
        after: Arc<CanvasSnapshot>,
    },
    SetBeautify {
        before: BeautifyConfig,
        after: BeautifyConfig,
    },
}

#[derive(Debug)]
pub struct CanvasSnapshot {
    pub(crate) image: Arc<RgbaImage>,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) crop: Option<PixelRect>,
    pub(crate) selected_id: Option<u64>,
    pub(crate) photo_project: Option<Arc<PhotoProject>>,
    pub(crate) photo_selection: Option<Arc<RgbaImage>>,
    pub(crate) last_photo_selection: Option<Arc<RgbaImage>>,
}

#[derive(Debug, Default)]
pub struct EditorHistory {
    undo_stack: Vec<EditorCommand>,
    redo_stack: Vec<EditorCommand>,
}

impl EditorHistory {
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    pub fn push(&mut self, cmd: EditorCommand) {
        self.redo_stack.clear();
        self.undo_stack.push(cmd);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn pop_undo(&mut self) -> Option<EditorCommand> {
        let cmd = self.undo_stack.pop()?;
        self.redo_stack.push(cmd.clone());
        Some(cmd)
    }

    pub fn pop_redo(&mut self) -> Option<EditorCommand> {
        let cmd = self.redo_stack.pop()?;
        self.undo_stack.push(cmd.clone());
        Some(cmd)
    }
}
