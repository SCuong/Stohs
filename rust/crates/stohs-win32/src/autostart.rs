//! Windows Run-at-Startup integration (`HKCU\...\Run` + legacy `Startup\Stohs.lnk` cleanup).

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

use crate::single_instance::{to_wide, wide_as_le_bytes};
use crate::{Win32Error, Win32Result};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Stohs";

struct OwnedRegKey(HKEY);

impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Valid HKEY opened by `RegOpenKeyExW` or `RegCreateKeyExW`.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// Check whether Stohs autostart is enabled via HKCU Run key or legacy Startup shortcut.
pub fn is_autostart_enabled() -> bool {
    if has_run_key_entry() {
        return true;
    }
    legacy_startup_link().is_some_and(|p| p.exists())
}

/// Enable or disable running Stohs silently at Windows user login.
pub fn set_autostart(enabled: bool, exe_path: &Path) -> Win32Result<()> {
    let subkey_wide = to_wide(RUN_SUBKEY);
    let value_wide = to_wide(VALUE_NAME);

    if enabled {
        let mut hkey = HKEY::default();
        // SAFETY: Opens/creates HKCU Run key for current user (no elevation required).
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_wide.as_ptr()),
                Some(0),
                None,
                Default::default(),
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if status.is_err() {
            return Err(Win32Error::Win32 {
                op: "RegCreateKeyExW",
                detail: status.to_hresult().message(),
            });
        }
        let _guard = OwnedRegKey(hkey);

        let disp = exe_path.display().to_string();
        if disp.is_empty() || disp.contains('"') || disp.contains('\0') {
            return Err(Win32Error::Win32 {
                op: "SetAutostart",
                detail: "invalid executable path characters".into(),
            });
        }
        let cmd = format!("\"{disp}\" -silent");
        let cmd_wide = to_wide(&cmd);
        let bytes = wide_as_le_bytes(&cmd_wide);
        // SAFETY: Writes REG_SZ value `"Stohs"` into opened HKCU Run key.
        let set_res = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(value_wide.as_ptr()),
                Some(0),
                REG_SZ,
                Some(bytes),
            )
        };
        if set_res.is_err() {
            return Err(Win32Error::Win32 {
                op: "RegSetValueExW",
                detail: set_res.to_hresult().message(),
            });
        }
        if let Some(lnk) = legacy_startup_link()
            && lnk.exists()
        {
            let _ = std::fs::remove_file(lnk);
        }
    } else {
        let mut hkey = HKEY::default();
        // SAFETY: Opens HKCU Run key to delete `"Stohs"` if present.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_wide.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status.is_ok() {
            let _guard = OwnedRegKey(hkey);
            // SAFETY: Deletes `"Stohs"` entry; missing value is non-fatal.
            let del = unsafe { RegDeleteValueW(hkey, PCWSTR(value_wide.as_ptr())) };
            if del.is_err() && del != ERROR_FILE_NOT_FOUND {
                return Err(Win32Error::Win32 {
                    op: "RegDeleteValueW",
                    detail: del.to_hresult().message(),
                });
            }
        }
        if let Some(lnk) = legacy_startup_link()
            && lnk.exists()
        {
            let _ = std::fs::remove_file(lnk);
        }
    }

    Ok(())
}

fn has_run_key_entry() -> bool {
    let subkey_wide = to_wide(RUN_SUBKEY);
    let value_wide = to_wide(VALUE_NAME);
    let mut hkey = HKEY::default();
    // SAFETY: Read-only query on HKCU Run key.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_wide.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if status.is_err() {
        return false;
    }
    let _guard = OwnedRegKey(hkey);
    // SAFETY: Checks existence of `"Stohs"` Run value without buffer copy.
    unsafe { RegQueryValueExW(hkey, PCWSTR(value_wide.as_ptr()), None, None, None, None) }.is_ok()
}

fn legacy_startup_link() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup")
            .join("Stohs.lnk"),
    )
}
