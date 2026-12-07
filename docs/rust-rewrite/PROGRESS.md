# Stohs Rust Rewrite — Progress Ledger

Branch: `rewrite/rust` (branched from `main` at `9249760`)

## Current Status: Complete & Verified (`rewrite/rust`)

| Phase | Milestone | Status | Commit | Notes |
| --- | --- | --- | --- | --- |
| 1 | Branch, architecture docs, skill audit | `done` | `81c8415` | [`ARCHITECTURE.md`](ARCHITECTURE.md), [`PROGRESS.md`](PROGRESS.md), [`SKILLS_AUDIT.md`](SKILLS_AUDIT.md); 16 skills audited (`AUDIT_EXIT=0`) & synced |
| 1 | Ubuntu -> Windows MSVC cross-compile (`cargo-xwin`) | `done` | `81c8415` | `x86_64-pc-windows-msvc` + `llvm-tools` + `cargo-xwin 0.24.2` + `lld-link` + Win11 SDK 10.0.26100 cached |
| 1 | `stohs-core` crate + unit/property tests | `done` | `81c8415` | Config, CLI, SQLite history, path sanitization, codecs, logging (`38/38` tests PASS after BOM hardening) |
| 1 | `stohs-editor` crate + pixel/property tests | `done` | `81c8415` | 21 tools, `tiny-skia` rasterizer, crop/cutout/beautify (`23/23` tests PASS) |
| 2 | `stohs-win32` native Windows backend | `done` | `6e43366` | 17 modules (`overlay`, `d3d11_host`, `toast`, `pin`, `tray`, `hotkeys`, `uia`, `capture`, `clipboard`, `dpi`, `single_instance`, `raii`, `autostart`, `sound`, `overlay_state`, `window_hit_test`, `error`); `25/25` tests PASS |
| 3 | `stohs-ui` + `stohs-app` + Windows CI | `done` | `559d564` | 9 views (`stohs-ui`, `5/5` `egui_kittest` WCAG tests PASS), `Stohs.exe` orchestrator, `.github/workflows/rust-verify.yml` |
| 4 | Windows CI Verification, Audit & Optimization Loop | `done` | `3f19914` | Fixed SQLite calls (`aa4b8d7`), hardened IPC/WndProc/DIB/autostart (`aa4b8d7`), cached HLSL/fonts + deferred window enum (`b2cfca5`), fixed UTF-8 BOM loading + slider contrast (`3f19914`); **`21/21` Windows E2E checks PASS** in run [`46932058407`](https://github.com/SCuong/Stohs/actions/runs/46932058407) |
| 4 | Final Reports (`BENCHMARKS.md`, `SECURITY_AUDIT.md`) | `done` | HEAD | Evidence-backed metrics vs C# baseline & Trail of Bits / OSV.dev audit |

## Verified Headline Results (`windows-latest` Run `46932058407`)
- **Binary Footprint**: `4,762,624 bytes` (**4.54 MiB** single static `Stohs.exe`, vs `132 MB` C# portable)
- **Startup Latency**: Cold HWND **`975 ms`** (`995 ms` UIA) | Warm HWND **`85 ms`** (`118 ms` UIA; internal `shown 33–59 ms`)
- **Idle Resources**: **`43.23 MB`** Working Set | **`18.67 MB`** Private | **`301`** Handles | **`12`** GDI / **`15`** USER | **`0%`** Idle CPU
- **Region Overlay Latency**: **`186 ms`** Cold | **`130–145 ms`** Warm | **`68.70 MB`** WS / **`32.16 MB`** Private after 3 capture cycles + cancel
- **Workspace Test Suite**: **91 / 91 PASS** (`38 stohs-core` + `23 stohs-editor` + `5 stohs-ui` + `25 stohs-win32`), `0` clippy warnings on Ubuntu & Windows
- **Windows Interactive E2E Matrix**: **21 / 21 PASS** (UIA nav, Task settings & About navigation + visual PNG audit, 3× `301x201` region captures, Escape cancel, sentinel clipboard & Save/Copy/None/Restart persistence with BOM config, hotkey log verification, `-ExitStohs`)

## Decisions & Observations Log
- **2026-12-02**: Started Phase 1 from `main` (`9249760`). Local environment: Ubuntu Linux (`rustc 1.99.1`, `cargo 1.99.1`), `gh` authenticated (`SCuong`), `skillshare 0.36.2` available.
- **2026-12-02**: Selected hybrid Native Win32 + Direct2D Region Overlay + custom Win32/D3D11 `egui 0.38` + `accesskit_windows 0.35.2` (`windows 0.62` unified across workspace).
- **2026-12-02**: Gated `rusqlite` behind `stohs-core` feature `sqlite` (`default = ["sqlite"]`), keeping cross-checks fast on Linux and full SQLite builds verified on `windows-latest`.
- **2026-12-02**: Real `windows-latest` E2E testing caught: (a) missing `-ReferencedAssemblies System.Drawing` in PowerShell 5.1 harness (`bf724fa`), (b) PowerShell UTF-8 BOM prefix breaking `serde_json` config reload (`3f19914`), and (c) dark-theme slider rail contrast matching card surface (`3f19914`). All three fixed and re-verified green in run `46932058407`.
- **2026-12-02**: Untracked file `docs/perf-final-verification-804cdd4.md` preserved untouched throughout.
