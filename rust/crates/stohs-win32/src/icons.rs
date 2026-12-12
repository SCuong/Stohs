//! Multi-resolution Windows `.ico` resource embedding, directory parsing, and native `HICON` loading.

/// Embedded multi-resolution black brand icon (`16..256` px PNG entries).
pub const STOHS_COLOR_ICO: &[u8] = include_bytes!("../../../assets/icons/stohs.ico");

/// Embedded multi-resolution monochrome white tray icon (`16..256` px PNG entries).
pub const STOHS_WHITE_ICO: &[u8] = include_bytes!("../../../assets/icons/stohs-white.ico");

/// Select the best-matching image slice (`PNG` or `BMP` DIB) from a `.ico` file buffer
/// for a target pixel width/height (`target_px`).
pub fn select_ico_entry(ico_bytes: &[u8], target_px: i32) -> Option<&[u8]> {
    if ico_bytes.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico_bytes[0], ico_bytes[1]]);
    let ico_type = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return None;
    }
    let dir_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if ico_bytes.len() < dir_end {
        return None;
    }

    let desired = target_px.clamp(16, 256);
    let mut best_exact: Option<&[u8]> = None;
    let mut best_larger: Option<(i32, &[u8])> = None;
    let mut best_smaller: Option<(i32, &[u8])> = None;

    for i in 0..count {
        let base = 6 + i * 16;
        let w_raw = ico_bytes[base];
        let width = if w_raw == 0 { 256 } else { i32::from(w_raw) };
        let bytes_in_res = u32::from_le_bytes([
            ico_bytes[base + 8],
            ico_bytes[base + 9],
            ico_bytes[base + 10],
            ico_bytes[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            ico_bytes[base + 12],
            ico_bytes[base + 13],
            ico_bytes[base + 14],
            ico_bytes[base + 15],
        ]) as usize;

        let end = offset.checked_add(bytes_in_res)?;
        let Some(slice) = ico_bytes.get(offset..end) else {
            continue;
        };

        if width == desired {
            best_exact = Some(slice);
            break;
        } else if width > desired {
            if best_larger.is_none_or(|(bw, _)| width < bw) {
                best_larger = Some((width, slice));
            }
        } else if best_smaller.is_none_or(|(bw, _)| width > bw) {
            best_smaller = Some((width, slice));
        }
    }

    best_exact
        .or_else(|| best_larger.map(|(_, s)| s))
        .or_else(|| best_smaller.map(|(_, s)| s))
}

/// List all `(width_px, payload_bytes)` entries inside a `.ico` buffer.
pub fn parse_ico_widths(ico_bytes: &[u8]) -> Option<Vec<(u32, usize)>> {
    if ico_bytes.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico_bytes[0], ico_bytes[1]]);
    let ico_type = u16::from_le_bytes([ico_bytes[2], ico_bytes[3]]);
    let count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 {
        return None;
    }
    let dir_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if ico_bytes.len() < dir_end {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let w = if ico_bytes[base] == 0 {
            256
        } else {
            u32::from(ico_bytes[base])
        };
        let sz = u32::from_le_bytes([
            ico_bytes[base + 8],
            ico_bytes[base + 9],
            ico_bytes[base + 10],
            ico_bytes[base + 11],
        ]) as usize;
        let off = u32::from_le_bytes([
            ico_bytes[base + 12],
            ico_bytes[base + 13],
            ico_bytes[base + 14],
            ico_bytes[base + 15],
        ]) as usize;
        let end = off.checked_add(sz)?;
        if end > ico_bytes.len() {
            return None;
        }
        out.push((w, sz));
    }
    Some(out)
}

/// Windows can use different themes for the shell and application windows.
#[cfg(windows)]
pub(crate) fn dark_shell() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    let mut light = 1_u32;
    let mut size = std::mem::size_of_val(&light) as u32;
    // SAFETY: Both names are terminated and the buffer is one writable DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && light == 0
}

#[cfg(windows)]
pub fn load_app_icon(size_px: i32, white_variant: bool) -> Option<crate::raii::OwnedIcon> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, LR_DEFAULTCOLOR};

    let ico = if white_variant {
        STOHS_WHITE_ICO
    } else {
        STOHS_COLOR_ICO
    };
    let desired = size_px.clamp(16, 256);
    let entry = select_ico_entry(ico, desired)?;

    // SAFETY: `entry` is a valid PNG/DIB icon image slice from the static `.ico` asset;
    // returned `HICON` is owned by `OwnedIcon` (`DestroyIcon` on Drop).
    let hicon = unsafe {
        CreateIconFromResourceEx(entry, true, 0x0003_0000, desired, desired, LR_DEFAULTCOLOR)
    }
    .ok()?;
    Some(crate::raii::OwnedIcon(hicon))
}
