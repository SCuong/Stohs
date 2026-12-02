//! Topmost borderless Win32 Pin-to-Screen floating image window.
//!
//! Supports left-drag reposition, wheel zoom (`25%..500%`), `Ctrl+Wheel` opacity,
//! double-click / `Esc` close, and right-click menu (`Copy`, `Reset Size`, `Close`).

use std::sync::OnceLock;

use stohs_core::image_io::RgbaImage;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, DIB_RGB_COLORS, EndPaint, HALFTONE,
    InvalidateRect, PAINTSTRUCT, SRCCOPY, SetStretchBltMode, StretchDIBits,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GWLP_USERDATA, GetClientRect, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HTCAPTION,
    IDC_ARROW, LWA_ALPHA, LoadCursorW, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
    TrackPopupMenuEx, WM_COMMAND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::Win32Result;
use crate::capture::rgba_to_bgra_bottom_up;
use crate::clipboard;
use crate::overlay_state::ScreenPoint;
use crate::raii::last_win32_error;
use crate::single_instance::to_wide;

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
    /// Pre-converted bottom-up BGRA buffer for zero-allocation `StretchDIBits` paints.
    bgra_bottom_up: Vec<u8>,
    scale_percent: i32,
    opacity: u8,
}

impl PinWindowState {
    fn new(image: RgbaImage, opacity: u8) -> Self {
        let bgra_bottom_up = rgba_to_bgra_bottom_up(&image);
        Self {
            image,
            bgra_bottom_up,
            scale_percent: 100,
            opacity,
        }
    }

    fn scaled_dimensions(&self) -> (i32, i32) {
        let w = ((self.image.width as i64 * i64::from(self.scale_percent)) / 100).max(24) as i32;
        let h = ((self.image.height as i64 * i64::from(self.scale_percent)) / 100).max(24) as i32;
        (w, h)
    }
}

/// Spawn a non-blocking Pin-to-Screen topmost floating image window owned by its message loop.
///
/// The returned window lives on the calling GUI thread's message pump and frees its resources on close.
pub fn show_pin_window(image: RgbaImage, options: PinWindowOptions) -> Win32Result<isize> {
    if image.width == 0 || image.height == 0 || image.pixels.is_empty() {
        return Err(crate::Win32Error::CaptureFailed(
            "cannot pin empty image".into(),
        ));
    }
    ensure_class_registered()?;

    let pos = options.initial_pos.unwrap_or_else(|| {
        let cur = crate::dpi::cursor_position();
        ScreenPoint::new(cur.x + 16, cur.y + 16)
    });
    let w = image.width.max(24) as i32;
    let h = image.height.max(24) as i32;

    let state = Box::new(PinWindowState::new(image, options.opacity.max(30)));
    let state_ptr = Box::into_raw(state);

    let class_wide = to_wide(PIN_CLASS_NAME);
    let title_wide = to_wide("Stohs Pin");
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;

    // SAFETY: Registers `state_ptr` in `lpParam` / `GWLP_USERDATA`; freed in `WM_NCDESTROY`.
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
    .map_err(|_| {
        // SAFETY: Window creation failed; reclaim boxed state before returning error.
        unsafe { drop(Box::from_raw(state_ptr)) };
        last_win32_error("CreateWindowExW(Pin)")
    })?;

    // SAFETY: Associates `state_ptr` exclusively with `hwnd` until `WM_NCDESTROY`.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), options.opacity.max(30), LWA_ALPHA);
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
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: Matches `EndPaint` below on the same `hwnd`.
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !state_ptr.is_null() {
                // SAFETY: `state_ptr` is owned by `hwnd` until `WM_NCDESTROY`.
                let state = unsafe { &*state_ptr };
                let mut client = RECT::default();
                // SAFETY: Queries current client size.
                unsafe {
                    let _ = GetClientRect(hwnd, &mut client);
                    let _ = SetStretchBltMode(hdc, HALFTONE);
                }
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: state.image.width as i32,
                        biHeight: state.image.height as i32, // positive => bottom-up DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                // SAFETY: `bgra_bottom_up` contains exactly `width * height * 4` bytes.
                unsafe {
                    let _ = StretchDIBits(
                        hdc,
                        0,
                        0,
                        (client.right - client.left).max(1),
                        (client.bottom - client.top).max(1),
                        0,
                        0,
                        state.image.width as i32,
                        state.image.height as i32,
                        Some(state.bgra_bottom_up.as_ptr().cast()),
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
            }
            // SAFETY: Ends paint begun above.
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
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
                // SAFETY: Checks whether Ctrl is held during mouse wheel zoom/opacity.
                let ctrl_down =
                    unsafe { (GetKeyState(VK_CONTROL.0 as i32) & (0x8000u16 as i16)) != 0 };
                if ctrl_down {
                    let new_opacity = {
                        // SAFETY: `state_ptr` is alive until `WM_NCDESTROY`; borrow ends before Win32 call.
                        let state = unsafe { &mut *state_ptr };
                        let step = if delta > 0 { 15i16 } else { -15i16 };
                        state.opacity = (i16::from(state.opacity) + step).clamp(30, 255) as u8;
                        state.opacity
                    };
                    // SAFETY: Updates window alpha opacity cleanly.
                    unsafe {
                        let _ =
                            SetLayeredWindowAttributes(hwnd, COLORREF(0), new_opacity, LWA_ALPHA);
                    }
                } else {
                    let (w, h) = {
                        // SAFETY: `state_ptr` is alive until `WM_NCDESTROY`; borrow ends before `SetWindowPos`.
                        let state = unsafe { &mut *state_ptr };
                        let step = if delta > 0 { 10 } else { -10 };
                        state.scale_percent = (state.scale_percent + step).clamp(25, 500);
                        state.scaled_dimensions()
                    };
                    let mut rc = RECT::default();
                    // SAFETY: Resizes window preserving top-left position.
                    unsafe {
                        let _ = GetWindowRect(hwnd, &mut rc);
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            rc.left,
                            rc.top,
                            w,
                            h,
                            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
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
                        let _ = clipboard::set_clipboard_image(hwnd, &state.image, false, false);
                    }
                    CMD_RESET => {
                        state.scale_percent = 100;
                        state.opacity = 255;
                        let (w, h) = state.scaled_dimensions();
                        // SAFETY: Restores 1:1 pixel dimensions and full opacity.
                        unsafe {
                            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                            let _ = SetWindowPos(
                                hwnd,
                                None,
                                0,
                                0,
                                w,
                                h,
                                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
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
