//! Win32 `Shell_NotifyIconW` tray icon with `TaskbarCreated` auto-recovery and native popup menu.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, HMENU, MF_CHECKED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, RegisterWindowMessageW, SM_CXSMICON,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenuEx, WM_APP,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MBUTTONUP, WM_RBUTTONUP,
};
use windows::core::PCWSTR;

use crate::icons::load_app_icon;
use crate::raii::OwnedIcon;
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

    pub fn on_taskbar_created(&mut self) -> bool {
        self.added = false;
        self.sync();
        self.added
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

/// Load the native multi-resolution Stohs brand icon (`stohs.ico` / `stohs-white.ico`)
/// at the system's small tray metric (`SM_CXSMICON`).
fn create_stohs_tray_icon(white_variant: bool) -> Option<OwnedIcon> {
    // SAFETY: Read-only OS metric query for taskbar small icon dimension.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    load_app_icon(size, white_variant || crate::icons::dark_shell())
}
