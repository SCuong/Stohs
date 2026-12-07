# Stohs Rust Rewrite — Verified Benchmarks & Windows Evidence

This report records real measured performance and functional verification results for the native Rust rewrite (`Stohs.exe`, commit `3f19914` on `rewrite/rust`) executed on a GitHub-hosted `windows-latest` runner with an interactive desktop (`rust-verify` run [`46932058407`](https://github.com/SCuong/Stohs/actions/runs/46932058407)), compared transparently against the C# (.NET 10 + Avalonia + SkiaSharp) baselines documented in [`docs/performance/README.md`](../performance/README.md) and [`region-reuse-on.csv`](../performance/evidence/region-reuse-on.csv) / [`region-reuse-on-latency.csv`](../performance/evidence/region-reuse-on-latency.csv).

## Measurement Environments & Caveats

| Property | C# Baseline | Rust Rewrite |
| --- | --- | --- |
| Hardware / Host | Windows 11 laptop, Core 5 210H, 16 GB RAM, 1920×1200 (125%) / 2560×1440 | GitHub-hosted `windows-latest` VM (interactive desktop session, WARP D3D11/Direct2D software GPU fallback) |
| Configuration | Release x64 (`Output/Stohs-portable` multi-file runtime + Skia/Avalonia/SQLite DLLs) | Release x64 (`opt-level = "z"`, LTO, `codegen-units = 1`, stripped single static `Stohs.exe` + `Portable` marker) |
| Harness | [`tests/`](../../tests/README.md) PowerShell STA scripts | [`rust/scripts/windows-bench-and-smoke.ps1`](../../rust/scripts/windows-bench-and-smoke.ps1) (STA PowerShell 5.1) |

> [!NOTE]
> C# and Rust numbers were captured on different machines (bare-metal Core 5 210H vs virtualized `windows-latest` w/ software GPU rasterization) and under different capture counts in the settle test (`10×` captures + `3×` editor cycles per C# cycle vs `3` captures + `1` Escape cancel in the Rust CI smoke harness). Ratios below reflect those exact recorded datasets without extrapolation.

---

## Side-by-Side Metrics Comparison

| Metric | C# Baseline (.NET 10 + Avalonia) | Rust Rewrite (Native Win32 + D2D + D3D11) | Delta / Improvement |
| --- | --- | --- | --- |
| **Portable footprint** | `132 MB` (`Output/Stohs-portable`); `249 MB` / 130 files (`win-x64`); `50.85 MB` ZIP | **`4,762,624` bytes (`4.54 MiB`)**, **1 executable** | **~29× smaller** vs portable |
| **Cold startup (external HWND + UIA ready)** | `1,099–1,214 ms` (startup log time) | **`975 ms`** HWND ready / **`995 ms`** UIA ready | Faster on cold VM launch |
| **Warm startup (HWND + UIA ready)** | `1,099–1,214 ms` (full .NET JIT + Avalonia load) | **`85 ms`** HWND ready / **`118 ms`** UIA ready | **~13× faster** |
| **Internal `run()` phase timing (Primary)** | — | Cold: `ipc +4ms`, `config+sqlite 156ms`, `win 187ms`, `shown 227ms`; Warm: `shown 33–59ms` | — |
| **Idle Working Set** | `157.9–200.4 MB` | **`43.23 MB`** | **3.7×–4.6× lower** |
| **Idle Private Bytes** | `125.6–134.2 MB` | **`18.67 MB`** | **6.7×–7.2× lower** |
| **Idle OS Handles** | `815–834` | **`301`** | **2.7× fewer** |
| **Idle GDI / USER Objects** | — | **`12` GDI / `15` USER** | Minimal native handle footprint |
| **Idle CPU %** | `0.013–0.043%` (12 logical cores) | **`0%`** (2 s idle window in `GetMessageW` wait) | True zero-poll wait |
| **Cold Region Overlay latency** | `1,153 ms` (`region-reuse-on-latency.csv` cycle 1.1) | **`186 ms`** (via single-instance IPC trigger) | **6.2× faster** |
| **Warm Region Overlay latency** | `312–379 ms` (`region-reuse-on-latency.csv` warm) | **`130–145 ms`** (`134 ms` cancel, `145 ms` / `130 ms` warm) | **~2.4×–2.6× faster** |
| **Post-Cycle-3 Working Set** | `472.0 MB` (reuse ON) / `611.4 MB` (reuse OFF) | **`68.70 MB`** (3 captures + Escape cancel, 3 s settle) | **6.9×–8.9× lower** |
| **Post-Cycle-3 Private Bytes** | `347.8 MB` (reuse ON) / `486.8 MB` (reuse OFF) | **`32.16 MB`** | **10.8×–15.1× lower** |
| **Post-Cycle-3 OS Handles** | `1,151` (`final-post-gcdump`: `1,115`) | **`401`** (`14` GDI / `21` USER) | **2.8×–2.9× fewer** |

### Optimization Progression Observed During Phase 4

1. **Baseline Phase 3 (`bf724fa`, run [`46924862421`](https://github.com/SCuong/Stohs/actions/runs/46924862421))**:
   - Cold HWND ready: `3,433 ms` (first launch uncached font reads + eager `seguisym.ttf` + eager window enumeration before `ShowWindow`).
   - Idle footprint: `43.0 MB` WS / `17.55 MB` Private / `294` handles.
2. **After Startup Optimization (`b2cfca5` / `3f19914`, run [`46932058407`](https://github.com/SCuong/Stohs/actions/runs/46932058407))**:
   - Cached compiled HLSL shaders (`CACHED_SHADERS`) and Windows system fonts (`CACHED_FONTS`, dropping 2.4 MB `seguisym.ttf`), moved `acquire_or_forward` ahead of log file creation so IPC forwarders exit without disk I/O, and deferred `refresh_desktop_menus` (`EnumWindows`/`OpenProcess`) until after `show_and_focus()`.
   - Cold HWND dropped **3.5×** from `3,433 ms` -> **`975 ms`**; internal `shown` measured **`227 ms`** cold and **`33–59 ms`** warm (`85 ms` external HWND ready).

---

## Real Windows End-to-End Verification Results (`46932058407`)

All **21 / 21** checks in [`windows-bench-and-smoke.ps1`](../../rust/scripts/windows-bench-and-smoke.ps1) passed on `windows-latest`:

| Check | Status | Observed Evidence |
| --- | --- | --- |
| `ColdStartup` | `PASS` | `HWND ready in 975 ms; UIA ready in 995 ms (37 descendants)` |
| `MainWindowScreenshot` | `PASS` | Captured via `PrintWindow(PW_RENDERFULLCONTENT)`; Segoe UI + Dark theme verified |
| `UiaNavItems` | `PASS` | All 9 expected nav items exposed cleanly via AccessKit/UIA (`Capture`, `After capture tasks`, `Tools`, `History`, `Screenshots folder`, `Application settings`, `Task settings`, `Hotkey settings`, `About`) |
| `UiaRemovedItemsAbsent` | `PASS` | `Fullscreen`, `Active window`, `Capture fullscreen`, `Capture active window`, `Destination settings` absent |
| `UiaNavigateTaskSettings` | `PASS` | UIA `InvokePattern` opened Task settings; slider rail contrast verified in `task-settings.png` |
| `UiaNavigateAbout` | `PASS` | UIA `InvokePattern` opened About screen (`Invoked=True, Screenshot=True`) |
| `IdleFootprint` | `PASS` | `WS=43.23MB Priv=18.67MB Handles=301 GDI=12 USER=15 IdleCPU=0%` |
| `RegionCaptureCycle1` | `PASS` | Cold overlay `186 ms`, clipboard `301x201` image |
| `RegionCaptureCancelEsc` | `PASS` | Warm overlay `134 ms`, Escape closed without mutating clipboard |
| `RegionCaptureCycle2` | `PASS` | Warm overlay `145 ms`, clipboard `301x201` image |
| `RegionCaptureCycle3` | `PASS` | Warm overlay `130 ms`, clipboard `301x201` image |
| `SavedPngCount` | `PASS` | Exact `3` PNG files created across 3 captures + 1 Escape cancel |
| `Cycle3SettleFootprint` | `PASS` | `WS=68.7MB Priv=32.16MB Handles=401 GDI=14 USER=21` |
| `CleanExit` | `PASS` | `-ExitStohs` exited cleanly (`WaitForExit=True`) |
| `WarmStartup` | `PASS` | `HWND ready in 85 ms; UIA ready in 118 ms` |
| `MatrixCase1_SaveOnly` | `PASS` | `Closed=True ClipboardChanged=False NewPngs=1 CleanExit=True` (with PowerShell UTF-8 BOM config) |
| `MatrixCase5_RestartPersists` | `PASS` | Persisted `SaveOnly` survived restart cleanly without editing config |
| `MatrixCase2_CopyOnly` | `PASS` | `Closed=True ClipboardChanged=True NewPngs=0 CleanExit=True` |
| `MatrixCase3_None` | `PASS` | `Closed=True ClipboardChanged=False NewPngs=0 CleanExit=True` |
| `MatrixCase4_CopyAndSave` | `PASS` | `Closed=True ClipboardChanged=True NewPngs=1 CleanExit=True` |
| `LogHotkeyVerify` | `PASS` | `Stohs-Log-2026-12.txt` logged `Registered hotkey: Ctrl + Print Screen (Job: RectangleRegion)` |

### Note on Legacy PowerShell Harnesses (`tests/*.ps1`)

The original C# harnesses in [`tests/`](../../tests/README.md) were tested in run [`46924862421`](https://github.com/SCuong/Stohs/actions/runs/46924862421) and are superseded for the Rust build because they contain Avalonia-specific assumptions (`$window.ClassName -notmatch '^Avalonia-'` in [`after-capture-copy-regression.ps1`](../../tests/after-capture-copy-regression.ps1), `ClassName -eq 'MainWindow'`, Capture popup sub-windows instead of inline nav views). Every functional invariant (9 nav items, removed jobs/hotkeys absent, 301×201 drag + Escape cancel + clipboard `CF_DIB`, Save/Copy/None/Restart persistence, `-ExitStohs`) is now verified natively on Windows by [`rust/scripts/windows-bench-and-smoke.ps1`](../../rust/scripts/windows-bench-and-smoke.ps1) and cross-checked with the 91 unit/UI/property tests in `cargo test --workspace`.
