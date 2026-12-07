//! Stohs executable entry point (`Stohs.exe`).
//!
//! Launches Per-Monitor V2 DPI awareness, single-instance mutex/pipe forwarding,
//! tray & hotkey controller, D3D11 `egui` UI windows, and Direct2D region overlay.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod pipeline;
#[cfg(windows)]
mod recording;
#[cfg(windows)]
mod scrolling_capture;

fn main() {
    #[cfg(windows)]
    {
        if let Err(err) = app::run() {
            tracing::error!("Stohs fatal startup error: {err}");
            std::process::exit(1);
        }
    }

    #[cfg(not(windows))]
    {
        eprintln!("Stohs.exe targets Windows desktop hosts. Build with x86_64-pc-windows-msvc.");
    }
}
