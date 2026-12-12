//! Topmost borderless Win32 Pin-to-Screen floating image window.
//!
//! Supports left-drag reposition, wheel zoom within the monitor work area, `Ctrl+Wheel` opacity,
//! double-click / `Esc` close, and right-click menu (`Copy`, `Reset Size`, `Close`).

use std::sync::{Arc, OnceLock};

use stohs_core::config::SupportedLanguage;
use stohs_core::i18n::translate;
use stohs_core::image_io::{MAX_IMAGE_BYTES, MAX_IMAGE_DIM, RgbaImage};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTCAPTION, IDC_ARROW, IsWindow,
    LoadCursorW, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, SW_SHOWNOACTIVATE,
    SetWindowLongPtrW, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenuEx,
    ULW_ALPHA, UpdateLayeredWindow, WM_COMMAND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::clipboard;
use crate::dpi::{active_monitor_at_cursor, cursor_position, monitor_from_point};
use crate::error::show_action_error;
use crate::overlay_state::{ScreenPoint, ScreenRect};
use crate::raii::{OwnedCompatibleDc, OwnedGdiObject, last_win32_error};
use crate::single_instance::to_wide;
use crate::{Win32Error, Win32Result};

const PIN_CLASS_NAME: &str = "StohsPinToScreenWindow";
const CMD_COPY: u32 = 1001;
const CMD_RESET: u32 = 1002;
const CMD_CLOSE: u32 = 1003;

static CLASS_REG: OnceLock<()> = OnceLock::new();

#[derive(Debug, Clone, Copy)]
pub struct PinWindowOptions {
    pub initial_pos: Option<ScreenPoint>,
    pub shadow_border: bool,
    pub opacity: u8,
    pub language: SupportedLanguage,
}

impl Default for PinWindowOptions {
    fn default() -> Self {
        Self {
            initial_pos: None,
            shadow_border: true,
            opacity: 255,
            language: SupportedLanguage::English,
        }
    }
}

fn pin_layout(
    image_size: (u32, u32),
    pos: ScreenPoint,
    work_area: ScreenRect,
    scale_percent: i32,
) -> (ScreenRect, i32) {
    let (width, height) = (f64::from(image_size.0), f64::from(image_size.1));
    let max_width = work_area.width.clamp(1, MAX_IMAGE_DIM as i32);
    let max_height = work_area.height.clamp(1, MAX_IMAGE_DIM as i32);
    let pixel_limit = (MAX_IMAGE_BYTES as f64 / (width * height * 4.0)).sqrt();
    let fit = (f64::from(max_width) / width)
        .min(f64::from(max_height) / height)
        .min(pixel_limit);
    let base_scale = (24.0 / width.max(height)).max(1.0).min(fit);
    let max_percent = (fit / base_scale * 100.0).floor().clamp(100.0, 500.0) as i32;
    let percent = scale_percent.clamp(25, max_percent);
    let scale = (base_scale * f64::from(percent) / 100.0).min(fit);
    let width = (width * scale).floor().max(1.0) as i32;
    let height = (height * scale).floor().max(1.0) as i32;
    let x = pos
        .x
        .clamp(work_area.x, work_area.x.saturating_add(max_width - width));
    let y = pos
        .y
        .clamp(work_area.y, work_area.y.saturating_add(max_height - height));
    (ScreenRect::new(x, y, width, height), percent)
}

fn pin_work_area(anchor: ScreenPoint) -> ScreenRect {
    let monitor = monitor_from_point(anchor).unwrap_or_else(active_monitor_at_cursor);
    if monitor.work_area.is_valid() {
        monitor.work_area
    } else {
        monitor.bounds
    }
}

struct PinWindowState {
    image: Arc<RgbaImage>,
    surface: Option<PinSurface>,
    scale_percent: i32,
    opacity: u8,
    language: SupportedLanguage,
}

impl PinWindowState {
    fn new(image: RgbaImage, options: PinWindowOptions) -> Self {
        Self {
            image: Arc::new(image),
            surface: None,
            scale_percent: 100,
            opacity: options.opacity.max(30),
            language: options.language,
        }
    }

    fn resize(&mut self, hwnd: HWND, scale_percent: i32, opacity: u8) {
        let mut window = RECT::default();
        // SAFETY: Queries the current bounds of this pin on its GUI thread.
        if unsafe { GetWindowRect(hwnd, &mut window) }.is_err() {
            return;
        }
        let rect = ScreenRect::from_ltrb(window.left, window.top, window.right, window.bottom);
        let pos = ScreenPoint::new(rect.x, rect.y);
        let center = ScreenPoint::new(rect.x + rect.width / 2, rect.y + rect.height / 2);
        let (placement, percent) = pin_layout(
            (self.image.width, self.image.height),
            pos,
            pin_work_area(center),
            scale_percent,
        );
        if self.present(hwnd, Some(placement), opacity).is_ok() {
            self.scale_percent = percent;
        }
    }

    fn present(
        &mut self,
        hwnd: HWND,
        placement: Option<ScreenRect>,
        opacity: u8,
    ) -> Win32Result<()> {
        let pending = if let Some(bounds) = placement
            && self.surface.as_ref().is_none_or(|surface| {
                surface.size.cx != bounds.width || surface.size.cy != bounds.height
            }) {
            Some(PinSurface::new(&self.image, bounds.width, bounds.height)?)
        } else {
            None
        };
        let Some(surface) = pending.as_ref().or(self.surface.as_ref()) else {
            return Err(Win32Error::CaptureFailed(
                "The pin surface is unavailable".into(),
            ));
        };
        let position = placement.map(|bounds| POINT {
            x: bounds.x,
            y: bounds.y,
        });
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: The surface holds a selected 32-bpp premultiplied DIB and lives through the call.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                position.as_ref().map(|pos| pos as *const POINT),
                Some(&surface.size),
                Some(surface.dc.0),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .map_err(|error| Win32Error::Win32 {
            op: "display the pinned image",
            detail: error.message(),
        })?;
        if let Some(surface) = pending {
            self.surface = Some(surface);
        }
        self.opacity = opacity;
        Ok(())
    }
}

struct PinSurface {
    // The memory DC drops first, releasing the selected bitmap.
    dc: OwnedCompatibleDc,
    _bitmap: OwnedGdiObject,
    size: SIZE,
}

impl PinSurface {
    fn new(image: &RgbaImage, width: i32, height: i32) -> Win32Result<Self> {
        let mut bgra = image.clone();
        for pixel in bgra.pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = *pixel;
            let premultiply = |value: u8| ((u16::from(value) * u16::from(a) + 127) / 255) as u8;
            *pixel = [premultiply(b), premultiply(g), premultiply(r), a];
        }
        if (bgra.width, bgra.height) != (width as u32, height as u32) {
            bgra = bgra.resize_bilinear(width as u32, height as u32)?;
        }
        // SAFETY: Uses a memory DC compatible with the current screen.
        let dc = OwnedCompatibleDc::new(unsafe { CreateCompatibleDC(None) })
            .ok_or_else(|| last_win32_error("CreateCompatibleDC for pin"))?;
        let info = BITMAPINFO {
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
        let mut bits = std::ptr::null_mut();
        // SAFETY: DIB dimensions match the validated 32-bpp buffer and `bits` is writable.
        let bitmap =
            unsafe { CreateDIBSection(Some(dc.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                .map_err(|error| Win32Error::Win32 {
                    op: "create a pin bitmap",
                    detail: error.message(),
                })?;
        let bitmap =
            OwnedGdiObject::new(bitmap.into()).ok_or_else(|| last_win32_error("pin bitmap"))?;
        if bits.is_null() {
            return Err(Win32Error::CaptureFailed(
                "The pin bitmap has no writable buffer".into(),
            ));
        }
        // SAFETY: GDI allocated width * height * 4 bytes and no other code accesses this DIB.
        unsafe {
            std::ptr::copy_nonoverlapping(bgra.pixels.as_ptr(), bits.cast(), bgra.pixels.len());
            if SelectObject(dc.0, bitmap.0).is_invalid() {
                return Err(last_win32_error("select the pin bitmap"));
            }
        }
        Ok(Self {
            dc,
            _bitmap: bitmap,
            size: SIZE {
                cx: width,
                cy: height,
            },
        })
    }
}

/// Spawn a non-blocking Pin-to-Screen topmost floating image window owned by its message loop.
///
/// The returned window lives on the calling GUI thread's message pump and frees its resources on close.
pub fn show_pin_window(image: RgbaImage, options: PinWindowOptions) -> Win32Result<isize> {
    if image.width == 0
        || image.height == 0
        || image.width > MAX_IMAGE_DIM
        || image.height > MAX_IMAGE_DIM
        || image.pixels.len() > MAX_IMAGE_BYTES
        || image.pixels.len() as u64 != u64::from(image.width) * u64::from(image.height) * 4
    {
        return Err(crate::Win32Error::CaptureFailed(
            "The pinned image has invalid dimensions or pixel data".into(),
        ));
    }
    ensure_class_registered()?;

    let anchor = options.initial_pos.unwrap_or_else(cursor_position);
    let desired = options.initial_pos.unwrap_or_else(|| {
        ScreenPoint::new(anchor.x.saturating_add(16), anchor.y.saturating_add(16))
    });
    let (placement, _) = pin_layout(
        (image.width, image.height),
        desired,
        pin_work_area(anchor),
        100,
    );

    let mut state = Box::new(PinWindowState::new(image, options));

    let class_wide = to_wide(PIN_CLASS_NAME);
    let title_wide = to_wide(translate(options.language, "StohsUi_PinTitle", "Stohs Pin"));
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;

    // SAFETY: The class and title are static, NUL-terminated Win32 strings for this GUI thread.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_wide.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            WS_POPUP,
            placement.x,
            placement.y,
            placement.width,
            placement.height,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|_| last_win32_error("CreateWindowExW(Pin)"))?;
    if let Err(error) = state.present(hwnd, Some(placement), state.opacity) {
        // SAFETY: The window is owned by this thread and has no attached state yet.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return Err(error);
    }

    // SAFETY: Associates `state_ptr` exclusively with `hwnd` until `WM_NCDESTROY`.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    Ok(hwnd.0 as isize)
}

fn ensure_class_registered() -> Win32Result<()> {
    let mut err: Option<crate::Win32Error> = None;
    CLASS_REG.get_or_init(|| {
        let class_wide = to_wide(PIN_CLASS_NAME);
        // SAFETY: Current process HINSTANCE.
        let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        // SAFETY: Standard system arrow cursor.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(pin_wnd_proc),
            hInstance: HINSTANCE(hmod.0),
            hCursor: cursor,
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };
        // SAFETY: Static class name pointer stays live while `RegisterClassW` copies it.
        if unsafe { RegisterClassW(&wc) } == 0 {
            err = Some(last_win32_error("RegisterClassW(Pin)"));
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

unsafe extern "system" fn pin_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Reads pointer stored in `GWLP_USERDATA` for this window.
    let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PinWindowState;

    match msg {
        WM_LBUTTONDOWN => {
            let mut point = POINT {
                x: i32::from(lparam.0 as i16),
                y: i32::from((lparam.0 >> 16) as i16),
            };
            // SAFETY: The caption message expects screen coordinates for this window.
            if unsafe { ClientToScreen(hwnd, &mut point) }.as_bool() {
                let position = u32::from(point.x as u16) | (u32::from(point.y as u16) << 16);
                // SAFETY: The message targets this window and carries packed coordinates by value.
                unsafe {
                    let _ = PostMessageW(
                        Some(hwnd),
                        WM_NCLBUTTONDOWN,
                        WPARAM(HTCAPTION as usize),
                        LPARAM(position as isize),
                    );
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            // SAFETY: Closes pinned image window on double click.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                // SAFETY: Closes pinned image window on Escape.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            // SAFETY: Default handling for other keys.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEWHEEL => {
            if !state_ptr.is_null() {
                let delta = ((wparam.0 >> 16) as u16) as i16;
                // SAFETY: The state belongs to the GUI thread; GetKeyState reads this input queue.
                let (state, ctrl_down) = unsafe {
                    (
                        &mut *state_ptr,
                        (GetKeyState(VK_CONTROL.0 as i32) & i16::MIN) != 0,
                    )
                };
                if ctrl_down {
                    let step = if delta > 0 { 15 } else { -15 };
                    let opacity = (i16::from(state.opacity) + step).clamp(30, 255) as u8;
                    let _ = state.present(hwnd, None, opacity);
                } else {
                    let step = if delta > 0 { 10 } else { -10 };
                    state.resize(hwnd, state.scale_percent + step, state.opacity);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !state_ptr.is_null() {
                // SAFETY: The pin state stays valid while its window handles the message.
                let language = unsafe { (*state_ptr).language };
                show_context_menu(hwnd, language);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = (wparam.0 & 0xFFFF) as u32;
            if !state_ptr.is_null() {
                match cmd {
                    CMD_COPY => {
                        // SAFETY: Own the image before calling native clipboard and dialog APIs,
                        // which can dispatch messages and close the pin.
                        let (image, language) = unsafe {
                            let state = &*state_ptr;
                            (Arc::clone(&state.image), state.language)
                        };
                        copy_pin_image(hwnd, &image, language);
                    }
                    CMD_RESET => {
                        // SAFETY: This pin state belongs to the window's GUI thread.
                        unsafe { (&mut *state_ptr).resize(hwnd, 100, 255) };
                    }
                    CMD_CLOSE => {
                        // SAFETY: User requested closing pinned window.
                        unsafe {
                            let _ = DestroyWindow(hwnd);
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !state_ptr.is_null() {
                // SAFETY: Reclaims owned `PinWindowState` once on final teardown.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(state_ptr));
                }
            }
            // SAFETY: Forwards final destruction message.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // SAFETY: Standard fallback for unhandled messages.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn copy_pin_image(hwnd: HWND, image: &RgbaImage, language: SupportedLanguage) {
    let Err(error) = clipboard::set_clipboard_image(hwnd, image, false, true) else {
        return;
    };
    // SAFETY: The owning window may have closed in a nested message while writing the clipboard.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return;
    }
    let detail = match error {
        Win32Error::ClipboardBusy { .. } => translate(
            language,
            "StohsUi_ClipboardBusyRetry",
            "Another app is using the clipboard. Try copying the image again.",
        )
        .into(),
        error => error.to_string(),
    };
    show_action_error(
        hwnd,
        translate(
            language,
            "StohsUi_ToastClipboardCopyFailed",
            "Clipboard copy failed",
        ),
        &detail,
    );
}

fn show_context_menu(hwnd: HWND, language: SupportedLanguage) {
    // SAFETY: Creates popup menu destroyed right after `TrackPopupMenuEx`.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let copy_w = to_wide(translate(language, "StohsUi_CopyImage", "Copy image"));
    let reset_w = to_wide(translate(
        language,
        "StohsUi_PinReset",
        "Reset size & opacity",
    ));
    let close_w = to_wide(translate(language, "StohsUi_Close", "Close"));
    // SAFETY: Appends menu items with static command IDs.
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, CMD_COPY as usize, PCWSTR(copy_w.as_ptr()));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_RESET as usize,
            PCWSTR(reset_w.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_CLOSE as usize,
            PCWSTR(close_w.as_ptr()),
        );
    }
    let mut pt = POINT::default();
    // SAFETY: Queries cursor screen coordinates for popup placement.
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    // SAFETY: Synchronous modal popup menu returning selected command ID.
    let chosen = unsafe {
        TrackPopupMenuEx(
            menu,
            (TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD).0,
            pt.x,
            pt.y,
            hwnd,
            None,
        )
    };
    // SAFETY: Frees popup menu immediately after selection.
    unsafe {
        let _ = DestroyMenu(menu);
    }
    if chosen.0 != 0 {
        // SAFETY: Dispatches menu selection to `hwnd`.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(chosen.0 as usize), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pins_fit_the_selected_monitor_and_zoom_out_from_the_fitted_size() {
        let area = ScreenRect::new(-1280, 32, 1280, 720);
        let requested = ScreenPoint::new(8, 716);
        let original = (8000, 4000);
        let (initial, percent) = pin_layout(original, requested, area, 100);
        assert_eq!(initial, ScreenRect::new(-1280, 112, 1280, 640));
        assert_eq!(percent, 100);
        assert_eq!(
            pin_layout(original, requested, area, 110),
            (initial, percent)
        );
        let (smaller, _) = pin_layout(original, requested, area, 90);
        assert!(area.contains_rect(smaller));
        assert_eq!((smaller.width, smaller.height), (1152, 576));
        let ordinary = (320, 240);
        let pos = ScreenPoint::new(-800, 150);
        assert_eq!(
            pin_layout(ordinary, pos, area, 100).0,
            ScreenRect::new(-800, 150, 320, 240)
        );
    }
}
