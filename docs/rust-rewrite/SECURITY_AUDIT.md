# Stohs Rust Rewrite — Security & Dependency Audit

This audit evaluates memory safety (`unsafe` Rust and Win32 FFI), IPC/privilege boundaries, filesystem/clipboard/autostart inputs, sharp-edges configuration ergonomics, and supply-chain dependencies for `rewrite/rust` (commit `3f19914`), applying Trail of Bits `rust-review`, `sharp-edges`, and OSV.dev advisory checks.

---

## 1. Workspace Safety Posture & `unsafe` Inventory

Compiler and Clippy lints enforced workspace-wide (`rust/Cargo.toml`):
- `unsafe_op_in_unsafe_fn = "deny"`
- `unused_must_use = "deny"`
- `clippy::undocumented_unsafe_blocks = "warn"` (`-D warnings` in CI)
- `clippy::unwrap_used = "warn"`, `clippy::expect_used = "warn"`, `clippy::panic = "warn"` (`-D warnings` in production crates)
- `clippy::todo = "deny"`, `clippy::unimplemented = "deny"`

Exact comment-stripped `unsafe` keyword counts in code across all 5 crates (`50` `.rs` files total):

| Crate | `.rs` Files | `unsafe` Tokens (Code) | Scope / Responsibility |
| --- | ---: | ---: | --- |
| `stohs-core` | 11 | **0** | Pure safe Rust: config, CLI, history SQLite (`rusqlite`), path sanitization, PNG/JPEG/BMP/DIB codecs, logging |
| `stohs-editor` | 6 | **0** | Pure safe Rust (`tiny-skia`): 21 annotation tools, undo/redo stacks, crop/cutout/beautify |
| `stohs-ui` | 11 | **0** | Pure safe Rust (`egui 0.38.0`): 9 views, WCAG/AccessKit semantics, `egui_kittest` tests |
| `stohs-win32` | 19 | **340** (14 files) | Direct Win32/D2D/D3D11/UIA/Clipboard/Pipe/Registry FFI wrapped behind RAII types |
| `stohs-app` | 3 | **24** (2 files) | Win32 message pump, controller `WndProc`, `ShellExecuteW` |

Files inside `stohs-win32` containing `unsafe`: `d3d11_host.rs` (76), `overlay.rs` (62), `capture.rs` (38), `pin.rs` (34), `toast.rs` (27), `single_instance.rs` (21), `clipboard.rs` (20), `tray.rs` (16), `raii.rs` (12), `dpi.rs` (11), `uia.rs` (10), `autostart.rs` (7), `hotkeys.rs` (4), `sound.rs` (2).

---

## 2. Audit Findings & Remediations Applied

| ID | Severity | Component | Finding | Remediation Applied |
| --- | --- | --- | --- | --- |
| `SEC-01` | **High** | [`single_instance.rs`](../../rust/crates/stohs-win32/src/single_instance.rs) | Named pipe opened with `FILE_FLAG_OVERLAPPED` while `ConnectNamedPipe`/`ReadFile` passed `lpOverlapped = None`, risking undefined Win32 behavior / `ERROR_INVALID_PARAMETER`; also ignored `ERROR_PIPE_CONNECTED` race between `CreateNamedPipeW` and `ConnectNamedPipe`. | Removed `FILE_FLAG_OVERLAPPED` to enforce synchronous documented pipe I/O with explicit current-user SID SDDL (`D:(A;;GA;;;<SID>)`), bounded payload/arg limits (`MAX_IPC_ARGS = 100`, `MAX_IPC_ARG_BYTES = 16 KiB`), and handled `ERROR_PIPE_CONNECTED`. |
| `SEC-02` | **High** | [`d3d11_host.rs`](../../rust/crates/stohs-win32/src/d3d11_host.rs), [`app.rs`](../../rust/crates/stohs-app/src/app.rs), [`pin.rs`](../../rust/crates/stohs-win32/src/pin.rs) | Re-entrant `WndProc` `&mut *sp` aliasing Undefined Behavior: `WM_CLOSE` held `st = &mut *sp` across synchronous `DestroyWindow` -> `WM_NCDESTROY` (`Box::from_raw(sp)`), `ctrl_wnd_proc` kept `st` alive across `WM_NCDESTROY` drop, and `WM_DPICHANGED` / `WM_MOUSEWHEEL` held `&mut` across `SetWindowPos`. | Handled `WM_NCDESTROY` prior to any `&mut *sp` creation; scoped `&mut` borrows strictly before `DestroyWindow`, `SetWindowPos`, and `SetLayeredWindowAttributes`. |
| `SEC-03` | **Medium** | [`clipboard.rs`](../../rust/crates/stohs-win32/src/clipboard.rs) | `parse_dib_to_rgba` did not reject malformed `CF_DIB` headers with `header_size < 40`, which could misinterpret header fields as pixel rows. | Enforced `header_size < 40 || header_size > dib.len()` check returning `Win32Error::CaptureFailed`; centralized UTF-16 byte view in `wide_as_le_bytes`. |
| `SEC-04` | **Medium** | [`capture.rs`](../../rust/crates/stohs-win32/src/capture.rs) | `BgraFrame::crop_rgba` indexed pixel slices without checking against malformed/truncated `bgra` length. | Replaced unchecked indexing with `.get(...)` returning `Win32Error::CaptureFailed`. |
| `SEC-05` | **Medium** | [`config.rs`](../../rust/crates/stohs-core/src/config.rs) | Silent config reset ("Sharp Edge"): Windows PowerShell / .NET writers emit a UTF-8 BOM (`0xEF 0xBB 0xBF`), causing `serde_json::from_slice` to reject valid `ApplicationConfig.json` and silently fall back to defaults. | Stripped optional UTF-8 BOM prefix before deserialization and added regression test `config_load_supports_utf8_bom` (verified E2E on Windows). |
| `SEC-06` | **Low** | [`autostart.rs`](../../rust/crates/stohs-win32/src/autostart.rs) | Startup Registry `REG_SZ` string formatting did not reject quote/NUL injection characters in `exe_path`. | Rejected empty, `"` and `\0` in `exe_path` before writing `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. |
| `SEC-07` | **Low** | Workspace manifests | Unused direct dependencies (`tracing` in `stohs-core`, `fontdue` in `stohs-editor`, `stohs-editor` in `stohs-win32`) increased build/audit surface. | Removed all unused dependencies cleanly. |

---

## 3. Existing Hardening Verified

- **Path Traversal Prevention (`stohs-core/src/name_parser.rs`)**: `resolve_safe_output_path` neutralizes Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`), `..` segments, invalid NTFS characters, and enforces canonical containment under screenshots root — fuzz-tested with `proptest` (`prop_resolved_output_path_never_escapes_root`).
- **Corrupt Config Recovery & Atomic Writes (`stohs-core/src/config.rs`)**: Writes `<file>.temp` + `sync_all()` + atomic replace; falls back cleanly to `.json.temp` when primary config is corrupt.
- **SQLite Parameterized Queries (`stohs-core/src/history.rs`)**: Uses `rusqlite` `params![]` bindings exclusively (no SQL string interpolation).
- **Removed Feature Isolation (`stohs-core`, `stohs-win32`, `stohs-ui`)**: Legacy uploaders, custom uploader HTTP/file execution, and obsolete capture jobs are sanitized on config load, hidden from UI, and never registered as global hotkeys.
- **RAII Win32 Ownership (`stohs-win32/src/raii.rs`)**: Kernel handles (`OwnedHandle`), DCs (`OwnedWindowDc`, `OwnedCompatibleDc`), GDI objects (`OwnedGdiObject`), icons (`OwnedIcon`), clipboard lock (`ClipboardGuard`), `HGLOBAL` (`OwnedHGlobal`), and STA COM (`ComStaGuard`) release deterministically on drop/error paths.

---

## 4. Supply-Chain & Advisory Audit (`rust/Cargo.lock`)

Queried all **175** `crates.io` packages resolved in [`rust/Cargo.lock`](../../rust/Cargo.lock) against the live **OSV.dev** vulnerability batch API (`crates.io` / RustSec):

- **Security CVEs / Soundness Advisories**: **0 found** across all 175 packages.
- **Informational Notices**: **1**
  - `chrono 0.4.45` — `RUSTSEC-2026-0543` (*informational: unmaintained*, zero security vulnerabilities). Only used for local timestamp formatting (`Local::now().format(...)`). Recommended future hygiene cleanup: replace `chrono` with `jiff` or native Win32 `GetLocalTime`.
- **Workspace Test & Static Check Evidence**:
  - `cargo fmt --all -- --check`: PASS
  - `cargo clippy --workspace --all-targets -- -D warnings`: PASS (0 warnings on Ubuntu & Windows)
  - `cargo test --workspace`: **91 / 91 PASS** (38 `stohs-core`, 23 `stohs-editor`, 5 `stohs-ui` w/ AccessKit accessibility assertions, 25 `stohs-win32` logic & `proptest` suites)
  - `windows-latest` Release build + 21/21 interactive E2E checks: PASS (run [`46932058407`](https://github.com/SCuong/Stohs/actions/runs/46932058407)).
