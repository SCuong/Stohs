//! Per-Monitor V2 DPI awareness, virtual desktop geometry, monitor enumeration,
//! and fullscreen foreground detection.

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
    MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};
use windows::core::BOOL;

use crate::overlay_state::{MonitorInfo, ScreenPoint, ScreenRect};

/// Enable Per-Monitor V2 DPI awareness at startup (before creating any window).
pub fn init_per_monitor_v2_dpi() {
    // SAFETY: Process-wide DPI awareness API called at startup before any HWND is created.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Physical pixel bounds of the entire virtual desktop spanning all monitors.
pub fn virtual_screen_bounds() -> ScreenRect {
    // SAFETY: Pure read-only system metrics query.
    unsafe {
        ScreenRect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Current physical cursor position.
pub fn cursor_position() -> ScreenPoint {
    let mut pt = POINT::default();
    // SAFETY: `pt` is a valid out-pointer.
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            ScreenPoint::new(pt.x, pt.y)
        } else {
            ScreenPoint::default()
        }
    }
}

/// Enumerate all active monitors in physical pixels + effective DPI.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    let ptr = (&mut monitors as *mut Vec<MonitorInfo>) as isize;
    // SAFETY: `ptr` remains valid for the synchronous duration of `EnumDisplayMonitors`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_monitor_cb), LPARAM(ptr));
    }
    monitors
}

/// Find the monitor containing the cursor (or primary monitor fallback).
pub fn active_monitor_at_cursor() -> MonitorInfo {
    let pt = cursor_position();
    monitor_from_point(pt).unwrap_or_else(|| {
        enumerate_monitors()
            .into_iter()
            .next()
            .unwrap_or(MonitorInfo {
                bounds: virtual_screen_bounds(),
                work_area: virtual_screen_bounds(),
                dpi_x: 96,
                primary: true,
            })
    })
}

pub fn monitor_from_point(pt: ScreenPoint) -> Option<MonitorInfo> {
    // SAFETY: Pure monitor handle lookup.
    let hmon = unsafe { MonitorFromPoint(POINT { x: pt.x, y: pt.y }, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_invalid() {
        return None;
    }
    query_monitor_info(hmon)
}

fn query_monitor_info(hmon: HMONITOR) -> Option<MonitorInfo> {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `mi.cbSize` is initialized and `mi` is a valid mutable struct.
    if !unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
        return None;
    }
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    // SAFETY: Out-pointers are valid `u32`s.
    let _ = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    Some(MonitorInfo {
        bounds: rect_to_screen_rect(mi.rcMonitor),
        work_area: rect_to_screen_rect(mi.rcWork),
        dpi_x: dpi_x.max(96),
        primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
    })
}

unsafe extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    if let Some(info) = query_monitor_info(hmon) {
        // SAFETY: `lparam.0` points to the `Vec<MonitorInfo>` alive on `enumerate_monitors`'s stack.
        let vec = unsafe { &mut *(lparam.0 as *mut Vec<MonitorInfo>) };
        vec.push(info);
    }
    BOOL(1)
}

/// Detect whether a non-desktop foreground window covers its entire monitor
/// (for `DisableHotkeysOnFullscreen` and `DisableNotificationsOnFullscreen`).
pub fn is_foreground_fullscreen() -> bool {
    // SAFETY: Win32 window handle & rect inspection with fixed-size stack buffer.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut class_buf = [0u16; 64];
        let len = GetClassNameW(fg, &mut class_buf);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if class_name == "Progman" || class_name == "WorkerW" {
                return false;
            }
        }
        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return false;
        }
        let win_rect = rect_to_screen_rect(rect);
        let center = ScreenPoint::new(
            win_rect.x + win_rect.width / 2,
            win_rect.y + win_rect.height / 2,
        );
        if let Some(mon) = monitor_from_point(center) {
            win_rect.contains_rect(mon.bounds)
        } else {
            false
        }
    }
}

/// Physical pixel bounds of the currently focused foreground window, if valid.
pub fn foreground_window_rect() -> Option<ScreenRect> {
    // SAFETY: Queries foreground HWND and window rect cleanly.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return None;
        }
        let sr = rect_to_screen_rect(rect);
        if sr.is_valid() { Some(sr) } else { None }
    }
}

pub(crate) fn rect_to_screen_rect(r: RECT) -> ScreenRect {
    ScreenRect::from_ltrb(r.left, r.top, r.right, r.bottom)
}
