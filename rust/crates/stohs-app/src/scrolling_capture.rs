//! Drive a user-selected scrolling viewport without capturing any other window.

use std::time::{Duration, Instant};

use stohs_core::config::{ScrollMethod, ScrollingCaptureOptions};
use stohs_core::image_io::RgbaImage;
use stohs_core::scrolling::ScrollStitch;
use stohs_win32::capture::{capture_screen_rect, window_rect_for_hwnd};
use stohs_win32::overlay_state::ScreenRect;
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
    let (window_at_center, root) = window_at(point);
    if root.0.is_null() || !viewport_visible(root, bounds) {
        return Err("Choose a region inside one visible window.".into());
    }
    // SAFETY: The user selected this window and its handle was checked against the viewport.
    unsafe {
        let _ = SetForegroundWindow(root);
    }
    let result = capture_frames(root, window_at_center, point, bounds, options);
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
    device_window: HWND,
    point: POINT,
    bounds: ScreenRect,
    options: &ScrollingCaptureOptions,
) -> Result<Option<RgbaImage>, Box<dyn std::error::Error>> {
    if wait_or_cancel(Duration::from_millis(options.start_delay.min(3000))) {
        return Ok(None);
    }
    ensure_target(root, bounds)?;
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
        && [
            POINT {
                x: bounds.x,
                y: bounds.y,
            },
            POINT {
                x: bounds.right() - 1,
                y: bounds.y,
            },
            POINT {
                x: bounds.x,
                y: bounds.bottom() - 1,
            },
            POINT {
                x: bounds.right() - 1,
                y: bounds.bottom() - 1,
            },
        ]
        .into_iter()
        .all(|point| window_at(point).1 == root)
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
