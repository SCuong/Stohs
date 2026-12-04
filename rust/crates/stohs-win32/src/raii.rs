//! RAII ownership wrappers for Win32 handles, GDI objects, atoms, clipboard locks, and COM.

use std::ptr::NonNull;

use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, HDC, HGDIOBJ, ReleaseDC};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::DataExchange::CloseClipboard;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

use crate::{Win32Error, Win32Result};

pub fn last_win32_error(op: &'static str) -> Win32Error {
    Win32Error::Win32 {
        op,
        detail: windows::core::Error::from_thread().message(),
    }
}

/// Owned Win32 kernel `HANDLE` closed via `CloseHandle` on drop.
#[derive(Debug)]
pub struct OwnedHandle(pub HANDLE);

impl OwnedHandle {
    pub fn new(handle: HANDLE) -> Option<Self> {
        if handle.is_invalid() || handle.0.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `self.0` is a valid non-null kernel handle owned exclusively by this wrapper.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Owned `GetDC` / `GetWindowDC` handle released via `ReleaseDC` on drop.
#[derive(Debug)]
pub struct OwnedWindowDc {
    pub hwnd: HWND,
    pub hdc: HDC,
}

impl OwnedWindowDc {
    pub fn new(hwnd: HWND, hdc: HDC) -> Option<Self> {
        if hdc.is_invalid() {
            None
        } else {
            Some(Self { hwnd, hdc })
        }
    }
}

impl Drop for OwnedWindowDc {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            // SAFETY: `self.hdc` was acquired from `GetDC`/`GetWindowDC` for `self.hwnd`.
            unsafe {
                let _ = ReleaseDC(Some(self.hwnd), self.hdc);
            }
        }
    }
}

/// Owned memory DC created via `CreateCompatibleDC`, deleted via `DeleteDC` on drop.
#[derive(Debug)]
pub struct OwnedCompatibleDc(pub HDC);

impl OwnedCompatibleDc {
    pub fn new(hdc: HDC) -> Option<Self> {
        if hdc.is_invalid() {
            None
        } else {
            Some(Self(hdc))
        }
    }
}

impl Drop for OwnedCompatibleDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was created via `CreateCompatibleDC` and is not selected into anything.
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

/// Owned GDI object (`HBITMAP`, `HBRUSH`, `HPEN`, etc.) freed via `DeleteObject`.
#[derive(Debug)]
pub struct OwnedGdiObject(pub HGDIOBJ);

impl OwnedGdiObject {
    pub fn new(obj: HGDIOBJ) -> Option<Self> {
        if obj.is_invalid() {
            None
        } else {
            Some(Self(obj))
        }
    }
}

impl Drop for OwnedGdiObject {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is an owned GDI object no longer selected in any DC.
            unsafe {
                let _ = DeleteObject(self.0);
            }
        }
    }
}

/// Owned Win32 `HICON` freed via `DestroyIcon`.
#[derive(Debug)]
pub struct OwnedIcon(pub HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is an owned icon handle created by this process.
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}

/// RAII guard for an open Win32 clipboard lock (`CloseClipboard` on drop).
pub struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: Constructed only immediately after `OpenClipboard` returned true on this thread.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// RAII guard for `HGLOBAL` prior to `SetClipboardData` handoff.
pub struct OwnedHGlobal(Option<HGLOBAL>);

impl OwnedHGlobal {
    pub fn alloc_moveable_bytes(bytes: &[u8]) -> Win32Result<Self> {
        use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
        // SAFETY: Allocating `bytes.len().max(1)` moveable global bytes; error checked immediately.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }.map_err(|e| {
            Win32Error::Win32 {
                op: "GlobalAlloc",
                detail: e.message(),
            }
        })?;
        let mut owned = Self(Some(handle));
        if !bytes.is_empty() {
            let ptr = owned.lock()?;
            // SAFETY: `ptr` points to `bytes.len()` writable bytes locked by `GlobalLock`.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.as_ptr(), bytes.len());
                let _ = GlobalUnlock(handle);
            }
        }
        Ok(owned)
    }

    fn lock(&mut self) -> Win32Result<NonNull<u8>> {
        let h = self.0.ok_or_else(|| last_win32_error("GlobalLock"))?;
        // SAFETY: `h` is a valid moveable HGLOBAL allocated by `GlobalAlloc`.
        let ptr = unsafe { GlobalLock(h) };
        NonNull::new(ptr.cast::<u8>()).ok_or_else(|| last_win32_error("GlobalLock"))
    }

    /// Disarm drop once ownership has transferred to Windows via `SetClipboardData`.
    pub fn into_raw(mut self) -> HANDLE {
        let h = self.0.take().unwrap_or_default();
        HANDLE(h.0)
    }
}

impl Drop for OwnedHGlobal {
    fn drop(&mut self) {
        if let Some(h) = self.0.take()
            && !h.is_invalid()
        {
            // SAFETY: `h` was never handed off to `SetClipboardData`, so this process still owns it.
            unsafe {
                let _ = GlobalFree(Some(h));
            }
        }
    }
}

/// Balances COM initialization on the calling thread.
pub struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    pub fn sta() -> Self {
        // SAFETY: Standard per-thread STA COM initialization; balances with `CoUninitialize`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            initialized: hr.is_ok(),
        }
    }

    pub fn mta() -> windows::core::Result<Self> {
        // SAFETY: The guard balances successful initialization on this worker thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self { initialized: true })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: Balances the matching `CoInitializeEx` call on the same thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}
