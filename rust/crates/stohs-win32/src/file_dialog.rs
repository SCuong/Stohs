//! Native filesystem dialogs for capture and the editor.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use stohs_core::config::SupportedLanguage;
use stohs_core::i18n::translate;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    Common::COMDLG_FILTERSPEC, FILEOPENDIALOGOPTIONS, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_STRICTFILETYPES,
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, PCWSTR, w};

use crate::raii::ComGuard;
use crate::single_instance::to_wide;
use crate::{Win32Error, Win32Result};

pub fn choose_open_image(owner: HWND, language: SupportedLanguage) -> Win32Result<Option<PathBuf>> {
    choose_editor_file(owner, false, language)
}

pub fn choose_open_photo(owner: HWND, language: SupportedLanguage) -> Win32Result<Option<PathBuf>> {
    choose_editor_file(owner, true, language)
}

fn choose_editor_file(
    owner: HWND,
    photo: bool,
    language: SupportedLanguage,
) -> Win32Result<Option<PathBuf>> {
    let _com = ComGuard::sta();
    let filter_name = to_wide(if photo {
        translate(
            language,
            "StohsUi_PhotoFileFilter",
            "Images and Photo Editor projects",
        )
    } else {
        translate(language, "StohsUi_ImageFileFilter", "Images")
    });
    let title = to_wide(translate(language, "StohsUi_OpenImageDialog", "Open image"));
    let filters = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(filter_name.as_ptr()),
        pszSpec: if photo {
            w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.sxpe")
        } else {
            w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp")
        },
    }];
    // SAFETY: This modal runs in the caller's GUI STA, with NUL-terminated UTF-16 strings valid through the call.
    let selected = unsafe {
        (|| -> windows::core::Result<Option<PathBuf>> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()?
                    | FOS_FORCEFILESYSTEM
                    | FOS_FILEMUSTEXIST
                    | FOS_PATHMUSTEXIST
                    | FOS_DONTADDTORECENT,
            )?;
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            dialog.SetFileTypes(&filters)?;
            show_file_dialog(&dialog, owner)
        })()
    };
    selected.map_err(|err| Win32Error::Win32 {
        op: "Open image dialog",
        detail: err.message(),
    })
}

pub fn choose_save_path(
    owner: HWND,
    suggested: &Path,
    extensions: &[&str],
    language: SupportedLanguage,
) -> Win32Result<Option<PathBuf>> {
    let _com = ComGuard::sta();
    let title = to_wide(translate(language, "StohsUi_SaveImageDialog", "Save image"));
    let patterns: Vec<_> = extensions
        .iter()
        .map(|ext| to_wide(&format!("*.{ext}")))
        .collect();
    let names: Vec<_> = extensions
        .iter()
        .map(|ext| to_wide(&ext.to_ascii_uppercase()))
        .collect();
    let filters: Vec<_> = names
        .iter()
        .zip(&patterns)
        .map(|(name, pattern)| COMDLG_FILTERSPEC {
            pszName: PCWSTR(name.as_ptr()),
            pszSpec: PCWSTR(pattern.as_ptr()),
        })
        .collect();
    let file_name: Vec<_> = suggested
        .file_name()
        .unwrap_or_default()
        .encode_wide()
        .chain([0])
        .collect();
    // SAFETY: The COM adapter stays on the STA GUI thread. All strings are NUL-terminated and
    // stay live for each call. Shell allocates the selected path with the COM task allocator.
    let selected = unsafe {
        (|| -> windows::core::Result<Option<PathBuf>> {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            let flags = dialog.GetOptions()?.0
                | FOS_FORCEFILESYSTEM.0
                | FOS_PATHMUSTEXIST.0
                | FOS_DONTADDTORECENT.0
                | FOS_STRICTFILETYPES.0;
            dialog.SetOptions(FILEOPENDIALOGOPTIONS(flags & !FOS_OVERWRITEPROMPT.0))?;
            if let Some(extension) = extensions.first() {
                let extension = to_wide(extension);
                dialog.SetFileTypes(&filters)?;
                dialog.SetDefaultExtension(PCWSTR(extension.as_ptr()))?;
            }
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            dialog.SetFileName(PCWSTR(file_name.as_ptr()))?;
            if let Some(folder) = suggested.ancestors().skip(1).find(|path| path.is_dir()) {
                let wide: Vec<_> = folder.as_os_str().encode_wide().chain([0]).collect();
                if let Ok(item) =
                    SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None)
                {
                    dialog.SetFolder(&item)?;
                }
            }
            show_file_dialog(&dialog, owner)
        })()
    };
    selected.map_err(|err| Win32Error::Win32 {
        op: "Save file dialog",
        detail: err.message(),
    })
}

fn show_file_dialog(dialog: &IFileDialog, owner: HWND) -> windows::core::Result<Option<PathBuf>> {
    // SAFETY: Caller created the dialog in this STA. The shell owns its NUL-terminated result
    // until the string is copied and freed with the COM allocator.
    unsafe {
        match dialog.Show(Some(owner)) {
            Err(err) if err.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(None),
            other => other?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(result))
    }
}
