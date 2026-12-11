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
    CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    DrawTextW, EndPaint, ExtSelectClipRgn, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HALFTONE, HDC,
    InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, RGN_AND, RestoreDC, RoundRect,
    SRCCOPY, SaveDC, SelectObject, SetBkMode, SetStretchBltMode, SetTextColor, SetWindowRgn,
    StretchDIBits, TRANSPARENT,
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
const DEFAULT_TOAST_WIDTH: i32 = 344;
const TEXT_ONLY_HEIGHT: i32 = 76;
const MAX_IMAGE_TOAST_HEIGHT: i32 = 292;
const TOAST_PADDING: i32 = 12;
const PREVIEW_GAP: i32 = 8;
const CAPTION_HEIGHT: i32 = 38;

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
    scale: f32,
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

        let size = payload.settings.toast_window_size;
        let w = if size.width == TaskSettingsGeneral::default().toast_window_size.width {
            DEFAULT_TOAST_WIDTH
        } else {
            size.width.clamp(240, 640)
        };
        let mon = active_monitor_at_cursor();
        let scale = mon.scale_factor();
        let margin = scaled(TOAST_PADDING, scale);
        let w = scaled(w, scale).min((mon.work_area.width - 2 * margin).max(1));
        let height_limit = scaled(size.height.clamp(64, MAX_IMAGE_TOAST_HEIGHT), scale)
            .min((mon.work_area.height - 2 * margin).max(1));
        let bgra_thumb = payload
            .thumbnail
            .as_ref()
            .filter(|img| img.width > 0 && img.height > 0 && !img.pixels.is_empty())
            .map(|img| (img.width, img.height, rgba_to_bgra_bottom_up(img)));
        let h = bgra_thumb
            .as_ref()
            .and_then(|&(tw, th, _)| preview_size(w, height_limit, scale, tw, th))
            .map_or_else(
                || height_limit.min(scaled(TEXT_ONLY_HEIGHT, scale)),
                |(_, height)| height + preview_insets(scale),
            );
        let rect = compute_toast_rect(
            mon.work_area,
            w,
            h,
            margin,
            payload.settings.toast_window_placement,
        );

        let new_state = Box::new(ActiveToast {
            title: payload.title,
            subtitle: payload.subtitle,
            bgra_thumb,
            dark_theme: payload.dark_theme,
            scale,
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
            let diameter = scaled(16, scale);
            let clip = CreateRoundRectRgn(0, 0, rect.width, rect.height, diameter, diameter);
            if !clip.is_invalid() && SetWindowRgn(hwnd, Some(clip), false) == 0 {
                let _ = DeleteObject(clip.into());
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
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
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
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
                        let alpha = ((1.0 - progress).clamp(0.0, 1.0) * 255.0) as u8;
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

fn scaled(dip: i32, scale: f32) -> i32 {
    (dip as f32 * scale).round() as i32
}

fn preview_insets(scale: f32) -> i32 {
    2 * scaled(TOAST_PADDING, scale) + scaled(PREVIEW_GAP, scale) + scaled(CAPTION_HEIGHT, scale)
}

fn preview_size(width: i32, height: i32, scale: f32, tw: u32, th: u32) -> Option<(i32, i32)> {
    let available_w = width - 2 * scaled(TOAST_PADDING, scale);
    let available_h = height - preview_insets(scale);
    if available_w <= 0 || available_h <= 0 || tw == 0 || th == 0 {
        return None;
    }
    let factor = (available_w as f32 / tw as f32).min(available_h as f32 / th as f32);
    let dw = (tw as f32 * factor).round() as i32;
    let dh = (th as f32 * factor).round() as i32;
    Some((dw.max(1), dh.max(1)))
}

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(u32::from_le_bytes([r, g, b, 0]))
}

fn paint_toast_card(hdc: HDC, rect: RECT, state: &ActiveToast) {
    let (bg, border, primary, secondary) = if state.dark_theme {
        (
            rgb(37, 37, 42),
            rgb(56, 56, 64),
            rgb(244, 244, 247),
            rgb(168, 171, 180),
        )
    } else {
        (
            rgb(243, 244, 247),
            rgb(214, 218, 226),
            rgb(24, 25, 28),
            rgb(92, 97, 108),
        )
    };
    let dip = |value| scaled(value, state.scale);
    let pad = dip(TOAST_PADDING);
    let text_left = rect.left + pad;
    let total = dip(CAPTION_HEIGHT);
    let mut caption_y = ((rect.top + rect.bottom - total) / 2).max(rect.top);

    // SAFETY: All GDI objects are selected only for this paint and restored before deletion.
    unsafe {
        let rounded = |bounds: RECT, diameter, color| {
            let brush = CreateSolidBrush(color);
            let pen = CreatePen(PS_SOLID, 1, border);
            let old_brush = SelectObject(hdc, brush.into());
            let old_pen = SelectObject(hdc, pen.into());
            let _ = RoundRect(
                hdc,
                bounds.left,
                bounds.top,
                bounds.right,
                bounds.bottom,
                diameter,
                diameter,
            );
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());
        };
        rounded(rect, dip(16), bg);

        if let Some((tw, th, ref bytes)) = state.bgra_thumb
            && let Some((dw, dh)) = preview_size(
                rect.right - rect.left,
                rect.bottom - rect.top,
                state.scale,
                tw,
                th,
            )
        {
            let x = (rect.left + rect.right - dw) / 2;
            let y = rect.top + pad;
            let radius = dip(8);
            let clip = CreateRoundRectRgn(x, y, x + dw, y + dh, radius, radius);
            let saved = SaveDC(hdc);
            if saved != 0 && !clip.is_invalid() {
                let _ = ExtSelectClipRgn(hdc, Some(clip), RGN_AND);
            }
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
                x,
                y,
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
            if saved != 0 {
                let _ = RestoreDC(hdc, saved);
            }
            let _ = DeleteObject(clip.into());
            caption_y = y + dh + dip(PREVIEW_GAP);
        }

        let face = to_wide("Segoe UI");
        let make_font = |size, weight| {
            CreateFontW(
                -dip(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
                PCWSTR(face.as_ptr()),
            )
        };
        let title_font = make_font(15, FW_SEMIBOLD.0 as i32);
        let body_font = make_font(13, FW_NORMAL.0 as i32);
        let text_right = rect.right - pad;
        let mut y = caption_y;
        let _ = SetBkMode(hdc, TRANSPARENT);
        let old_font = SelectObject(hdc, title_font.into());
        for (label, color, height) in [
            (state.title.as_str(), primary, dip(20)),
            (state.subtitle.as_str(), secondary, total - dip(20)),
        ] {
            let mut line = RECT {
                left: text_left,
                top: y,
                right: text_right,
                bottom: (y + height).min(rect.bottom),
            };
            let mut text = label.encode_utf16().collect::<Vec<_>>();
            let _ = SetTextColor(hdc, color);
            let _ = DrawTextW(
                hdc,
                &mut text,
                &mut line,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            y += height;
            let _ = SelectObject(hdc, body_font.into());
        }
        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(title_font.into());
        let _ = DeleteObject(body_font.into());
    }
}

fn compute_toast_rect(
    work_area: ScreenRect,
    width: i32,
    height: i32,
    margin: i32,
    alignment: ContentAlignment,
) -> ScreenRect {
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

#[cfg(test)]
mod tests {
    use super::*;
    use stohs_core::{
        config::PngBitDepth,
        image_io::{decode_image_file, encode_png},
    };
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, GdiFlush, PtInRegion,
    };

    #[test]
    fn native_toast_paints_full_width_preview_over_the_caption()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut thumb = RgbaImage::new(180, 120)?;
        for (i, pixel) in thumb.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i % 180, i / 180);
            let color = if (20..160).contains(&x) && (20..100).contains(&y) {
                if y < 45 {
                    [98, 165, 230, 255]
                } else {
                    [37, 104, 172, 255]
                }
            } else {
                [27, 40, 59, 255]
            };
            pixel.copy_from_slice(&color);
        }
        let example = std::env::var_os("STOHS_TOAST_SAMPLE_IMAGE")
            .map(|path| decode_image_file(std::path::Path::new(&path)))
            .transpose()?;
        let thumb = example.as_ref().unwrap_or(&thumb);
        for (name, dark_theme, width, limit, scale) in [
            (
                "light",
                false,
                DEFAULT_TOAST_WIDTH,
                MAX_IMAGE_TOAST_HEIGHT,
                1.0,
            ),
            (
                "dark",
                true,
                scaled(DEFAULT_TOAST_WIDTH, 1.5),
                scaled(MAX_IMAGE_TOAST_HEIGHT, 1.5),
                1.5,
            ),
            ("compact", false, 240, 220, 1.0),
        ] {
            let (preview_w, preview_h) =
                preview_size(width, limit, scale, thumb.width, thumb.height)
                    .ok_or("expected room to display a preview")?;
            let height = preview_h + preview_insets(scale);
            let pad = scaled(TOAST_PADDING, scale);
            let frame = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            let state = ActiveToast {
                title: "Screenshot saved".into(),
                subtitle: "Region capture.png".into(),
                bgra_thumb: Some((thumb.width, thumb.height, rgba_to_bgra_bottom_up(thumb))),
                dark_theme,
                scale,
                settings: TaskSettingsGeneral::default(),
                shown_at: Instant::now(),
                hovered: false,
                tracking_leave: false,
                on_click: Arc::new(|_| {}),
            };
            let mut image = RgbaImage::new(width as u32, height as u32)?;
            // SAFETY: Paints to a private memory bitmap. No desktop window or input is used.
            unsafe {
                let dc = CreateCompatibleDC(None);
                assert!(!dc.is_invalid());
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width,
                        biHeight: -height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut buffer = std::ptr::null_mut();
                let dib = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut buffer, None, 0)?;
                let old = SelectObject(dc, dib.into());
                let diameter = scaled(16, scale);
                let bounds = CreateRoundRectRgn(0, 0, width, height, diameter, diameter);
                let _ = ExtSelectClipRgn(dc, Some(bounds), RGN_AND);
                paint_toast_card(dc, frame, &state);
                let _ = GdiFlush();
                let pixels = std::slice::from_raw_parts(buffer.cast::<u8>(), image.pixels.len());
                for (i, (out, source)) in image
                    .pixels
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(pixels.as_chunks::<4>().0)
                    .enumerate()
                {
                    let point = PtInRegion(bounds, i as i32 % width, i as i32 / width);
                    out.copy_from_slice(&[
                        source[2],
                        source[1],
                        source[0],
                        if point.as_bool() { 255 } else { 0 },
                    ]);
                }
                let _ = SelectObject(dc, old);
                let _ = DeleteObject(bounds.into());
                let _ = DeleteObject(dib.into());
                let _ = DeleteDC(dc);
            }
            let pixel = |x, y| {
                let i = ((y * width + x) * 4) as usize;
                &image.pixels[i..i + 4]
            };
            assert_eq!(pixel(0, 0)[3], 0);
            assert!(
                preview_w > width / 2,
                "a typical landscape capture occupies the card"
            );
            let preview_center = pixel(width / 2, pad + preview_h / 2);
            let background = pixel(width - scaled(15, scale), scaled(7, scale));
            if example.is_none() {
                assert_eq!(preview_center, &[37, 104, 172, 255]);
            }
            let preview_left = (width - preview_w) / 2;
            assert!(
                (preview_left + 4..preview_left + preview_w - 4)
                    .any(|x| pixel(x, pad + preview_h / 2) != background)
            );
            assert_eq!(
                background,
                if dark_theme {
                    &[37, 37, 42, 255]
                } else {
                    &[243, 244, 247, 255]
                }
            );
            let start = pad + preview_h + scaled(PREVIEW_GAP, scale);
            let title_end = start + scaled(20, scale);
            for line in [start..title_end, title_end..height - pad] {
                assert!(
                    (pad..width - pad).any(|x| line.clone().any(|y| pixel(x, y) != background))
                );
            }
            if let Some(dir) = std::env::var_os("STOHS_TOAST_EVIDENCE_DIR") {
                let file = std::path::PathBuf::from(dir).join(format!("toast-{name}.png"));
                std::fs::write(file, encode_png(&image, PngBitDepth::Bit32, 6)?)?;
            }
        }
        assert_eq!(preview_size(344, 292, 1.0, 400, 800), Some((111, 222)));
        Ok(())
    }
}
