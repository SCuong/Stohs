//! Win32 global hotkey registration (`RegisterHotKey` + `GlobalAddAtomW`), repeat-limiter,
//! fullscreen suppression, and removed-job filtering (`HotkeyManager.cs` parity).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use stohs_core::config::{HotkeySettings, HotkeyStatus, HotkeyType, InputKey};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::{GlobalAddAtomW, GlobalDeleteAtom};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::core::PCWSTR;

use crate::dpi::is_foreground_fullscreen;
use crate::single_instance::to_wide;

struct RegisteredEntry {
    atom_id: i32,
    settings_index: usize,
}

/// Manages Win32 global hotkeys bound to a hidden top-level host `HWND`.
pub struct HotkeyHost {
    hwnd: HWND,
    registered: HashMap<i32, RegisteredEntry>,
    last_trigger: Instant,
}

impl HotkeyHost {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            registered: HashMap::new(),
            last_trigger: Instant::now() - Duration::from_secs(10),
        }
    }

    pub fn unregister_all(&mut self) {
        for (_, entry) in self.registered.drain() {
            // SAFETY: `entry.atom_id` was registered on `self.hwnd` via `RegisterHotKey` + `GlobalAddAtomW`.
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), entry.atom_id);
                let _ = GlobalDeleteAtom(entry.atom_id as u16);
            }
        }
    }

    pub fn registered_index(&self, wparam_id: usize) -> Option<usize> {
        self.registered
            .get(&(wparam_id as i32))
            .map(|entry| entry.settings_index)
    }

    /// Register all allowed hotkeys, updating each item's `hotkey_info.status` and enforcing
    /// `HotkeyTypeHelper` filtering (removed/upload jobs are never registered).
    pub fn register_all(
        &mut self,
        hotkeys: &mut [HotkeySettings],
        global_disabled: bool,
    ) -> Vec<(usize, bool)> {
        self.unregister_all();
        let mut results = Vec::new();

        for (idx, hk) in hotkeys.iter_mut().enumerate() {
            if hk.task_settings.job.is_hidden() {
                hk.hotkey_info.status = HotkeyStatus::NotConfigured;
                continue;
            }
            if global_disabled && hk.task_settings.job != HotkeyType::DisableHotkeys {
                hk.hotkey_info.status = HotkeyStatus::NotConfigured;
                continue;
            }
            if !hk.hotkey_info.is_valid_hotkey() {
                hk.hotkey_info.status = HotkeyStatus::NotConfigured;
                continue;
            }

            let atom_label = format!(
                "Stohs_HK_{idx}_{}",
                hk.hotkey_info.hotkey.to_winforms_bits()
            );
            let wide = to_wide(&atom_label);
            // SAFETY: Null-terminated atom name; deleted in `unregister_all` or on registration failure.
            let atom = unsafe { GlobalAddAtomW(PCWSTR(wide.as_ptr())) };
            if atom == 0 {
                hk.hotkey_info.status = HotkeyStatus::Failed;
                results.push((idx, false));
                continue;
            }
            let atom_id = i32::from(atom);
            let mods = to_win32_modifiers(hk.hotkey_info.hotkey, hk.hotkey_info.win);
            let vk = u32::from(hk.hotkey_info.hotkey.vk);

            // SAFETY: `self.hwnd` is owned by our message thread; `atom_id` is unique from `GlobalAddAtomW`.
            let ok = unsafe { RegisterHotKey(Some(self.hwnd), atom_id, mods, vk) }.is_ok();
            if ok {
                hk.hotkey_info.status = HotkeyStatus::Registered;
                self.registered.insert(
                    atom_id,
                    RegisteredEntry {
                        atom_id,
                        settings_index: idx,
                    },
                );
                results.push((idx, true));
            } else {
                // SAFETY: Registration failed, so clean up atom immediately.
                unsafe {
                    let _ = GlobalDeleteAtom(atom);
                }
                hk.hotkey_info.status = HotkeyStatus::Failed;
                results.push((idx, false));
            }
        }

        results
    }

    /// Handle `WM_HOTKEY` (`wparam` = atom_id), enforcing repeat limit (`>= 200 ms`) and
    /// `DisableHotkeysOnFullscreen`. Returns matching index into `hotkeys`.
    pub fn on_wm_hotkey(
        &mut self,
        wparam_id: usize,
        repeat_limit_ms: u32,
        disable_on_fullscreen: bool,
    ) -> Option<usize> {
        let entry = self.registered.get(&(wparam_id as i32))?;
        let min_gap = Duration::from_millis(u64::from(repeat_limit_ms.max(200)));
        if self.last_trigger.elapsed() < min_gap {
            return None;
        }
        if disable_on_fullscreen && is_foreground_fullscreen() {
            return None;
        }
        self.last_trigger = Instant::now();
        Some(entry.settings_index)
    }
}

impl Drop for HotkeyHost {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

fn to_win32_modifiers(key: InputKey, win: bool) -> HOT_KEY_MODIFIERS {
    let mut mods = MOD_NOREPEAT;
    if key.ctrl {
        mods |= MOD_CONTROL;
    }
    if key.shift {
        mods |= MOD_SHIFT;
    }
    if key.alt {
        mods |= MOD_ALT;
    }
    if win {
        mods |= MOD_WIN;
    }
    mods
}
