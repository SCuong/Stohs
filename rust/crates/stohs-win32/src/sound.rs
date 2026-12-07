//! Native Win32 audio feedback (`PlaySoundW` for WAV files, `MessageBeep` fallback).

use std::path::Path;

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::MB_OK;
use windows::core::PCWSTR;

use crate::single_instance::to_wide;
use crate::{Win32Error, Win32Result};

/// Play a `.wav` file asynchronously without blocking the UI thread.
pub fn play_wav_file(path: &Path) -> Win32Result<()> {
    if !path.is_file() {
        return Err(Win32Error::Win32 {
            op: "PlaySoundW",
            detail: format!("audio file does not exist: {}", path.display()),
        });
    }
    let wide = to_wide(&path.to_string_lossy());
    // SAFETY: Null-terminated UTF-16 path with `SND_FILENAME | SND_ASYNC | SND_NODEFAULT`.
    let ok = unsafe {
        PlaySoundW(
            PCWSTR(wide.as_ptr()),
            None,
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        )
    };
    if ok.as_bool() {
        Ok(())
    } else {
        Err(Win32Error::Win32 {
            op: "PlaySoundW",
            detail: format!("failed to play {}", path.display()),
        })
    }
}

/// Play capture/task sound effect when enabled, using `custom_wav` if present or `MessageBeep`.
pub fn play_capture_sound(enabled: bool, custom_wav: Option<&Path>) {
    if !enabled {
        return;
    }
    if let Some(path) = custom_wav
        && path.is_file()
        && play_wav_file(path).is_ok()
    {
        return;
    }
    // SAFETY: Standard Win32 non-blocking sound cue fallback.
    unsafe {
        let _ = MessageBeep(MB_OK);
    }
}
