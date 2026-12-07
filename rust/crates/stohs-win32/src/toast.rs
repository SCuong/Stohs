//! Native Win32 + GDI/Layered Toast Notification window (`TaskSettingsGeneral` parity).
//!
//! Features:
//! - Configurable placement (BottomRight, TopRight, etc.) inside monitor work area
//! - Thumbnail preview + title + subtitle
//! - Hover pause, duration + smooth fade out via `SetLayeredWindowAttributes`
//! - Left/Right/Middle click `ToastClickAction` callback
//! - Window reuse with automatic idle teardown after 5 seconds unused

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use stohs_core::config::{ContentAlignment, TaskSettingsGeneral, ToastClickAction};
use stohs_core::image_io::RgbaImage;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    COLOR_WINDOWTEXT, CreateCompatibleDC, CreateDIBitmap, CreateFontW, CreatePen, CreateSolidBrush,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, FillRect,
    HALFTONE, HFONT, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, Rectangle,
    RoundRect, SRCCOPY, SelectObject, SetBkMode, SetStretchBltMode, SetTextColor, StretchDIBits,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, IDC_HAND, KillTimer, LWA_ALPHA, LoadCursorW, RegisterClassW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetLayeredWindowAttributes, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::Win32Result;
use crate::capture::rgba_to_bgra_bottom_up;
use crate::dpi::{active_monitor_at_cursor, is_foreground_fullscreen};
use crate::overlay_state::ScreenRect;
use crate::raii::last_win32_error;
use crate::single_instance::to_wide;

const TOAST_CLASS: &str = "StohsToastNotificationWindow";
const TIMER_TICK_ID: usize = 1;
const TIMER_IDLE_DESTROY_ID: usize = 2;
const IDLE_TEARDOWN_MS: u32 = 5_000;

static TOAST_CLASS_REG: OnceLock<()> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct ToastPayload {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<RgbaImage>,
    pub dark_theme: bool,
    pub settings: TaskSettingsGeneral,
}

type ClickHandler = Arc<dyn Fn(ToastClickAction) + Send + Sync>;

struct ActiveToast {
    title: String,
    subtitle: String,
    bgra_thumb: Option<(u32, u32, Vec<u8>)>,
    dark_theme: bool,
    settings: TaskSettingsGeneral,
    shown_at: Instant,
    hovered: bool,
    tracking_leave: bool,
    on_click: ClickHandler,
}

/// Reusable single-window toast host managed by the UI thread.
pub struct ToastHost {
    hwnd: Option<HWND>,
}

impl Default for ToastHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn show(
        &mut self,
        payload: ToastPayload,
        on_click: impl Fn(ToastClickAction) + Send + Sync + 'static,
    ) -> Win32Result<()> {
        if !payload
            .settings
            .show_toast_notification_after_task_completed
        {
            return Ok(());
        }
        if payload.settings.disable_notifications_on_fullscreen && is_foreground_fullscreen() {
            return Ok(());
        }

        ensure_toast_class()?;
        let hwnd = self.ensure_window()?;
        let accessible_title = to_wide(&format!("Stohs — {}", payload.title));
        // SAFETY: SetWindowText copies the visible heading for Windows accessibility.
        unsafe {
            let _ = SetWindowTextW(hwnd, PCWSTR(accessible_title.as_ptr()));
        }

        let w = payload.settings.toast_window_size.width.clamp(240, 640);
        let h = payload
            .settings
            .toast_window_size
            .height
            .clamp(76, 400)
            .min(116);
        let mon = active_monitor_at_cursor();
        let rect = compute_toast_rect(mon.work_area, w, h, payload.settings.toast_window_placement);

        let bgra_thumb = payload
            .thumbnail
            .as_ref()
            .filter(|img| img.width > 0 && img.height > 0 && !img.pixels.is_empty())
            .map(|img| (img.width, img.height, rgba_to_bgra_bottom_up(img)));

        let new_state = Box::new(ActiveToast {
            title: payload.title,
            subtitle: payload.subtitle,
            bgra_thumb,
            dark_theme: payload.dark_theme,
            settings: payload.settings,
            shown_at: Instant::now(),
            hovered: false,
            tracking_leave: false,
            on_click: Arc::new(on_click),
        });

        // SAFETY: Replaces any existing `ActiveToast` owned by `hwnd`.
        unsafe {
            let old = SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(new_state) as isize)
                as *mut ActiveToast;
            if !old.is_null() {
                drop(Box::from_raw(old));
            }
            let _ = KillTimer(Some(hwnd), TIMER_IDLE_DESTROY_ID);
            let _ = SetWindowPos(
                hwnd,
                None,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 245, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = SetTimer(Some(hwnd), TIMER_TICK_ID, 33, None);
        }

        Ok(())
    }

    /// Hide any visible toast and schedule teardown if idle.
    pub fn hide(&mut self) {
        if let Some(hwnd) = self.hwnd {
            // SAFETY: Checks window liveness before hiding.
            if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool() {
                hide_toast_hwnd(hwnd);
            } else {
                self.hwnd = None;
            }
        }
    }

    fn ensure_window(&mut self) -> Win32Result<HWND> {
        if let Some(hwnd) = self.hwnd {
            // SAFETY: Verifies cached HWND was not already destroyed by idle timer.
            if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool() {
                return Ok(hwnd);
            }
            self.hwnd = None;
        }

        let class_wide = to_wide(TOAST_CLASS);
        let title_wide = to_wide("Stohs Notification");
        // SAFETY: Hidden topmost non-activating layered window reused across notifications.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                WS_POPUP,
                0,
                0,
                360,
                100,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| last_win32_error("CreateWindowExW(Toast)"))?;

        self.hwnd = Some(hwnd);
        Ok(hwnd)
    }
}

impl Drop for ToastHost {
    fn drop(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            // SAFETY: Destroys owned toast HWND; `WM_NCDESTROY` frees `ActiveToast`.
            unsafe {
                if windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
}

fn ensure_toast_class() -> Win32Result<()> {
    let mut err: Option<crate::Win32Error> = None;
    TOAST_CLASS_REG.get_or_init(|| {
        let class_wide = to_wide(TOAST_CLASS);
        // SAFETY: Current process HINSTANCE.
        let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        // SAFETY: Hand cursor indicates clickable toast card.
        let cursor = unsafe { LoadCursorW(None, IDC_HAND) }.unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(toast_wnd_proc),
            hInstance: HINSTANCE(hmod.0),
            hCursor: cursor,
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };
        // SAFETY: Static class name stays valid during registration.
        if unsafe { RegisterClassW(&wc) } == 0 {
            err = Some(last_win32_error("RegisterClassW(Toast)"));
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn hide_toast_hwnd(hwnd: HWND) {
    // SAFETY: Hides window, drops heavy thumbnail payload immediately, and arms idle teardown.
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_TICK_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
        let old = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut ActiveToast;
        if !old.is_null() {
            drop(Box::from_raw(old));
        }
        let _ = SetTimer(Some(hwnd), TIMER_IDLE_DESTROY_ID, IDLE_TEARDOWN_MS, None);
    }
}

unsafe extern "system" fn toast_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Reads active toast pointer stored in `GWLP_USERDATA`.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ActiveToast;

    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: Matches `EndPaint` below.
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut client = RECT::default();
            // SAFETY: Queries client dimensions.
            unsafe {
                let _ = GetClientRect(hwnd, &mut client);
            }
            if !state_ptr.is_null() {
                // SAFETY: `state_ptr` is valid until replaced or `WM_NCDESTROY`.
                let state = unsafe { &*state_ptr };
                paint_toast_card(hdc, client, state);
            }
            // SAFETY: Ends paint begun above.
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !state_ptr.is_null() {
                // SAFETY: Valid while window holds `state_ptr`.
                let state = unsafe { &mut *state_ptr };
                state.hovered = true;
                state.shown_at = Instant::now();
                // SAFETY: Restores full toast visibility on hover.
                unsafe {
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 250, LWA_ALPHA);
                }
                if !state.tracking_leave {
                    state.tracking_leave = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: Registers for `WM_MOUSELEAVE` so timer resumes on leave.
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if !state_ptr.is_null() {
                // SAFETY: Valid while window holds `state_ptr`.
                let state = unsafe { &mut *state_ptr };
                state.hovered = false;
                state.tracking_leave = false;
                state.shown_at = Instant::now();
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_IDLE_DESTROY_ID {
                // SAFETY: Destroys idle toast window to release HWND + GDI handle overhead.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_IDLE_DESTROY_ID);
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_TICK_ID && !state_ptr.is_null() {
                // SAFETY: Valid while window holds `state_ptr`.
                let state = unsafe { &*state_ptr };
                if !state.hovered && state.settings.toast_window_auto_hide {
                    let hold =
                        Duration::from_secs_f32(state.settings.toast_window_duration.max(0.5));
                    let fade =
                        Duration::from_secs_f32(state.settings.toast_window_fade_duration.max(0.1));
                    let elapsed = state.shown_at.elapsed();
                    if elapsed >= hold + fade {
                        hide_toast_hwnd(hwnd);
                    } else if elapsed >= hold {
                        let progress =
                            (elapsed - hold).as_secs_f32() / fade.as_secs_f32().max(0.01);
                        let alpha = ((1.0 - progress).clamp(0.0, 1.0) * 245.0) as u8;
                        // SAFETY: Updates layered alpha for smooth fade out.
                        unsafe {
                            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            if !state_ptr.is_null() {
                // SAFETY: Clones callback before hiding/freeing `state_ptr`.
                let (action, cb) = unsafe {
                    let s = &*state_ptr;
                    let act = match msg {
                        WM_LBUTTONUP => s.settings.toast_window_left_click_action,
                        WM_RBUTTONUP => s.settings.toast_window_right_click_action,
                        _ => s.settings.toast_window_middle_click_action,
                    };
                    (act, Arc::clone(&s.on_click))
                };
                hide_toast_hwnd(hwnd);
                cb(action);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !state_ptr.is_null() {
                // SAFETY: Frees final owned `ActiveToast`.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(state_ptr));
                }
            }
            // SAFETY: Default cleanup.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // SAFETY: Default window message handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn paint_toast_card(hdc: windows::Win32::Graphics::Gdi::HDC, rect: RECT, state: &ActiveToast) {
    let (bg, border, title_col, sub_col) = if state.dark_theme {
        (
            0x0024_201Eu32,
            0x0046_3F3Bu32,
            0x00F5_F5F5u32,
            0x00B8_B8B8u32,
        )
    } else {
        (
            0x00FA_F9F8u32,
            0x00D8_D6D4u32,
            0x001A_1A1Au32,
            0x0060_6060u32,
        )
    };

    // SAFETY: Creates and cleans up temporary GDI brushes/pens/fonts around this paint call.
    unsafe {
        let bg_brush = CreateSolidBrush(COLORREF(bg));
        let pen = CreatePen(PS_SOLID, 1, COLORREF(border));
        let old_brush = SelectObject(hdc, bg_brush.into());
        let old_pen = SelectObject(hdc, pen.into());
        let _ = RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, 10, 10);
        let _ = SelectObject(hdc, old_brush);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(bg_brush.into());
        let _ = DeleteObject(pen.into());

        let mut text_left = 14;
        if let Some((tw, th, ref bytes)) = state.bgra_thumb {
            let max_thumb_h = (rect.bottom - rect.top - 16).max(24);
            let max_thumb_w = 104;
            let scale = (max_thumb_w as f32 / tw as f32).min(max_thumb_h as f32 / th as f32);
            let dw = ((tw as f32 * scale) as i32).max(16);
            let dh = ((th as f32 * scale) as i32).max(16);
            let dx = 10;
            let dy = ((rect.bottom - rect.top) - dh) / 2;

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: tw as i32,
                    biHeight: th as i32,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let _ = SetStretchBltMode(hdc, HALFTONE);
            let _ = StretchDIBits(
                hdc,
                dx,
                dy,
                dw,
                dh,
                0,
                0,
                tw as i32,
                th as i32,
                Some(bytes.as_ptr().cast()),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            text_left = dx + dw + 12;
        }

        let _ = SetBkMode(hdc, TRANSPARENT);
        let segoe = to_wide("Segoe UI");
        let title_font: HFONT = CreateFontW(
            -15,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
            PCWSTR(segoe.as_ptr()),
        );
        let sub_font: HFONT = CreateFontW(
            -12,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
            PCWSTR(segoe.as_ptr()),
        );

        let old_font = SelectObject(hdc, title_font.into());
        let _ = SetTextColor(hdc, COLORREF(title_col));
        let mut title_rc = RECT {
            left: text_left,
            top: 14,
            right: rect.right - 12,
            bottom: 42,
        };
        let mut title_w: Vec<u16> = state.title.encode_utf16().collect();
        let _ = DrawTextW(
            hdc,
            &mut title_w,
            &mut title_rc,
            DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let _ = SelectObject(hdc, sub_font.into());
        let _ = SetTextColor(hdc, COLORREF(sub_col));
        let mut sub_rc = RECT {
            left: text_left,
            top: 42,
            right: rect.right - 12,
            bottom: rect.bottom - 10,
        };
        let mut sub_w: Vec<u16> = state.subtitle.encode_utf16().collect();
        let _ = DrawTextW(
            hdc,
            &mut sub_w,
            &mut sub_rc,
            DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(title_font.into());
        let _ = DeleteObject(sub_font.into());
    }
    let _ = (
        COLOR_WINDOWTEXT,
        CreateCompatibleDC,
        CreateDIBitmap,
        DeleteDC,
        FillRect,
        Rectangle,
    );
}

fn compute_toast_rect(
    work_area: ScreenRect,
    width: i32,
    height: i32,
    alignment: ContentAlignment,
) -> ScreenRect {
    let margin = 12;
    let x = match alignment {
        ContentAlignment::TopLeft | ContentAlignment::MiddleLeft | ContentAlignment::BottomLeft => {
            work_area.x + margin
        }
        ContentAlignment::TopCenter
        | ContentAlignment::MiddleCenter
        | ContentAlignment::BottomCenter => work_area.x + (work_area.width - width) / 2,
        ContentAlignment::TopRight
        | ContentAlignment::MiddleRight
        | ContentAlignment::BottomRight => work_area.right() - width - margin,
    };
    let y = match alignment {
        ContentAlignment::TopLeft | ContentAlignment::TopCenter | ContentAlignment::TopRight => {
            work_area.y + margin
        }
        ContentAlignment::MiddleLeft
        | ContentAlignment::MiddleCenter
        | ContentAlignment::MiddleRight => work_area.y + (work_area.height - height) / 2,
        ContentAlignment::BottomLeft
        | ContentAlignment::BottomCenter
        | ContentAlignment::BottomRight => work_area.bottom() - height - margin,
    };
    ScreenRect::new(x, y, width, height)
}
