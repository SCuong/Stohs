//! Win32 `Shell_NotifyIconW` tray icon with `TaskbarCreated` auto-recovery and native popup menu.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPV5HEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics,
    HMENU, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED,
    RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TrackPopupMenuEx, WM_APP, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_RBUTTONUP,
};
use windows::core::PCWSTR;

use crate::raii::{OwnedGdiObject, OwnedIcon};
use crate::single_instance::to_wide;

pub const TRAY_CALLBACK_MSG: u32 = WM_APP + 107;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayClick {
    LeftSingle,
    LeftDouble,
    Right,
    Middle,
}

/// Declarative menu item for native Win32 `TrackPopupMenuEx`.
#[derive(Debug, Clone)]
pub enum NativeMenuItem {
    Command {
        id: u32,
        label: String,
        checked: bool,
    },
    Submenu {
        label: String,
        children: Vec<NativeMenuItem>,
    },
    Separator,
}

/// Manages the Windows notification area icon for Stohs.
pub struct TrayIcon {
    hwnd: HWND,
    taskbar_created_msg: u32,
    icon: Option<OwnedIcon>,
    tooltip: String,
    visible: bool,
    added: bool,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, tooltip: &str) -> Self {
        let msg_name = to_wide("TaskbarCreated");
        // SAFETY: Registers standard Explorer restart notification message.
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(PCWSTR(msg_name.as_ptr())) };
        let icon = create_stohs_tray_icon(false);
        Self {
            hwnd,
            taskbar_created_msg,
            icon,
            tooltip: tooltip.chars().take(63).collect(),
            visible: false,
            added: false,
        }
    }

    pub fn taskbar_created_msg(&self) -> u32 {
        self.taskbar_created_msg
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.sync();
        }
    }

    pub fn set_white_icon(&mut self, white: bool) {
        self.icon = create_stohs_tray_icon(white);
        self.sync();
    }

    pub fn on_taskbar_created(&mut self) {
        self.added = false;
        self.sync();
    }

    pub fn parse_callback(&self, msg: u32, lparam: isize) -> Option<TrayClick> {
        if msg != TRAY_CALLBACK_MSG {
            return None;
        }
        match lparam as u32 {
            WM_LBUTTONUP => Some(TrayClick::LeftSingle),
            WM_LBUTTONDBLCLK => Some(TrayClick::LeftDouble),
            WM_RBUTTONUP => Some(TrayClick::Right),
            WM_MBUTTONUP => Some(TrayClick::Middle),
            _ => None,
        }
    }

    /// Show a native Win32 context menu at the cursor and return the selected command ID (if any).
    pub fn show_popup_menu(&self, items: &[NativeMenuItem]) -> Option<u32> {
        // SAFETY: `CreatePopupMenu` creates an owned menu destroyed by `DestroyMenu` below.
        let hmenu = unsafe { CreatePopupMenu() }.ok()?;
        let mut child_menus = Vec::new();
        populate_menu(hmenu, items, &mut child_menus);

        let mut pt = POINT::default();
        // SAFETY: Reads cursor coordinates and foregrounds owner before `TrackPopupMenuEx`.
        unsafe {
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
        }
        // SAFETY: Synchronous modal popup menu returning selected command ID (`TPM_RETURNCMD`).
        let cmd = unsafe {
            TrackPopupMenuEx(
                hmenu,
                (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD).0,
                pt.x,
                pt.y,
                self.hwnd,
                None,
            )
        };

        // SAFETY: Destroys `hmenu` and recursively destroys attached submenus.
        unsafe {
            let _ = DestroyMenu(hmenu);
        }
        if cmd.0 > 0 { Some(cmd.0 as u32) } else { None }
    }

    fn sync(&mut self) {
        if !self.visible && !self.added {
            return;
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK_MSG,
            hIcon: self.icon.as_ref().map(|i| i.0).unwrap_or_default(),
            ..Default::default()
        };
        let tip_wide: Vec<u16> = self.tooltip.encode_utf16().take(127).collect();
        let copy_len = tip_wide.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&tip_wide[..copy_len]);

        if !self.visible {
            // SAFETY: Removes tray icon previously added by this process.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        } else {
            let op = if self.added { NIM_MODIFY } else { NIM_ADD };
            // SAFETY: Adds or updates tray icon owned by `self.hwnd`.
            self.added = unsafe { Shell_NotifyIconW(op, &nid) }.as_bool();
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.visible = false;
        self.sync();
    }
}

fn populate_menu(hmenu: HMENU, items: &[NativeMenuItem], child_menus: &mut Vec<HMENU>) {
    for item in items {
        match item {
            NativeMenuItem::Separator => {
                // SAFETY: Appends separator to valid `hmenu`.
                unsafe {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
                }
            }
            NativeMenuItem::Command { id, label, checked } => {
                let wide = to_wide(label);
                let flags = MF_STRING | if *checked { MF_CHECKED } else { MF_UNCHECKED };
                // SAFETY: Appends string menu item with null-terminated UTF-16 label.
                unsafe {
                    let _ = AppendMenuW(hmenu, flags, *id as usize, PCWSTR(wide.as_ptr()));
                }
            }
            NativeMenuItem::Submenu { label, children } => {
                // SAFETY: Creates a popup submenu attached immediately to `hmenu` via `MF_POPUP`.
                if let Ok(sub) = unsafe { CreatePopupMenu() } {
                    populate_menu(sub, children, child_menus);
                    child_menus.push(sub);
                    let wide = to_wide(label);
                    // SAFETY: Attaches `sub` to `hmenu` (parent `DestroyMenu` frees submenus).
                    unsafe {
                        let _ = AppendMenuW(hmenu, MF_POPUP, sub.0 as usize, PCWSTR(wide.as_ptr()));
                    }
                }
            }
        }
    }
}

/// Synthesize a crisp `SM_CXSMICON`-sized Stohs icon (camera/crosshair glyph) in native RGBA DIB
/// with zero external `.ico` parsing dependencies.
fn create_stohs_tray_icon(white_variant: bool) -> Option<OwnedIcon> {
    // SAFETY: Read-only metric query.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let mut ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let header = BITMAPV5HEADER {
        bV5Size: std::mem::size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: size,
        bV5Height: -size,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_RGB,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        ..Default::default()
    };
    let bmi = windows::Win32::Graphics::Gdi::BITMAPINFO {
        bmiHeader: windows::Win32::Graphics::Gdi::BITMAPINFOHEADER {
            biSize: header.bV5Size,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: Creates 32bpp ARGB color DIB for `CreateIconIndirect`.
    let color_bmp: HBITMAP =
        unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut ptr, None, 0) }.ok()?;
    let _color_guard = OwnedGdiObject::new(color_bmp.into())?;
    if ptr.is_null() {
        return None;
    }

    let len = (size * size) as usize;
    // SAFETY: `ptr` points to `len` BGRA u32 pixels owned by `_color_guard`.
    let pixels = unsafe { std::slice::from_raw_parts_mut(ptr.cast::<u32>(), len) };
    let (bg, fg): (u32, u32) = if white_variant {
        (0xFF28_2828, 0xFFFF_FFFF)
    } else {
        (0xFF00_78D4, 0xFFFF_FFFF)
    };
    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5 - cx;
            let fy = y as f32 + 0.5 - cy;
            let r = (fx * fx + fy * fy).sqrt();
            let px = if r > s * 0.48 {
                0x0000_0000
            } else if (r - s * 0.24).abs() < 1.3
                || (fx.abs() < 1.0 && fy.abs() < s * 0.36)
                || (fy.abs() < 1.0 && fx.abs() < s * 0.36)
            {
                fg
            } else {
                bg
            };
            pixels[(y * size + x) as usize] = px;
        }
    }

    // SAFETY: Monochrome 1bpp mask bitmap (all 0 => alpha channel drives transparency).
    let mask_bmp = unsafe { windows::Win32::Graphics::Gdi::CreateBitmap(size, size, 1, 1, None) };
    let _mask_guard = OwnedGdiObject::new(mask_bmp.into());

    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    };
    // SAFETY: `ii` references valid color & mask bitmaps; returned `HICON` owned by `OwnedIcon`.
    let icon = unsafe { CreateIconIndirect(&ii) }.ok()?;
    let _ = DeleteObject;
    Some(OwnedIcon(icon))
}
