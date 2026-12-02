# Stohs Rust Rewrite — Progress Ledger

Branch: `rewrite/rust` (branched from `main` at `9249760`)

## Current Phase: Phase 2 — Native Windows Backend (`stohs-win32`)

| Phase | Milestone | Status | Commit | Notes |
| --- | --- | --- | --- | --- |
| 1 | Branch, architecture docs, skill audit | `done` | pending | `ARCHITECTURE.md`, `PROGRESS.md`, `SKILLS_AUDIT.md`; 16 skills audited (`AUDIT_EXIT=0`) & synced |
| 1 | Ubuntu -> Windows MSVC cross-compile (`cargo-xwin`) | `done` | pending | `x86_64-pc-windows-msvc` + `llvm-tools` + `cargo-xwin 0.24.2` + `lld-link` + Win11 SDK 10.0.26100 cached |
| 1 | `stohs-core` crate + unit/property tests | `done` | pending | 9 modules, 37/37 unit & property tests PASS (`cargo test`), 0 clippy warnings |
| 1 | `stohs-editor` crate + pixel/property tests | `done` | pending | 4 modules, 21 tools, `tiny-skia` rasterizer, 23/23 pixel & property tests PASS |
| 2 | `stohs-win32` native Windows backend | `in_progress` | — | Cross-platform overlay/hit-test logic + Win32/D2D/D3D11/AccessKit/UIA modules |
| 3 | `stohs-ui` + `stohs-app` + Windows CI | `pending` | — | `egui_kittest` tests + `windows-latest` interactive UIA regression |
| 4 | Benchmarks, Security Audit & Optimization Loop | `pending` | — | Rust vs C# evidence, Trail of Bits `rust-review`, `cargo-audit` |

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
