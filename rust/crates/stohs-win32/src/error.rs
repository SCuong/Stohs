use thiserror::Error;

/// Unified error type for `stohs-win32`.
#[derive(Debug, Error)]
pub enum Win32Error {
    #[error("Core error: {0}")]
    Core(#[from] stohs_core::CoreError),

    #[error("Win32 API error ({op}): {detail}")]
    Win32 { op: &'static str, detail: String },

    #[error("Clipboard open failed after {attempts} attempts")]
    ClipboardBusy { attempts: u32 },

    #[error("The clipboard changed while reading the image. Try again.")]
    ClipboardChanged,

    #[error("Clipboard owner window handle is null")]
    NullClipboardOwner,

    #[error("Capture failed: {0}")]
    CaptureFailed(String),

    #[error("D3D11/Direct2D graphics error ({op}): {detail}")]
    Graphics { op: &'static str, detail: String },

    #[error("IPC pipe protocol error: {0}")]
    Ipc(String),
}

pub type Win32Result<T> = Result<T, Win32Error>;
