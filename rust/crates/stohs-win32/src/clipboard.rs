//! Win32 clipboard image/text/file placement and reading (`WindowsClipboard.cs` parity).

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use stohs_core::config::PngBitDepth;
use stohs_core::image_io::{MAX_IMAGE_BYTES, RgbaImage, decode_dib, decode_png, encode_png};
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
const CF_DIBV5: u32 = 17;
const CF_HDROP: u32 = 15;
const OPEN_RETRY_COUNT: u32 = 10;
const OPEN_RETRY_DELAY_MS: u64 = 50;

pub fn clipboard_sequence_number() -> u32 {
    // SAFETY: Pure thread-safe Win32 query.
    unsafe { GetClipboardSequenceNumber() }
}

pub fn has_clipboard_image() -> bool {
    let png = register_format("PNG").ok();
    let mime = register_format("image/png").ok();
    [png, mime, Some(CF_DIBV5), Some(CF_DIB)]
        .into_iter()
        .flatten()
        .any(|format| {
            // SAFETY: Pure read-only format availability query.
            unsafe { IsClipboardFormatAvailable(format).is_ok() }
        })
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
    if include_png || (!fill_white_background && image.has_transparency()) {
        let png = encode_png(image, PngBitDepth::Bit32, 1)?;
        return put_clipboard_data(owner, &[(CF_DIB, &dib), (register_format("PNG")?, &png)]);
    }
    put_clipboard_data(owner, &[(CF_DIB, &dib)])
}

pub fn set_clipboard_text(owner: HWND, text: &str) -> Win32Result<()> {
    let wide = to_wide(text);
    put_clipboard_data(owner, &[(CF_UNICODETEXT, wide_as_le_bytes(&wide))])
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

    put_clipboard_data(owner, &[(CF_HDROP, &payload)])
}

/// Read registered PNG first, then the Windows bitmap formats.
pub fn read_clipboard_image(owner: HWND) -> Win32Result<Option<RgbaImage>> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    let mut sequence = None;
    let mut failure = None;
    for (format, png) in [
        (register_format("PNG")?, true),
        (register_format("image/png")?, true),
        (CF_DIBV5, false),
        (CF_DIB, false),
    ] {
        let bytes = {
            let _guard = open_clipboard_with_retry(owner)?;
            if sequence.is_some_and(|prior| prior != clipboard_sequence_number()) {
                return Err(Win32Error::ClipboardChanged);
            }
            // SAFETY: Pure read-only format query while holding the clipboard.
            let available = unsafe { IsClipboardFormatAvailable(format).is_ok() };
            let data = available.then(|| copy_clipboard_bytes(format));
            sequence = Some(clipboard_sequence_number());
            data
        };
        let Some(bytes) = bytes else { continue };
        match bytes.and_then(|bytes| {
            if png {
                decode_png(&bytes)
            } else {
                decode_dib(&bytes)
            }
            .map_err(Win32Error::from)
        }) {
            Ok(image) => return Ok(Some(image)),
            Err(err) => failure = Some(err),
        }
    }
    failure.map_or(Ok(None), Err)
}

fn copy_clipboard_bytes(format: u32) -> Win32Result<Vec<u8>> {
    // SAFETY: The caller owns the clipboard guard and confirmed format availability.
    let handle = unsafe { GetClipboardData(format) }.map_err(|e| Win32Error::Win32 {
        op: "GetClipboardData",
        detail: e.message(),
    })?;
    let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
    // SAFETY: The clipboard-owned global handle remains valid for the open clipboard.
    let size = unsafe { GlobalSize(hglobal) };
    if size == 0 || size > MAX_IMAGE_BYTES {
        return Err(Win32Error::CaptureFailed(
            "Unexpected clipboard image byte count".into(),
        ));
    }
    // SAFETY: Lock the clipboard-owned global allocation for the following read.
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        return Err(last_win32_error("GlobalLock"));
    }
    // SAFETY: The locked pointer gives access to size bytes until the matching unlock.
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) }.to_vec();
    // SAFETY: Matching the successful GlobalLock above.
    unsafe {
        let _ = GlobalUnlock(hglobal);
    }
    Ok(bytes)
}

fn put_clipboard_data(owner: HWND, formats: &[(u32, &[u8])]) -> Win32Result<()> {
    if owner.0.is_null() {
        return Err(Win32Error::NullClipboardOwner);
    }
    let payloads = formats
        .iter()
        .map(|&(format, bytes)| Ok((format, OwnedHGlobal::alloc_moveable_bytes(bytes)?)))
        .collect::<Win32Result<Vec<_>>>()?;
    let _guard = open_clipboard_with_retry(owner)?;
    // SAFETY: Clipboard is exclusively opened on the current thread.
    unsafe { EmptyClipboard() }.map_err(|e| Win32Error::Win32 {
        op: "EmptyClipboard",
        detail: e.message(),
    })?;
    for (format, payload) in payloads {
        set_clipboard_global(format, payload)?;
    }
    Ok(())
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

fn set_clipboard_global(format: u32, owned: OwnedHGlobal) -> Win32Result<()> {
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
