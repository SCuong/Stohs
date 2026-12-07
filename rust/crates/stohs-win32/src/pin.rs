//! Topmost borderless Win32 Pin-to-Screen floating image window.
//!
//! Supports left-drag reposition, wheel zoom (`25%..500%`), `Ctrl+Wheel` opacity,
//! double-click / `Esc` close, and right-click menu (`Copy`, `Reset Size`, `Close`).

use std::sync::OnceLock;

use stohs_core::image_io::{MAX_IMAGE_BYTES, MAX_IMAGE_DIM, RgbaImage};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW, HTCAPTION, IDC_ARROW, LoadCursorW,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetWindowLongPtrW,
    ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, TrackPopupMenuEx, ULW_ALPHA,
    UpdateLayeredWindow, WM_COMMAND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::clipboard;
use crate::overlay_state::ScreenPoint;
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
}

impl Default for PinWindowOptions {
    fn default() -> Self {
        Self {
            initial_pos: None,
            shadow_border: true,
            opacity: 255,
        }
    }
}

struct PinWindowState {
    image: RgbaImage,
    surface: Option<PinSurface>,
    scale_percent: i32,
    opacity: u8,
}

impl PinWindowState {
    fn new(image: RgbaImage, opacity: u8) -> Self {
        Self {
            image,
            surface: None,
            scale_percent: 100,
            opacity,
        }
    }

    fn scaled_dimensions(&self) -> (i32, i32) {
        let w = ((self.image.width as i64 * i64::from(self.scale_percent)) / 100).max(24) as i32;
        let h = ((self.image.height as i64 * i64::from(self.scale_percent)) / 100).max(24) as i32;
        (w, h)
    }

    fn set_appearance(&mut self, hwnd: HWND, scale: i32, opacity: u8) {
        let old = (self.scale_percent, self.opacity);
        (self.scale_percent, self.opacity) = (scale, opacity);
        if self.present(hwnd).is_err() {
            (self.scale_percent, self.opacity) = old;
        }
    }

    fn present(&mut self, hwnd: HWND) -> Win32Result<()> {
        let (width, height) = self.scaled_dimensions();
        if self
            .surface
            .as_ref()
            .is_none_or(|surface| surface.size.cx != width || surface.size.cy != height)
        {
            self.surface = Some(PinSurface::new(&self.image, width, height)?);
        }
        let Some(surface) = &self.surface else {
            return Err(Win32Error::CaptureFailed(
                "The pin surface is unavailable".into(),
            ));
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: self.opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: The surface holds a selected 32-bpp premultiplied DIB and lives through the call.
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                None,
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
        })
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

    let pos = options.initial_pos.unwrap_or_else(|| {
        let cur = crate::dpi::cursor_position();
        ScreenPoint::new(cur.x + 16, cur.y + 16)
    });
    let w = image.width.max(24) as i32;
    let h = image.height.max(24) as i32;

    let mut state = Box::new(PinWindowState::new(image, options.opacity.max(30)));

    let class_wide = to_wide(PIN_CLASS_NAME);
    let title_wide = to_wide("Stohs Pin");
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;

    // SAFETY: The class and title are static, NUL-terminated Win32 strings for this GUI thread.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_wide.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            WS_POPUP,
            pos.x,
            pos.y,
            w,
            h,
            None,
            None,
            None,
            None,
        )
    }
    .map_err(|_| last_win32_error("CreateWindowExW(Pin)"))?;
    if let Err(error) = state.present(hwnd) {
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
            // SAFETY: Standard Win32 caption-drag forwarding for borderless windows.
            unsafe {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    lparam,
                );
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
                let (scale, opacity) = if ctrl_down {
                    let step = if delta > 0 { 15 } else { -15 };
                    (
                        state.scale_percent,
                        (i16::from(state.opacity) + step).clamp(30, 255) as u8,
                    )
                } else {
                    let step = if delta > 0 { 10 } else { -10 };
                    ((state.scale_percent + step).clamp(25, 500), state.opacity)
                };
                state.set_appearance(hwnd, scale, opacity);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_context_menu(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = (wparam.0 & 0xFFFF) as u32;
            if !state_ptr.is_null() {
                // SAFETY: `state_ptr` is valid while window handles WM_COMMAND.
                let state = unsafe { &mut *state_ptr };
                match cmd {
                    CMD_COPY => {
                        let _ = clipboard::set_clipboard_image(hwnd, &state.image, false, true);
                    }
                    CMD_RESET => state.set_appearance(hwnd, 100, 255),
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

fn show_context_menu(hwnd: HWND) {
    // SAFETY: Creates popup menu destroyed right after `TrackPopupMenuEx`.
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let copy_w = to_wide("Copy image");
    let reset_w = to_wide("Reset size & opacity");
    let close_w = to_wide("Close");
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
