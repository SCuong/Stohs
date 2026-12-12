//! Drive a user-selected scrolling viewport without capturing any other window.

use std::time::{Duration, Instant};

use stohs_core::config::{ScrollMethod, ScrollingCaptureOptions};
use stohs_core::image_io::RgbaImage;
use stohs_core::scrolling::ScrollStitch;
use stohs_win32::capture::{capture_screen_rect, window_rect_for_hwnd};
use stohs_win32::overlay_state::{ScreenPoint, ScreenRect};
use stohs_win32::window_hit_test::{NativeRectKind, WindowRectEntry};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_DOWN, VK_ESCAPE, VK_HOME, VK_NEXT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetForegroundWindow, PostMessageW, SB_LINEDOWN, SB_TOP,
    SetForegroundWindow, WM_KEYDOWN, WM_KEYUP, WM_MOUSEWHEEL, WM_VSCROLL, WindowFromPoint,
};

pub fn capture(
    bounds: ScreenRect,
    windows: &[WindowRectEntry],
    original_focus: HWND,
    options: &ScrollingCaptureOptions,
) -> Result<Option<RgbaImage>, Box<dyn std::error::Error>> {
    if bounds.width < 24 || bounds.height < 32 {
        return Err("Choose a larger scrolling viewport.".into());
    }
    let point = POINT {
        x: bounds.x + bounds.width / 2,
        y: bounds.y + bounds.height / 2,
    };
    let root = HWND(
        selected_window(windows, bounds, point)
            .ok_or("Choose a region inside one visible window.")? as *mut _,
    );
    if !window_rect_for_hwnd(root.0 as isize).is_some_and(|window| window.contains_rect(bounds)) {
        return Err("The selected viewport moved or closed.".into());
    }
    // SAFETY: The user selected this window and its handle was checked against the viewport.
    unsafe {
        let _ = SetForegroundWindow(root);
    }
    let result = capture_frames(root, point, bounds, options);
    if !original_focus.0.is_null() && focused(root) {
        // SAFETY: Restore the former foreground only if the currently active window is ours to restore.
        unsafe {
            let _ = SetForegroundWindow(original_focus);
        }
    }
    result
}

fn capture_frames(
    root: HWND,
    point: POINT,
    bounds: ScreenRect,
    options: &ScrollingCaptureOptions,
) -> Result<Option<RgbaImage>, Box<dyn std::error::Error>> {
    if wait_or_cancel(Duration::from_millis(options.start_delay.min(3000))) {
        return Ok(None);
    }
    ensure_target(root, bounds)?;
    let (device_window, device_root) = window_at(point);
    if device_root != root {
        return Err("The selected viewport moved, lost focus, or was covered.".into());
    }
    let interval = Duration::from_millis(options.scroll_delay.clamp(80, 2000));
    if options.auto_scroll_top {
        post_key(device_window, VK_HOME.0)?;
        post_scroll(root, SB_TOP.0 as usize)?;
        if wait_or_cancel(interval) {
            return Ok(None);
        }
    }
    let mut stitch = ScrollStitch::new(capture_screen_rect(bounds)?)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut still_frames = 0;
    for _ in 0..100 {
        if Instant::now() >= deadline {
            return Err(
                "The scrolling capture reached its time limit. Try a smaller region.".into(),
            );
        }
        ensure_target(root, bounds)?;
        if window_at(point).0 != device_window {
            return Err("The scrolling control changed. Select the viewport again.".into());
        }
        let amount = options.scroll_amount.clamp(1, 10);
        match options.scroll_method {
            ScrollMethod::MouseWheel | ScrollMethod::Unknown => {
                post_wheel(device_window, point, amount)?
            }
            ScrollMethod::DownArrow => {
                for _ in 0..amount {
                    post_key(device_window, VK_DOWN.0)?;
                }
            }
            ScrollMethod::PageDown => post_key(device_window, VK_NEXT.0)?,
            ScrollMethod::ScrollMessage => {
                for _ in 0..amount {
                    post_scroll(root, SB_LINEDOWN.0 as usize)?;
                }
            }
        }
        if wait_or_cancel(interval) {
            return Ok(None);
        }
        ensure_target(root, bounds)?;
        let next = capture_screen_rect(bounds)?;
        if stitch.append(&next, options.auto_ignore_bottom_edge)? {
            still_frames = 0;
        } else {
            still_frames += 1;
            if still_frames == 2 {
                return Ok(Some(stitch.finish()?));
            }
        }
    }
    Err("The scrolling capture reached the frame limit. Try a smaller region.".into())
}

fn ensure_target(root: HWND, bounds: ScreenRect) -> Result<(), Box<dyn std::error::Error>> {
    if !focused(root) || !viewport_visible(root, bounds) {
        return Err("The selected viewport moved, lost focus, or was covered.".into());
    }
    Ok(())
}

pub fn foreground() -> HWND {
    // SAFETY: Window manager read-only query on the GUI thread.
    unsafe { GetForegroundWindow() }
}

fn focused(root: HWND) -> bool {
    foreground() == root
}

fn viewport_visible(root: HWND, bounds: ScreenRect) -> bool {
    window_rect_for_hwnd(root.0 as isize).is_some_and(|window| window.contains_rect(bounds))
        && viewport_corners(bounds)
            .into_iter()
            .all(|point| window_at(point).1 == root)
}

fn selected_window(
    windows: &[WindowRectEntry],
    bounds: ScreenRect,
    center: POINT,
) -> Option<isize> {
    // Use the window order visible when the selection overlay opened.
    let window_at = |point: POINT| {
        let point = ScreenPoint {
            x: point.x,
            y: point.y,
        };
        windows.iter().find(|entry| {
            entry.kind == NativeRectKind::TopLevelWindow && entry.rect.contains_point(point)
        })
    };
    let root = window_at(center)?;
    (root.hwnd != 0
        && root.rect.contains_rect(bounds)
        && viewport_corners(bounds)
            .into_iter()
            .all(|point| window_at(point).is_some_and(|window| window.hwnd == root.hwnd)))
    .then_some(root.hwnd)
}

fn viewport_corners(bounds: ScreenRect) -> [POINT; 4] {
    let right = bounds.right() - 1;
    let bottom = bounds.bottom() - 1;
    [
        POINT {
            x: bounds.x,
            y: bounds.y,
        },
        POINT {
            x: right,
            y: bounds.y,
        },
        POINT {
            x: bounds.x,
            y: bottom,
        },
        POINT {
            x: right,
            y: bottom,
        },
    ]
}

#[cfg(test)]
#[test]
fn viewport_must_be_inside_one_window_in_the_selection_snapshot() {
    let entry = |hwnd, rect| WindowRectEntry {
        hwnd,
        top_level_hwnd: hwnd,
        rect,
        kind: NativeRectKind::TopLevelWindow,
        title: String::new(),
        process_name: String::new(),
    };
    let target = entry(1, ScreenRect::new(-200, 0, 200, 200));
    let behind = entry(2, ScreenRect::new(-200, 0, 300, 300));
    let bounds = ScreenRect::new(-190, 10, 100, 100);
    let center = POINT { x: -140, y: 60 };
    assert_eq!(
        selected_window(&[target.clone(), behind.clone()], bounds, center),
        Some(1)
    );

    let covers_corner = entry(3, ScreenRect::new(-200, 0, 20, 20));
    assert_eq!(
        selected_window(&[covers_corner, target, behind], bounds, center),
        None
    );
}

fn window_at(point: POINT) -> (HWND, HWND) {
    // SAFETY: Window manager queries only, with a physical point and the returned window handle.
    unsafe {
        let window = WindowFromPoint(point);
        (window, GetAncestor(window, GA_ROOT))
    }
}

fn wait_or_cancel(duration: Duration) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        // SAFETY: Reads the current Escape state during the explicitly requested capture.
        if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } < 0 {
            return true;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        std::thread::sleep(remaining.min(Duration::from_millis(15)));
    }
}

fn post_wheel(window: HWND, point: POINT, amount: i32) -> windows::core::Result<()> {
    let x = i16::try_from(point.x).map_err(|_| windows::core::Error::from_hresult(E_INVALIDARG))?
        as u16;
    let y = i16::try_from(point.y).map_err(|_| windows::core::Error::from_hresult(E_INVALIDARG))?
        as u16;
    let location = u32::from(x) | (u32::from(y) << 16);
    let delta = ((-120 * amount) as u16 as usize) << 16;
    // SAFETY: Sends a bounded wheel step to the control within the user's selected viewport.
    unsafe {
        PostMessageW(
            Some(window),
            WM_MOUSEWHEEL,
            WPARAM(delta),
            LPARAM(location as isize),
        )
    }
}

fn post_key(window: HWND, key: u16) -> windows::core::Result<()> {
    // SAFETY: The target, key and repeat count come from the validated, user-selected scroll action.
    unsafe {
        PostMessageW(
            Some(window),
            WM_KEYDOWN,
            WPARAM(usize::from(key)),
            LPARAM(1),
        )?;
        PostMessageW(
            Some(window),
            WM_KEYUP,
            WPARAM(usize::from(key)),
            LPARAM(0xc0000001_u32 as isize),
        )
    }
}

fn post_scroll(window: HWND, operation: usize) -> windows::core::Result<()> {
    // SAFETY: Posts a standard line or top scroll action to the selected root window.
    unsafe { PostMessageW(Some(window), WM_VSCROLL, WPARAM(operation), LPARAM(0)) }
}
