//! Windows native OS integration, capture, region overlay, tray, hotkeys, and D3D11 egui host.
//!
//! Pure-logic modules (`error`, `overlay_state`, `window_hit_test`) compile and are tested on
//! all targets; Windows-specific Win32/COM/Direct2D/D3D11 modules are gated behind `#[cfg(windows)]`.

pub mod error;
pub mod icons;
pub mod overlay_state;
pub mod window_hit_test;

#[cfg(windows)]
pub mod audio_capture;
#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod d3d11_host;
#[cfg(windows)]
pub mod dpi;
#[cfg(windows)]
pub mod emoji;
#[cfg(windows)]
pub mod file_dialog;
#[cfg(windows)]
pub mod hotkeys;
#[cfg(windows)]
pub mod mp4;
#[cfg(windows)]
pub mod overlay;
#[cfg(windows)]
mod overlay_markup;
#[cfg(windows)]
pub mod pin;
#[cfg(windows)]
pub mod raii;
#[cfg(windows)]
pub mod single_instance;
#[cfg(windows)]
pub mod sound;
#[cfg(windows)]
pub mod toast;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod uia;

pub use error::{Win32Error, Win32Result};
