//! Pure-Rust screenshot annotation model, command undo/redo, and deterministic rasterizer.

pub mod history;
pub mod model;
pub mod photo_filter;
pub mod photo_project;
pub mod photo_selection;
pub mod render;
pub mod session;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditorError {
    #[error("Core image error: {0}")]
    Core(#[from] stohs_core::CoreError),

    #[error("Select a strip that leaves part of the canvas intact")]
    InvalidCut,

    #[error("This canvas operation is unavailable while editing an SXPE layer stack.")]
    LayeredCanvasOperation,

    #[error("Invalid crop rectangle: width={width}, height={height}")]
    InvalidCrop { width: i32, height: i32 },
}

pub type EditorResult<T> = Result<T, EditorError>;
