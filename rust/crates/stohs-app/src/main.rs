//! Stohs executable entry point (`Stohs.exe`).
//!
//! Launches Per-Monitor V2 DPI awareness, single-instance mutex/pipe forwarding,
//! tray & hotkey controller, D3D11 `egui` UI windows, and Direct2D region overlay.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
use std::alloc::{GlobalAlloc, Layout, System};
#[cfg(windows)]
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[cfg(windows)]
static LIVE_RUST_BYTES: AtomicUsize = AtomicUsize::new(0);
#[cfg(windows)]
struct TrackingAllocator;

#[cfg(windows)]
// SAFETY: Preserves System's allocation contract and counts bytes without allocating.
unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Forwards the caller's valid layout unchanged.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE_RUST_BYTES.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Forwards the caller's valid layout unchanged.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            LIVE_RUST_BYTES.fetch_add(layout.size(), Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_RUST_BYTES.fetch_sub(layout.size(), Relaxed);
        // SAFETY: The caller provides a live System pointer and its original layout.
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: The caller provides a live System pointer, its layout and a valid size.
        let replacement = unsafe { System.realloc(ptr, layout, size) };
        if !replacement.is_null() {
            LIVE_RUST_BYTES.fetch_add(size.wrapping_sub(layout.size()), Relaxed);
        }
        replacement
    }
}

#[cfg(windows)]
#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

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
