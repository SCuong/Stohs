//! Win32 clipboard image/text/file placement and reading (`WindowsClipboard.cs` parity).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use stohs_core::config::PngBitDepth;
use stohs_core::image_io::{RgbaImage, encode_png};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::{
    EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::core::PCWSTR;

use crate::raii::{ClipboardGuard, OwnedHGlobal, last_win32_error};
use crate::single_instance::{to_wide, wide_as_le_bytes};
use crate::{Win32Error, Win32Result};

const CF_UNICODETEXT: u32 = 13;
const CF_DIB: u32 = 8;
const CF_HDROP: u32 = 15;
const OPEN_RETRY_COUNT: u32 = 10;
const OPEN_RETRY_DELAY_MS: u64 = 50;

pub fn clipboard_sequence_number() -> u32 {
    // SAFETY: Pure thread-safe Win32 query.
    unsafe { GetClipboardSequenceNumber() }
}

pub fn has_clipboard_image() -> bool {
    // SAFETY: Read-only format availability query.
    unsafe { IsClipboardFormatAvailable(CF_DIB).is_ok() }
}

/// Place a screenshot onto the Windows clipboard as bottom-up `CF_DIB` plus optional `"PNG"` format.
///
/// Mirrors `Stohs.HelpersLib.WindowsClipboard.SetImage`:
/// - `owner` MUST be a valid process HWND (passing null makes `SetClipboardData` fail after `EmptyClipboard`).
/// - When `include_png` is true (`UseAlternativeClipboardCopyImage`), also registers and writes `"PNG"` to retain alpha.
pub fn set_clipboard_image(
    owner: HWND,
    image: &RgbaImage,
    fill_white_background: bool,
    include_png: bool,
) -> Win32Result<()> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }

    let dib = image.to_bottom_up_bgra_dib(fill_white_background)?;
    let png = if include_png {
        Some(encode_png(image, PngBitDepth::Bit32, 1)?)
    } else {
        None
    };

    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is exclusively opened on this thread.
    unsafe {
        EmptyClipboard().map_err(|e| Win32Error::Win32 {
            op: "EmptyClipboard",
            detail: e.message(),
        })?;
    }

    set_clipboard_bytes(CF_DIB, &dib)?;
    if let Some(png_bytes) = png {
        let png_fmt = register_format("PNG")?;
        set_clipboard_bytes(png_fmt, &png_bytes)?;
    }
    Ok(())
}

pub fn set_clipboard_text(owner: HWND, text: &str) -> Win32Result<()> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    let wide = to_wide(text);
    let bytes = wide_as_le_bytes(&wide);
    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is exclusively opened on this thread.
    unsafe {
        EmptyClipboard().map_err(|e| Win32Error::Win32 {
            op: "EmptyClipboard",
            detail: e.message(),
        })?;
    }
    set_clipboard_bytes(CF_UNICODETEXT, bytes)
}

/// Read UTF-16 Unicode text from the clipboard, if present.
pub fn read_clipboard_text(owner: HWND) -> Win32Result<Option<String>> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    // SAFETY: Read-only format availability query.
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() } {
        return Ok(None);
    }
    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is open and `CF_UNICODETEXT` availability was checked.
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) }.map_err(|e| Win32Error::Win32 {
        op: "GetClipboardData",
        detail: e.message(),
    })?;
    let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
    // SAFETY: `hglobal` is owned by the clipboard while `ClipboardGuard` is alive.
    let size = unsafe { GlobalSize(hglobal) };
    if size < 2 {
        return Ok(None);
    }
    // SAFETY: Locking clipboard HGLOBAL for read-only UTF-16 decode.
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return Err(last_win32_error("GlobalLock"));
    }
    let u16_len = size / 2;
    // SAFETY: `ptr` points to `u16_len * 2` readable bytes while locked.
    let raw_u16 = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), u16_len) };
    let nul_end = raw_u16
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(raw_u16.len());
    let text = String::from_utf16_lossy(&raw_u16[..nul_end]);
    // SAFETY: Unlock matching `GlobalLock`.
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Ok(Some(text))
}

/// Place a file path onto the clipboard (`CF_HDROP` / `DROPFILES`).
pub fn set_clipboard_file_drop(owner: HWND, path: &Path) -> Win32Result<()> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    // DROPFILES header (20 bytes): pFiles=20, pt=(0,0), fNC=0, fWide=1
    let mut payload = Vec::with_capacity(128);
    payload.extend_from_slice(&20u32.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&1i32.to_le_bytes()); // fWide = TRUE
    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain([0u16, 0u16]).collect();
    for ch in wide {
        payload.extend_from_slice(&ch.to_le_bytes());
    }

    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is exclusively opened on this thread.
    unsafe {
        EmptyClipboard().map_err(|e| Win32Error::Win32 {
            op: "EmptyClipboard",
            detail: e.message(),
        })?;
    }
    set_clipboard_bytes(CF_HDROP, &payload)
}

/// Read an image (`CF_DIB`) currently on the clipboard (useful for standalone editor & tests).
pub fn read_clipboard_image(owner: HWND) -> Win32Result<Option<RgbaImage>> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    if !has_clipboard_image() {
        return Ok(None);
    }
    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is open and `CF_DIB` availability was checked.
    let handle = unsafe { GetClipboardData(CF_DIB) }.map_err(|e| Win32Error::Win32 {
        op: "GetClipboardData",
        detail: e.message(),
    })?;
    let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
    // SAFETY: `hglobal` is owned by the clipboard while `ClipboardGuard` is alive.
    let size = unsafe { GlobalSize(hglobal) };
    if size < 40 {
        return Ok(None);
    }
    // SAFETY: Locking clipboard HGLOBAL for read-only copy.
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return Err(last_win32_error("GlobalLock"));
    }
    // SAFETY: `ptr` points to `size` readable bytes while locked.
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) }.to_vec();
    // SAFETY: Unlock matching `GlobalLock`.
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }

    parse_dib_to_rgba(&bytes).map(Some)
}

fn parse_dib_to_rgba(dib: &[u8]) -> Win32Result<RgbaImage> {
    if dib.len() < 40 {
        return Err(Win32Error::CaptureFailed("clipboard DIB too small".into()));
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if header_size < 40 || header_size > dib.len() {
        return Err(Win32Error::CaptureFailed(format!(
            "invalid DIB header size {header_size} (len {})",
            dib.len()
        )));
    }
    let width = i32::from_le_bytes([dib[4], dib[5], dib[6], dib[7]]);
    let raw_height = i32::from_le_bytes([dib[8], dib[9], dib[10], dib[11]]);
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    if width <= 0 || raw_height == 0 || (bpp != 24 && bpp != 32) {
        return Err(Win32Error::CaptureFailed(format!(
            "unsupported DIB format {width}x{raw_height} @ {bpp}bpp"
        )));
    }
    let w = width as u32;
    let h = raw_height.unsigned_abs();
    let bottom_up = raw_height > 0;
    let src = dib.get(header_size..).unwrap_or_default();
    let mut out = RgbaImage::new(w, h)?;

    if bpp == 32 {
        let row_bytes = (w as usize) * 4;
        if src.len() < row_bytes * (h as usize) {
            return Err(Win32Error::CaptureFailed("truncated 32bpp DIB".into()));
        }
        for y in 0..h as usize {
            let src_y = if bottom_up { (h as usize) - 1 - y } else { y };
            let srow = &src[src_y * row_bytes..(src_y + 1) * row_bytes];
            let drow = &mut out.pixels[y * row_bytes..(y + 1) * row_bytes];
            for (s, d) in srow
                .as_chunks::<4>()
                .0
                .iter()
                .zip(drow.as_chunks_mut::<4>().0.iter_mut())
            {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
    } else {
        let row_stride = ((w as usize) * 3 + 3) & !3;
        if src.len() < row_stride * (h as usize) {
            return Err(Win32Error::CaptureFailed("truncated 24bpp DIB".into()));
        }
        let dst_row_bytes = (w as usize) * 4;
        for y in 0..h as usize {
            let src_y = if bottom_up { (h as usize) - 1 - y } else { y };
            let srow = &src[src_y * row_stride..];
            let drow = &mut out.pixels[y * dst_row_bytes..(y + 1) * dst_row_bytes];
            for (x, d) in drow.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let off = x * 3;
                d[0] = srow[off + 2];
                d[1] = srow[off + 1];
                d[2] = srow[off];
                d[3] = 255;
            }
        }
    }
    Ok(out)
}

fn open_clipboard_with_retry(owner: HWND) -> Win32Result<ClipboardGuard> {
    for attempt in 0..OPEN_RETRY_COUNT {
        // SAFETY: `owner` is a valid non-null HWND.
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            return Ok(ClipboardGuard);
        }
        if attempt + 1 < OPEN_RETRY_COUNT {
            std::thread::sleep(std::time::Duration::from_millis(OPEN_RETRY_DELAY_MS));
        }
    }
    Err(Win32Error::ClipboardBusy {
        attempts: OPEN_RETRY_COUNT,
    })
}

fn register_format(name: &str) -> Win32Result<u32> {
    let wide = to_wide(name);
    // SAFETY: Null-terminated UTF-16 format name.
    let fmt = unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) };
    if fmt == 0 {
        Err(last_win32_error("RegisterClipboardFormatW"))
    } else {
        Ok(fmt)
    }
}

fn set_clipboard_bytes(format: u32, data: &[u8]) -> Win32Result<()> {
    let owned = OwnedHGlobal::alloc_moveable_bytes(data)?;
    let raw = owned.into_raw();
    // SAFETY: `raw` is a valid unlocked GMEM_MOVEABLE handle; if `SetClipboardData` succeeds,
    // Windows owns it. On failure we reclaim and free it.
    match unsafe { SetClipboardData(format, Some(raw)) } {
        Ok(_) => Ok(()),
        Err(e) => {
            // SAFETY: `SetClipboardData` failed, so ownership remains ours to free.
            unsafe {
                let _ = windows::Win32::Foundation::GlobalFree(Some(
                    windows::Win32::Foundation::HGLOBAL(raw.0),
                ));
            }
            Err(Win32Error::Win32 {
                op: "SetClipboardData",
                detail: e.message(),
            })
        }
    }
}
