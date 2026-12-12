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

/// Show a recoverable action failure on the owning window.
#[cfg(windows)]
pub fn show_action_error(owner: windows::Win32::Foundation::HWND, title: &str, detail: &str) {
    use crate::single_instance::to_wide;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;

    let title = to_wide(&format!("Stohs — {title}"));
    let text = to_wide(detail);
    // SAFETY: The GUI-thread owner HWND and both NUL-terminated UTF-16 buffers outlive the call.
    unsafe {
        let _ = MessageBoxW(
            Some(owner),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONWARNING,
        );
    }
}
