//! GDI screen/window capture, cursor capture, and native Win32 window/control enumeration.

use std::collections::HashSet;

use stohs_core::image_io::RgbaImage;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetDC, HBITMAP, SRCCOPY, SelectObject,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, EnumChildWindows, EnumWindows, GWL_EXSTYLE,
    GetClassNameW, GetClientRect, GetCursorInfo, GetDesktopWindow, GetForegroundWindow,
    GetIconInfo, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, HCURSOR, ICONINFO,
    IsIconic, IsWindowVisible, LoadCursorW, SetForegroundWindow, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use crate::dpi::rect_to_screen_rect;
use crate::overlay_state::{ScreenPoint, ScreenRect};
use crate::raii::{
    OwnedCompatibleDc, OwnedGdiObject, OwnedHandle, OwnedWindowDc, last_win32_error,
};
use crate::window_hit_test::{NativeRectKind, WindowRectEntry};
use crate::{Win32Error, Win32Result};

/// Captured cursor bitmap + hotspot so the overlay/editor can toggle or flatten it.
#[derive(Debug, Clone)]
pub struct CapturedCursor {
    pub position: ScreenPoint,
    pub hotspot: ScreenPoint,
    pub image: RgbaImage,
}

/// Raw top-down 32bpp BGRA virtual screen buffer for zero-roundtrip Direct2D overlay presentation.
#[derive(Debug, Clone)]
pub struct BgraFrame {
    pub bounds: ScreenRect,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl BgraFrame {
    pub fn pixel_rgb(&self, screen_pt: ScreenPoint) -> Option<[u8; 3]> {
        if !self.bounds.contains_point(screen_pt) {
            return None;
        }
        let lx = (screen_pt.x - self.bounds.x) as usize;
        let ly = (screen_pt.y - self.bounds.y) as usize;
        let idx = (ly * self.width as usize + lx) * 4;
        if idx + 3 >= self.bgra.len() {
            return None;
        }
        Some([self.bgra[idx + 2], self.bgra[idx + 1], self.bgra[idx]])
    }

    pub fn crop_rgba(&self, target: ScreenRect) -> Win32Result<RgbaImage> {
        let clipped = target.intersect(self.bounds);
        if !clipped.is_valid() {
            return Err(Win32Error::CaptureFailed(
                "cropped region outside frame".into(),
            ));
        }
        let cw = clipped.width as usize;
        let ch = clipped.height as usize;
        let src_w = self.width as usize;
        let ox = (clipped.x - self.bounds.x) as usize;
        let oy = (clipped.y - self.bounds.y) as usize;
        let mut rgba = vec![0u8; cw * ch * 4];
        for row in 0..ch {
            let src_start = ((oy + row) * src_w + ox) * 4;
            let dst_start = row * cw * 4;
            let Some(src_slice) = self.bgra.get(src_start..src_start + cw * 4) else {
                return Err(Win32Error::CaptureFailed(
                    "truncated BGRA source buffer".into(),
                ));
            };
            let dst_slice = &mut rgba[dst_start..dst_start + cw * 4];
            for (s, d) in src_slice
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_slice.as_chunks_mut::<4>().0.iter_mut())
            {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        Ok(RgbaImage::from_rgba(
            clipped.width as u32,
            clipped.height as u32,
            rgba,
        )?)
    }
}

/// Capture any screen-space rectangle (`SRCCOPY | CAPTUREBLT`) using a 32bpp top-down DIB.
pub fn capture_screen_bgra(rect: ScreenRect) -> Win32Result<BgraFrame> {
    if !rect.is_valid() {
        return Err(Win32Error::CaptureFailed("empty capture rectangle".into()));
    }

    // SAFETY: `GetDesktopWindow()` returns the desktop HWND; DC released by `OwnedWindowDc`.
    let desktop = unsafe { GetDesktopWindow() };
    // SAFETY: Acquires screen DC for the desktop window; released on drop by `OwnedWindowDc`.
    let screen_dc_raw = unsafe { GetDC(Some(desktop)) };
    let screen_dc =
        OwnedWindowDc::new(desktop, screen_dc_raw).ok_or_else(|| last_win32_error("GetDC"))?;

    // SAFETY: `screen_dc.hdc` is valid; memory DC deleted by `OwnedCompatibleDc`.
    let mem_dc_raw = unsafe { CreateCompatibleDC(Some(screen_dc.hdc)) };
    let mem_dc =
        OwnedCompatibleDc::new(mem_dc_raw).ok_or_else(|| last_win32_error("CreateCompatibleDC"))?;

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: rect.width,
            biHeight: -rect.height, // negative => top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: Creates a 32bpp top-down DIB section and writes its pixel pointer to `bits_ptr`.
    let hbitmap: HBITMAP =
        unsafe { CreateDIBSection(Some(mem_dc.0), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
            .map_err(|e| Win32Error::Win32 {
            op: "CreateDIBSection",
            detail: e.message(),
        })?;
    let _bmp_guard =
        OwnedGdiObject::new(hbitmap.into()).ok_or_else(|| last_win32_error("CreateDIBSection"))?;

    if bits_ptr.is_null() {
        return Err(Win32Error::CaptureFailed(
            "CreateDIBSection returned null pixel buffer".into(),
        ));
    }

    // SAFETY: `hbitmap` is valid and selected into `mem_dc.0`; we restore `prev` before dropping.
    let prev = unsafe { SelectObject(mem_dc.0, hbitmap.into()) };
    // SAFETY: Both `mem_dc.0` and `screen_dc.hdc` are valid DCs with matching 32bpp DIB backing.
    let bitblt_res = unsafe {
        BitBlt(
            mem_dc.0,
            0,
            0,
            rect.width,
            rect.height,
            Some(screen_dc.hdc),
            rect.x,
            rect.y,
            SRCCOPY | CAPTUREBLT,
        )
    };
    // SAFETY: Restore prior GDI object so `_bmp_guard` is not selected when deleted.
    unsafe {
        let _ = SelectObject(mem_dc.0, prev);
    }

    bitblt_res.map_err(|e| Win32Error::Win32 {
        op: "BitBlt",
        detail: e.message(),
    })?;

    let byte_len = (rect.width as usize) * (rect.height as usize) * 4;
    // SAFETY: `bits_ptr` points to `byte_len` valid BGRA bytes owned by `_bmp_guard` (still alive).
    let bgra = unsafe { std::slice::from_raw_parts(bits_ptr.cast::<u8>(), byte_len) }.to_vec();
    Ok(BgraFrame {
        bounds: rect,
        width: rect.width as u32,
        height: rect.height as u32,
        bgra,
    })
}

/// Capture a physical desktop rectangle via GDI BitBlt into top-down opaque RGBA pixels.
pub fn capture_screen_rect(rect: ScreenRect) -> Win32Result<RgbaImage> {
    let frame = capture_screen_bgra(rect)?;
    Ok(RgbaImage::from_bgra_opaque(
        frame.width,
        frame.height,
        &frame.bgra,
    )?)
}

/// Convert top-down RGBA pixels into a bottom-up 32bpp BGRA DIB byte buffer for GDI blits.
pub(crate) fn rgba_to_bgra_bottom_up(img: &RgbaImage) -> Vec<u8> {
    let w = img.width as usize;
    let h = img.height as usize;
    let stride = w * 4;
    let mut out = vec![0u8; stride * h];
    for y in 0..h {
        let src_row = &img.pixels[(h - 1 - y) * stride..(h - y) * stride];
        let dst_row = &mut out[y * stride..(y + 1) * stride];
        for (src, dst) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
    }
    out
}

/// Capture the current mouse cursor bitmap (preserving alpha/XOR mask via black & white rendering).
pub fn capture_cursor() -> Option<CapturedCursor> {
    let mut ci = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `ci.cbSize` initialized; `GetCursorInfo` populates cursor state.
    if unsafe { GetCursorInfo(&mut ci) }.is_err()
        || (ci.flags.0 & CURSOR_SHOWING.0) == 0
        || ci.hCursor.is_invalid()
    {
        return None;
    }

    let mut ii = ICONINFO::default();
    // SAFETY: `ci.hCursor` is a valid cursor handle; `hbmMask`/`hbmColor` are freed below.
    if unsafe { GetIconInfo(ci.hCursor.into(), &mut ii) }.is_err() {
        return None;
    }
    let _mask_guard = OwnedGdiObject::new(ii.hbmMask.into());
    let _color_guard = OwnedGdiObject::new(ii.hbmColor.into());
    Some(CapturedCursor {
        position: ScreenPoint::new(ci.ptScreenPos.x, ci.ptScreenPos.y),
        hotspot: ScreenPoint::new(ii.xHotspot as i32, ii.yHotspot as i32),
        image: rasterize_cursor(ci.hCursor)?,
    })
}

pub fn load_system_cursor(resource_id: u16) -> Option<RgbaImage> {
    if resource_id == 0 {
        return None;
    }
    // SAFETY: A nonzero 16-bit resource ordinal is MAKEINTRESOURCEW. The OS owns the handle.
    let cursor =
        unsafe { LoadCursorW(None, PCWSTR(usize::from(resource_id) as *const u16)) }.ok()?;
    rasterize_cursor(cursor)
}

fn rasterize_cursor(cursor: HCURSOR) -> Option<RgbaImage> {
    // Render cursor onto black & white 32x32 DIBs to recover true per-pixel alpha cleanly.
    let size = 32i32;
    let black = draw_icon_on_solid(cursor, size, 0x0000_0000)?;
    let white = draw_icon_on_solid(cursor, size, 0x00FF_FFFF)?;

    let mut rgba = vec![0u8; (size as usize) * (size as usize) * 4];
    for ((b_px, w_px), dst) in black
        .as_chunks::<4>()
        .0
        .iter()
        .zip(white.as_chunks::<4>().0.iter())
        .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
    {
        // On white vs black: delta = 255 - alpha for standard premultiplied alpha.
        let dr = w_px[2].saturating_sub(b_px[2]);
        let dg = w_px[1].saturating_sub(b_px[1]);
        let db = w_px[0].saturating_sub(b_px[0]);
        let avg_diff = ((u16::from(dr) + u16::from(dg) + u16::from(db)) / 3) as u8;
        let a = 255u8.saturating_sub(avg_diff);
        if a == 0 {
            *dst = [0, 0, 0, 0];
        } else {
            let unpremul = |c: u8| -> u8 { ((u16::from(c) * 255) / u16::from(a)).min(255) as u8 };
            dst[0] = unpremul(b_px[2]);
            dst[1] = unpremul(b_px[1]);
            dst[2] = unpremul(b_px[0]);
            dst[3] = a;
        }
    }

    RgbaImage::from_rgba(size as u32, size as u32, rgba).ok()
}

fn draw_icon_on_solid(
    hcursor: windows::Win32::UI::WindowsAndMessaging::HCURSOR,
    size: i32,
    bgrx_fill: u32,
) -> Option<Vec<u8>> {
    // SAFETY: Creates a memory DC compatible with the screen; freed by `OwnedCompatibleDc`.
    let mem_dc_raw = unsafe { CreateCompatibleDC(None) };
    let mem_dc = OwnedCompatibleDc::new(mem_dc_raw)?;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: Valid 32bpp DIB creation.
    let bmp = unsafe { CreateDIBSection(Some(mem_dc.0), &bmi, DIB_RGB_COLORS, &mut ptr, None, 0) }
        .ok()?;
    let _bmp_guard = OwnedGdiObject::new(bmp.into())?;
    if ptr.is_null() {
        return None;
    }

    let byte_len = (size as usize) * (size as usize) * 4;
    // SAFETY: Fill background pixels before drawing cursor.
    let buf = unsafe { std::slice::from_raw_parts_mut(ptr.cast::<u32>(), (size * size) as usize) };
    buf.fill(bgrx_fill);

    // SAFETY: `bmp` selected into `mem_dc.0`, icon drawn, then restored before `_bmp_guard` drops.
    let prev = unsafe { SelectObject(mem_dc.0, bmp.into()) };
    // SAFETY: `mem_dc.0` holds a valid `size x size` DIB and `hcursor` is a valid icon/cursor handle.
    let drawn = unsafe {
        DrawIconEx(
            mem_dc.0,
            0,
            0,
            hcursor.into(),
            size,
            size,
            0,
            None,
            DI_NORMAL,
        )
    };
    // SAFETY: Restores previous bitmap into `mem_dc.0` before `_bmp_guard` deletes `bmp`.
    unsafe {
        let _ = SelectObject(mem_dc.0, prev);
    }
    if drawn.is_err() {
        return None;
    }
    // SAFETY: Copy out the rendered pixels while `_bmp_guard` is alive.
    Some(unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), byte_len) }.to_vec())
}

/// Enumerate visible windows in z-order (plus child controls when `include_children` is true),
/// matching `WindowsRectangleList.cs`.
pub fn enumerate_windows(ignore_hwnds: &[isize], include_children: bool) -> Vec<WindowRectEntry> {
    let mut ctx = EnumCtx {
        entries: Vec::with_capacity(64),
        ignore_hwnds: ignore_hwnds.iter().copied().collect(),
        visited_parents: HashSet::new(),
        include_children,
    };
    let ptr = (&mut ctx as *mut EnumCtx) as isize;
    // SAFETY: `ptr` points to stack-owned `EnumCtx` for the synchronous `EnumWindows` call.
    unsafe {
        let _ = EnumWindows(Some(enum_top_window_cb), LPARAM(ptr));
    }

    // Filter out child entries completely contained inside an earlier opaque top-level window.
    let mut result: Vec<WindowRectEntry> = Vec::with_capacity(ctx.entries.len());
    for entry in ctx.entries {
        let occluded = entry.kind != NativeRectKind::TopLevelWindow
            && result.iter().any(|earlier| {
                earlier.kind == NativeRectKind::TopLevelWindow
                    && earlier.top_level_hwnd != entry.top_level_hwnd
                    && earlier.rect.contains_rect(entry.rect)
            });
        if !occluded {
            result.push(entry);
        }
    }
    result
}

struct EnumCtx {
    entries: Vec<WindowRectEntry>,
    ignore_hwnds: HashSet<isize>,
    visited_parents: HashSet<isize>,
    include_children: bool,
}

unsafe extern "system" fn enum_top_window_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam.0` is a valid `&mut EnumCtx` on the caller stack.
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx) };
    inspect_window(hwnd, None, hwnd, ctx);
    BOOL(1)
}

unsafe extern "system" fn enum_child_window_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam.0` is `(top_hwnd, clip_rect, &mut EnumCtx)`.
    let payload = unsafe { &mut *(lparam.0 as *mut (HWND, ScreenRect, &mut EnumCtx)) };
    inspect_window(hwnd, Some(payload.1), payload.0, payload.2);
    BOOL(1)
}

fn inspect_window(
    hwnd: HWND,
    clip_rect: Option<ScreenRect>,
    top_level_hwnd: HWND,
    ctx: &mut EnumCtx,
) {
    let raw_hwnd = hwnd.0 as isize;
    if ctx.ignore_hwnds.contains(&raw_hwnd) {
        return;
    }

    // SAFETY: Read-only Win32 visibility & iconic checks.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        return;
    }

    let is_top = clip_rect.is_none();
    if is_top {
        if is_cloaked(hwnd) {
            return;
        }
        let class = window_class_name(hwnd);
        if class.eq_ignore_ascii_case("CEF-OSC-WIDGET") {
            return;
        }
        // SAFETY: Read-only extended style query.
        let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_NOACTIVATE.0) != 0 {
            return;
        }
    }

    let raw_rect = extended_window_rect(hwnd);
    let rect = match clip_rect {
        Some(clip) => raw_rect.intersect(clip),
        None => raw_rect,
    };
    if !rect.is_valid() {
        return;
    }

    let title = if is_top {
        window_title(hwnd)
    } else {
        String::new()
    };
    let process_name = if is_top {
        window_process_name(hwnd)
    } else {
        String::new()
    };

    if ctx.include_children && ctx.visited_parents.insert(raw_hwnd) {
        let mut child_payload = (top_level_hwnd, rect, &mut *ctx);
        let ptr = (&mut child_payload as *mut (HWND, ScreenRect, &mut EnumCtx)) as isize;
        // SAFETY: `ptr` lives for the synchronous `EnumChildWindows` invocation.
        unsafe {
            let _ = EnumChildWindows(Some(hwnd), Some(enum_child_window_cb), LPARAM(ptr));
        }
    }

    if is_top {
        if let Some(client) = client_rect_screen(hwnd)
            && client.is_valid()
            && client != rect
        {
            ctx.entries.push(WindowRectEntry {
                hwnd: raw_hwnd,
                top_level_hwnd: top_level_hwnd.0 as isize,
                rect: client,
                kind: NativeRectKind::ClientArea,
                title: title.clone(),
                process_name: process_name.clone(),
            });
        }
        ctx.entries.push(WindowRectEntry {
            hwnd: raw_hwnd,
            top_level_hwnd: top_level_hwnd.0 as isize,
            rect,
            kind: NativeRectKind::TopLevelWindow,
            title,
            process_name,
        });
    } else {
        ctx.entries.push(WindowRectEntry {
            hwnd: raw_hwnd,
            top_level_hwnd: top_level_hwnd.0 as isize,
            rect,
            kind: NativeRectKind::ChildControl,
            title,
            process_name,
        });
    }
}

pub fn extended_window_rect(hwnd: HWND) -> ScreenRect {
    let mut rect = RECT::default();
    // SAFETY: Query DWM extended frame bounds first, falling back to `GetWindowRect`.
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok {
        // SAFETY: Fallback `GetWindowRect` on valid HWND.
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut rect) }
            .is_err()
        {
            return ScreenRect::EMPTY;
        }
    }
    rect_to_screen_rect(rect)
}

fn client_rect_screen(hwnd: HWND) -> Option<ScreenRect> {
    let mut cr = RECT::default();
    // SAFETY: `cr` is a valid out-pointer.
    if unsafe { GetClientRect(hwnd, &mut cr) }.is_err() {
        return None;
    }
    let mut tl = POINT {
        x: cr.left,
        y: cr.top,
    };
    let mut br = POINT {
        x: cr.right,
        y: cr.bottom,
    };
    // SAFETY: Converts client top-left and bottom-right coordinates to screen coordinates.
    let ok_tl = unsafe { ClientToScreen(hwnd, &mut tl) }.as_bool();
    // SAFETY: `br` is a valid mutable `POINT` on stack and `hwnd` is a live window handle.
    let ok_br = unsafe { ClientToScreen(hwnd, &mut br) }.as_bool();
    if !ok_tl || !ok_br {
        return None;
    }
    Some(ScreenRect::from_ltrb(tl.x, tl.y, br.x, br.y))
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a valid 4-byte out-buffer for `DWMWA_CLOAKED`.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    }
    .is_ok();
    ok && cloaked != 0
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: Stack buffer `buf` bounds checked by `GetClassNameW`.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: Stack buffer `buf` bounds checked by `GetWindowTextW`.
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

pub fn window_process_name(hwnd: HWND) -> String {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out-pointer.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return String::new();
    }
    // SAFETY: Query-only limited handle closed by `OwnedHandle`.
    let Ok(raw) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return String::new();
    };
    let Some(proc_handle) = OwnedHandle::new(raw) else {
        return String::new();
    };
    let mut buf = [0u16; 260];
    let mut size = buf.len() as u32;
    // SAFETY: `buf` holds `size` UTF-16 code units.
    if unsafe {
        QueryFullProcessImageNameW(
            proc_handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
    }
    .is_err()
    {
        return String::new();
    }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    std::path::Path::new(&full)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

/// Query the DWM extended frame bounds of a native window handle (`isize`).
pub fn window_rect_for_hwnd(raw: isize) -> Option<ScreenRect> {
    if raw == 0 {
        return None;
    }
    let rect = extended_window_rect(HWND(raw as *mut _));
    if rect.is_valid() { Some(rect) } else { None }
}

/// Bring a user-selected window forward before taking visible desktop pixels.
pub fn activate_capture_window(raw: isize) -> Option<ScreenRect> {
    let hwnd = HWND(raw as *mut _);
    // SAFETY: Window-manager queries and normal activation of a visible user-selected target.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        if GetForegroundWindow() != hwnd {
            if !SetForegroundWindow(hwnd).as_bool() {
                return None;
            }
            let _ = DwmFlush();
        }
        if GetForegroundWindow() != hwnd {
            return None;
        }
    }
    window_rect_for_hwnd(raw)
}

/// Alpha-over composite a captured cursor image onto `dst` whose origin is `bounds`.
pub fn cursor_capture_composite(dst: &mut RgbaImage, bounds: ScreenRect, cursor: &CapturedCursor) {
    let ox = cursor.position.x - cursor.hotspot.x - bounds.x;
    let oy = cursor.position.y - cursor.hotspot.y - bounds.y;
    let cw = cursor.image.width as i32;
    let ch = cursor.image.height as i32;
    let dw = dst.width as i32;
    let dh = dst.height as i32;

    for cy in 0..ch {
        let dy = oy + cy;
        if dy < 0 || dy >= dh {
            continue;
        }
        for cx in 0..cw {
            let dx = ox + cx;
            if dx < 0 || dx >= dw {
                continue;
            }
            let s_off = ((cy * cw + cx) * 4) as usize;
            let d_off = ((dy * dw + dx) * 4) as usize;
            let sa = f32::from(cursor.image.pixels[s_off + 3]) / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let inv = 1.0 - sa;
            for ch_idx in 0..3 {
                let blended = f32::from(cursor.image.pixels[s_off + ch_idx]) * sa
                    + f32::from(dst.pixels[d_off + ch_idx]) * inv;
                dst.pixels[d_off + ch_idx] = blended.clamp(0.0, 255.0).round() as u8;
            }
            dst.pixels[d_off + 3] = 255;
        }
    }
}

/// Helper to drop unused GDI `HBITMAP` if needed cleanly.
pub fn delete_gdi_handle(obj: windows::Win32::Graphics::Gdi::HGDIOBJ) {
    if !obj.is_invalid() {
        // SAFETY: Caller hands over ownership of `obj`.
        unsafe {
            let _ = DeleteObject(obj);
        }
    }
}
