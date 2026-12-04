//! Single-instance mutex and current-user-DACL Named Pipe IPC matching Stohs.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HLOCAL, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::PCWSTR;

use crate::raii::{OwnedHandle, last_win32_error};
use crate::{Win32Error, Win32Result};

pub const STOHS_MUTEX_NAME: &str = "4F2C8A7E-9B3D-4E61-A5C2-7D8E1F0B6A93";
const MAX_IPC_ARGS: usize = 100;
const MAX_IPC_ARG_BYTES: usize = 16 * 1024;
const PIPE_BUF_BYTES: u32 = 64 * 1024;

/// Build `{ComputerName}-{UserName}-Stohs` named pipe path.
fn pipe_path(scope: u64) -> String {
    let host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "LOCAL".to_string());
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "USER".to_string());
    format!(r"\\.\pipe\{host}-{user}-StohsRust-{scope:016x}")
}

fn canonical_profile(profile: &Path) -> std::path::PathBuf {
    profile
        .ancestors()
        .find_map(|parent| {
            let resolved = std::fs::canonicalize(parent).ok()?;
            let suffix = profile.strip_prefix(parent).ok()?;
            Some(if suffix.as_os_str().is_empty() {
                resolved
            } else {
                resolved.join(suffix)
            })
        })
        .unwrap_or_else(|| profile.to_owned())
}

/// Active single-instance guard + background pipe listener for the primary process.
pub struct SingleInstanceGuard {
    _mutex: OwnedHandle,
    stop: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
    pipe_name: Option<String>,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Connect briefly so blocking `ConnectNamedPipe` wakes up cleanly.
        if let Some(pipe_name) = &self.pipe_name {
            let _ = send_args_to_existing_instance(pipe_name, &[]);
        }
        if let Some(handle) = self.listener.take() {
            let _ = handle.join();
        }
    }
}

pub enum SingleInstanceOutcome {
    Primary(SingleInstanceGuard),
    ForwardedToExisting,
}

/// Acquire single-instance mutex; if an instance already owns it, forward `args` and exit.
pub fn acquire_or_forward<F>(
    profile: &Path,
    multi_instance: bool,
    args: &[String],
    on_args: F,
) -> Win32Result<SingleInstanceOutcome>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    if multi_instance {
        // Multi-instance mode skips global mutex and pipe server.
        let dummy_name = to_wide(&format!("{STOHS_MUTEX_NAME}-multi-{}", std::process::id()));
        // SAFETY: Null-terminated UTF-16 name with default security.
        let h = unsafe { CreateMutexW(None, true, PCWSTR(dummy_name.as_ptr())) }.map_err(|e| {
            Win32Error::Win32 {
                op: "CreateMutexW",
                detail: e.message(),
            }
        })?;
        let owned = OwnedHandle::new(h).ok_or_else(|| last_win32_error("CreateMutexW"))?;
        return Ok(SingleInstanceOutcome::Primary(SingleInstanceGuard {
            _mutex: owned,
            stop: Arc::new(AtomicBool::new(false)),
            listener: None,
            pipe_name: None,
        }));
    }

    let canonical = canonical_profile(profile);
    // Stable FNV-1a over the Windows case-insensitive profile path.
    let scope = canonical
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    let pipe_name = pipe_path(scope);
    let mutex_name = to_wide(&format!("{STOHS_MUTEX_NAME}-rust-{scope:016x}"));
    // SAFETY: Null-terminated UTF-16 mutex name.
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) }.map_err(|e| {
        Win32Error::Win32 {
            op: "CreateMutexW",
            detail: e.message(),
        }
    })?;
    // SAFETY: Immediate `GetLastError` after `CreateMutexW`.
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let owned = OwnedHandle::new(handle).ok_or_else(|| last_win32_error("CreateMutexW"))?;

    if already_exists {
        drop(owned);
        send_args_to_existing_instance(&pipe_name, args)?;
        return Ok(SingleInstanceOutcome::ForwardedToExisting);
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let callback: Arc<dyn Fn(Vec<String>) + Send + Sync> = Arc::new(on_args);
    let listener_pipe = pipe_name.clone();

    let listener = std::thread::Builder::new()
        .name("stohs-ipc-pipe".to_string())
        .spawn(move || run_pipe_server(&listener_pipe, &stop_bg, &callback))
        .map_err(|e| Win32Error::Ipc(format!("failed to spawn pipe listener: {e}")))?;

    Ok(SingleInstanceOutcome::Primary(SingleInstanceGuard {
        _mutex: owned,
        stop,
        listener: Some(listener),
        pipe_name: Some(pipe_name),
    }))
}

fn send_args_to_existing_instance(pipe: &str, args: &[String]) -> Win32Result<()> {
    let payload = encode_args(args)?;
    let wide = to_wide(pipe);
    // SAFETY: Connecting to local named pipe with read/write access.
    let raw = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
    }
    .map_err(|e| Win32Error::Ipc(format!("connect named pipe failed: {}", e.message())))?;
    let pipe = OwnedHandle::new(raw).ok_or_else(|| Win32Error::Ipc("null pipe handle".into()))?;

    let mut server_pid = 0u32;
    // SAFETY: Valid pipe handle and out-pointer.
    if unsafe { GetNamedPipeServerProcessId(pipe.0, &mut server_pid) }.is_ok() && server_pid != 0 {
        // SAFETY: Grants foreground focus permission to the primary Stohs instance.
        unsafe {
            let _ = AllowSetForegroundWindow(server_pid);
        }
    }

    let mut written = 0u32;
    // SAFETY: `payload` is a valid contiguous buffer.
    unsafe {
        WriteFile(pipe.0, Some(&payload), Some(&mut written), None)
            .map_err(|e| Win32Error::Ipc(format!("write pipe failed: {}", e.message())))?;
    }
    if written as usize != payload.len() {
        return Err(Win32Error::Ipc(
            "IPC command was not delivered in full".into(),
        ));
    }
    Ok(())
}

fn run_pipe_server(
    pipe_name: &str,
    stop: &AtomicBool,
    callback: &Arc<dyn Fn(Vec<String>) + Send + Sync>,
) {
    let wide = to_wide(pipe_name);
    let sddl = current_user_only_sddl();

    while !stop.load(Ordering::SeqCst) {
        let Some(pipe) = create_restricted_pipe(&wide, &sddl) else {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        };

        // SAFETY: `pipe.0` is an owned synchronous server named pipe handle.
        let connected = match unsafe { ConnectNamedPipe(pipe.0, None) } {
            Ok(()) => true,
            Err(e) => e.code() == ERROR_PIPE_CONNECTED.into(),
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if !connected {
            continue;
        }

        if let Some(args) = read_args_from_pipe(pipe.0) {
            callback(args);
        }

        // SAFETY: Flush/disconnect before handle closes on drop.
        unsafe {
            let _ = DisconnectNamedPipe(pipe.0);
        }
    }
}

fn create_restricted_pipe(wide_name: &[u16], sddl_str: &str) -> Option<OwnedHandle> {
    let wide_sddl = to_wide(sddl_str);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: Converts SDDL string into a LocalAlloc security descriptor freed below.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide_sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .is_err()
    {
        return None;
    }

    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };

    // SAFETY: `sa` points to valid `sd` for the duration of `CreateNamedPipeW`.
    // Synchronous pipe (`PIPE_WAIT` without `FILE_FLAG_OVERLAPPED`) matches synchronous `ConnectNamedPipe`/`ReadFile`.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide_name.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            PIPE_BUF_BYTES,
            PIPE_BUF_BYTES,
            5000,
            Some(&sa),
        )
    };

    if !sd.0.is_null() {
        // SAFETY: `sd.0` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sd.0)));
        }
    }

    OwnedHandle::new(handle)
}

fn read_args_from_pipe(pipe: HANDLE) -> Option<Vec<String>> {
    let mut buf = vec![0u8; PIPE_BUF_BYTES as usize];
    let mut total = 0usize;
    loop {
        let mut read = 0u32;
        if total >= buf.len() {
            break;
        }
        // SAFETY: `buf[total..]` is valid writable memory.
        let ok = unsafe { ReadFile(pipe, Some(&mut buf[total..]), Some(&mut read), None) }.is_ok();
        if !ok || read == 0 {
            break;
        }
        total += read as usize;
    }
    decode_args(&buf[..total])
}

fn encode_args(args: &[String]) -> Win32Result<Vec<u8>> {
    if args.len() > MAX_IPC_ARGS {
        return Err(Win32Error::Ipc(
            "Too many arguments for one IPC command".into(),
        ));
    }
    let count = args.len() as u32;
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&count.to_le_bytes());
    for arg in args {
        let bytes = arg.as_bytes();
        if bytes.len() > MAX_IPC_ARG_BYTES || out.len() + 4 + bytes.len() > PIPE_BUF_BYTES as usize
        {
            return Err(Win32Error::Ipc(
                "IPC command exceeds the permitted argument size".into(),
            ));
        }
        let len = bytes.len() as u32;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

fn decode_args(data: &[u8]) -> Option<Vec<String>> {
    if data.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if count > MAX_IPC_ARGS {
        return None;
    }
    let mut cursor = 4usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor + 4 > data.len() {
            return None;
        }
        let len = u32::from_le_bytes([
            data[cursor],
            data[cursor + 1],
            data[cursor + 2],
            data[cursor + 3],
        ]) as usize;
        cursor += 4;
        if len > MAX_IPC_ARG_BYTES || cursor + len > data.len() {
            return None;
        }
        let s = std::str::from_utf8(&data[cursor..cursor + len]).ok()?;
        out.push(s.to_string());
        cursor += len;
    }
    (cursor == data.len()).then_some(out)
}

/// Build an SDDL string granting `GENERIC_ALL` exclusively to the current user's SID
/// (or authenticated interactive user fallback if token SID lookup fails).
fn current_user_only_sddl() -> String {
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::core::PWSTR;

    let mut token = HANDLE::default();
    // SAFETY: Open current process token with `TOKEN_QUERY`.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return "D:(A;;GA;;;OW)".to_string();
    }
    let _token_guard = OwnedHandle::new(token);

    let mut needed = 0u32;
    // SAFETY: Query required buffer length for `TokenUser`.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 || needed > 4096 {
        return "D:(A;;GA;;;OW)".to_string();
    }
    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` has `needed` bytes writable by GetTokenInformation.
    if unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .is_err()
    {
        return "D:(A;;GA;;;OW)".to_string();
    }
    // SAFETY: `GetTokenInformation(TokenUser)` initializes `TOKEN_USER` at start of `buf`.
    let token_user = unsafe { buf.as_ptr().cast::<TOKEN_USER>().read_unaligned() };
    let mut sid_pwstr = PWSTR::null();
    // SAFETY: `token_user.User.Sid` is valid for lifetime of `buf`.
    if unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr) }.is_err() {
        return "D:(A;;GA;;;OW)".to_string();
    }
    // SAFETY: `sid_pwstr` is null-terminated UTF-16 allocated by `ConvertSidToStringSidW`.
    let sid_str = unsafe { sid_pwstr.to_string().unwrap_or_default() };
    if !sid_pwstr.0.is_null() {
        // SAFETY: `sid_pwstr.0` was allocated by `ConvertSidToStringSidW`.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid_pwstr.0.cast())));
        }
    }
    if sid_str.is_empty() {
        "D:(A;;GA;;;OW)".to_string()
    } else {
        format!("D:(A;;GA;;;{sid_str})")
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// View a UTF-16 slice as raw little-endian bytes for Win32 `CF_UNICODETEXT` / `REG_SZ`.
pub(crate) fn wide_as_le_bytes(wide: &[u16]) -> &[u8] {
    let byte_len = wide.len().saturating_mul(2);
    // SAFETY: `u16` on Windows (little-endian x86_64/arm64) is contiguous `len * 2` initialized bytes.
    unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), byte_len) }
}

#[cfg(test)]
mod tests {
    use super::{MAX_IPC_ARG_BYTES, canonical_profile, decode_args, encode_args};

    #[test]
    fn ipc_preserves_unicode_paths_and_reports_overlong_arguments() -> crate::Win32Result<()> {
        let args = vec!["-ImageEditor".into(), "C:/Hình ảnh/ảnh mới.png".into()];
        let frame = encode_args(&args)?;
        assert_eq!(decode_args(&frame), Some(args));
        assert!(encode_args(&["ảnh".repeat(MAX_IPC_ARG_BYTES)]).is_err());
        Ok(())
    }

    #[test]
    fn creating_the_profile_keeps_its_instance_namespace() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let profile = root.path().join("Stohs-Rust");
        let before = canonical_profile(&profile);
        std::fs::create_dir(&profile)?;
        assert_eq!(before.as_os_str(), canonical_profile(&profile).as_os_str());
        Ok(())
    }
}
