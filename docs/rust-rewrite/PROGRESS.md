# Stohs Rust Rewrite — Progress Ledger

Branch: `rewrite/rust` (branched from `main` at `9249760`)

## Current Phase: Phase 4 — Real Windows CI Verification, Benchmarks & Security Audit

| Phase | Milestone | Status | Commit | Notes |
| --- | --- | --- | --- | --- |
| 1 | Branch, architecture docs, skill audit | `done` | `81c8415` | `ARCHITECTURE.md`, `PROGRESS.md`, `SKILLS_AUDIT.md`; 16 skills audited (`AUDIT_EXIT=0`) & synced |
| 1 | Ubuntu -> Windows MSVC cross-compile (`cargo-xwin`) | `done` | `81c8415` | `x86_64-pc-windows-msvc` + `llvm-tools` + `cargo-xwin 0.24.2` + `lld-link` + Win11 SDK 10.0.26100 cached |
| 1 | `stohs-core` crate + unit/property tests | `done` | `81c8415` | 9 modules, 37/37 unit & property tests PASS (`cargo test`), 0 clippy warnings |
| 1 | `stohs-editor` crate + pixel/property tests | `done` | `81c8415` | 4 modules, 21 tools, `tiny-skia` rasterizer, 23/23 pixel & property tests PASS |
| 2 | `stohs-win32` native Windows backend | `done` | `6e43366` | 17 modules (`overlay`, `d3d11_host`, `toast`, `pin`, `tray`, `hotkeys`, `uia`, `capture`, `clipboard`, `dpi`, `single_instance`, `raii`, `autostart`, `sound`, `overlay_state`, `window_hit_test`, `error`); 25/25 unit/proptest PASS |
| 3 | `stohs-ui` + `stohs-app` + Windows CI | `done` | pending | `stohs-ui` (9 screens + 5 `egui_kittest` WCAG tests), `stohs-app` (`Stohs.exe` runtime pipeline/IPC/modals), `windows-bench-and-smoke.ps1`, `.github/workflows/rust-verify.yml` |
| 4 | Benchmarks, Security Audit & Optimization Loop | `in_progress` | — | `windows-latest` Release build + interactive UIA/capture/benchmark run, Trail of Bits `rust-review` + `sharp-edges` + dependency audit |

## Phase 3 Verification Summary
- `cargo fmt --all -- --check`: PASS (exit 0)
- `cargo clippy --workspace --all-targets -- -D warnings`: PASS (0 warnings, 0 errors)
- `cargo test --workspace`: **90/90 PASS** (37 `stohs-core` + 23 `stohs-editor` + 5 `stohs-ui` `ui_kittest` w/ `accessibility_check` + 25 `stohs-win32`)
- `cargo xwin check --workspace --no-default-features --target x86_64-pc-windows-msvc`: PASS (exit 0)
- `cargo xwin clippy --workspace --no-default-features --target x86_64-pc-windows-msvc -- -D warnings`: PASS (0 warnings, 0 errors)

## Phase 2 Verification Summary
- `cargo fmt --all -- --check`: PASS (exit 0)
- `cargo clippy --workspace --all-targets -- -D warnings`: PASS (0 warnings, 0 errors)
- `cargo test --workspace`: **85/85 PASS** (37 `stohs-core` + 23 `stohs-editor` + 25 `stohs-win32` pure logic/property tests)
- `cargo xwin check -p stohs-core -p stohs-editor -p stohs-win32 --no-default-features --target x86_64-pc-windows-msvc`: PASS (exit 0)
- `cargo xwin clippy -p stohs-win32 --no-default-features --target x86_64-pc-windows-msvc -- -D warnings`: PASS (0 warnings, 0 errors)

## Phase 1 Verification Summary
- `cargo fmt --all -- --check`: PASS (exit 0)
- `cargo clippy --workspace --all-targets -- -D warnings`: PASS (0 warnings, 0 errors)
- `cargo test --workspace`: **60/60 PASS** (37 `stohs-core` + 23 `stohs-editor`, including `proptest` path-traversal, inverted-shape, and undo/redo identity fuzzing)
- `cargo xwin check -p stohs-core -p stohs-editor --no-default-features --target x86_64-pc-windows-msvc`: PASS (exit 0). Note: `--no-default-features` excludes `rusqlite`'s bundled C SQLite (`libsqlite3-sys`) on Ubuntu where `clang-cl` is absent; full SQLite linking is tested natively on Linux and on `windows-latest` MSVC CI.

## Decisions & Observations Log
- **2026-12-02**: Started Phase 1 from `main` (`9249760`). Local environment: Ubuntu Linux (`rustc 1.99.1`, `cargo 1.99.1`), `gh` authenticated (`SCuong`), `skillshare 0.36.2` available.
- **2026-12-02**: Selected hybrid Native Win32 + Direct2D Region Overlay + custom Win32/D3D11 `egui 0.38` + `accesskit_windows 0.35.2` (`windows 0.62` unified across workspace).
- **2026-12-02**: Gated `rusqlite` behind `stohs-core` feature `sqlite` (`default = ["sqlite"]`), and set `default-features = false` on `stohs-editor -> stohs-core` so pure-Rust crates cross-check cleanly without compiling C SQLite.
- **2026-12-02**: Untracked file `docs/perf-final-verification-804cdd4.md` preserved untouched.
