//! Windows startup settings. Another executable's registration is left intact.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HLOCAL, LocalFree};
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{
    CommandLineToArgvW, FOLDERID_Startup, IShellLinkW, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
    SLGP_RAWPATH, ShellLink,
};
use windows::core::{Interface, PCWSTR, w};

use crate::raii::ComStaGuard;
use crate::single_instance::{to_wide, wide_as_le_bytes};
use crate::{Win32Error, Win32Result};

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("Stohs");

struct OwnedRegKey(HKEY);

impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: This HKEY was opened or created on the current user hive.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutostartState {
    Disabled,
    ThisExecutable,
    OtherExecutable,
}

struct RunEntry {
    command: Vec<u16>,
    value_type: REG_VALUE_TYPE,
}

pub fn autostart_state(exe: &Path) -> Win32Result<AutostartState> {
    let run = read_run_entry()?;
    let link = startup_link()?;
    inspect(exe, run.as_ref(), link.as_deref())
}

pub fn set_autostart(enabled: bool, exe: &Path) -> Win32Result<()> {
    let run = read_run_entry()?;
    let link = startup_link()?;
    let state = inspect(exe, run.as_ref(), link.as_deref())?;
    match (enabled, state) {
        (_, AutostartState::OtherExecutable) => Err(startup_error(
            "Another Stohs executable already starts at sign-in. Its registration was kept.",
        )),
        (true, AutostartState::ThisExecutable) | (false, AutostartState::Disabled) => Ok(()),
        (true, AutostartState::Disabled) => {
            let path: Vec<_> = exe.as_os_str().encode_wide().collect();
            if !exe.is_absolute() || path.contains(&0) || path.contains(&u16::from(b'"')) {
                return Err(startup_error("The executable path is invalid."));
            }
            let mut command = vec![u16::from(b'"')];
            command.extend(path);
            command.extend(to_wide("\" -silent"));
            write_run_entry(&RunEntry {
                command,
                value_type: REG_SZ,
            })
        }
        (false, AutostartState::ThisExecutable) => {
            if run.is_some() {
                delete_run_entry()?;
            }
            if let Some(path) = link
                && let Err(err) = std::fs::remove_file(path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                if let Some(run) = run.as_ref()
                    && let Err(restore) = write_run_entry(run)
                {
                    return Err(startup_error(format!(
                        "Could not remove the Startup shortcut or restore the Run value. {err}. {restore}"
                    )));
                }
                return Err(startup_error(format!(
                    "Could not remove the Startup shortcut. {err}"
                )));
            }
            Ok(())
        }
    }
}

fn inspect(exe: &Path, run: Option<&RunEntry>, link: Option<&Path>) -> Win32Result<AutostartState> {
    if run.is_some_and(|entry| {
        command_target(&entry.command).is_none_or(|path| !same_path(&path, exe))
    }) {
        return Ok(AutostartState::OtherExecutable);
    }
    if let Some(link) = link
        && !same_path(&read_shortcut_target(link)?, exe)
    {
        return Ok(AutostartState::OtherExecutable);
    }
    Ok(if run.is_some() || link.is_some() {
        AutostartState::ThisExecutable
    } else {
        AutostartState::Disabled
    })
}

fn read_run_entry() -> Win32Result<Option<RunEntry>> {
    let mut command = vec![0_u16; 32768];
    let mut bytes = (command.len() * 2) as u32;
    let mut value_type = REG_VALUE_TYPE::default();
    // SAFETY: Registry names are NUL-terminated and buffer length is in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            VALUE_NAME,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            Some(&mut value_type),
            Some(command.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    if status.is_err() {
        return Err(startup_error(status.to_hresult().message()));
    }
    command.truncate(bytes as usize / 2);
    if command.last() != Some(&0) {
        return Err(startup_error(
            "The Run value is missing its string terminator.",
        ));
    }
    Ok(Some(RunEntry {
        command,
        value_type,
    }))
}

fn write_run_entry(entry: &RunEntry) -> Win32Result<()> {
    let mut key = HKEY::default();
    // SAFETY: Opens the current user's existing or new Run key for writing.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            None,
            Default::default(),
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };
    if status.is_err() {
        return Err(startup_error(status.to_hresult().message()));
    }
    let key = OwnedRegKey(key);
    let bytes = wide_as_le_bytes(&entry.command);
    // SAFETY: Key is owned by this function and the registry string buffer is live.
    let status = unsafe { RegSetValueExW(key.0, VALUE_NAME, None, entry.value_type, Some(bytes)) };
    if status.is_err() {
        return Err(startup_error(status.to_hresult().message()));
    }
    Ok(())
}

fn delete_run_entry() -> Win32Result<()> {
    let mut key = HKEY::default();
    // SAFETY: Opens this user's Run key for deletion of the confirmed entry.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            RUN_SUBKEY,
            Some(0),
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(());
    }
    if status.is_err() {
        return Err(startup_error(status.to_hresult().message()));
    }
    let key = OwnedRegKey(key);
    // SAFETY: Key and value name are valid for this query.
    let status = unsafe { RegDeleteValueW(key.0, VALUE_NAME) };
    if status.is_err() && status != ERROR_FILE_NOT_FOUND {
        return Err(startup_error(status.to_hresult().message()));
    }
    Ok(())
}

fn command_target(command: &[u16]) -> Option<PathBuf> {
    if command.first() == Some(&0) {
        return None;
    }
    let mut count = 0;
    // SAFETY: Run data was validated as a NUL-terminated string. Shell32 returns argv in LocalAlloc memory.
    unsafe {
        let argv = CommandLineToArgvW(PCWSTR(command.as_ptr()), &mut count);
        if argv.is_null() {
            return None;
        }
        let path = (count > 0).then(|| PathBuf::from(OsString::from_wide((*argv).as_wide())));
        let _ = LocalFree(Some(HLOCAL(argv.cast())));
        path
    }
}

fn same_path(first: &Path, second: &Path) -> bool {
    let first = normal_path_units(first);
    let second = normal_path_units(second);
    // SAFETY: CompareStringOrdinal reads only the two provided UTF-16 slices.
    unsafe { CompareStringOrdinal(&first, &second, true) == CSTR_EQUAL }
}

fn normal_path_units(path: &Path) -> Vec<u16> {
    let units = path.as_os_str().encode_wide().collect::<Vec<_>>();
    let extended = [92, 92, 63, 92];
    let extended_unc = [92, 92, 63, 92, 85, 78, 67, 92];
    if let Some(rest) = units.strip_prefix(&extended_unc) {
        [vec![92, 92], rest.to_vec()].concat()
    } else if let Some(rest) = units.strip_prefix(&extended) {
        rest.to_vec()
    } else {
        units
    }
}

fn startup_link() -> Win32Result<Option<PathBuf>> {
    // SAFETY: The shell allocates the known folder path via the COM task allocator.
    let folder = unsafe {
        let resolved = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DONT_VERIFY, None)
            .map_err(|err| startup_error(err.message()))?;
        let path = PathBuf::from(OsString::from_wide(resolved.as_wide()));
        CoTaskMemFree(Some(resolved.0.cast()));
        path
    };
    let path = folder.join("Stohs.lnk");
    path.try_exists()
        .map(|exists| exists.then_some(path))
        .map_err(|err| startup_error(err.to_string()))
}

fn read_shortcut_target(path: &Path) -> Win32Result<PathBuf> {
    let _com = ComStaGuard::init();
    let filename: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut target = vec![0_u16; 32768];
    // SAFETY: Read existing link metadata from the local Startup folder. No target is opened or resolved.
    unsafe {
        (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let file: IPersistFile = link.cast()?;
            file.Load(PCWSTR(filename.as_ptr()), STGM_READ)?;
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
        })()
        .map_err(|err| startup_error(err.message()))?;
    }
    let end = target
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(target.len());
    Ok(PathBuf::from(OsString::from_wide(&target[..end])))
}

fn startup_error(detail: impl Into<String>) -> Win32Error {
    Win32Error::Win32 {
        op: "Stohs startup registration",
        detail: detail.into(),
    }
}
