# Stohs Rust Rewrite — Architecture & Performance Targets

## 1. Mission & Engineering Principles

Rewrite [Stohs](https://github.com/SCuong/Stohs) completely in Rust on branch `rewrite/rust`, targeting a **hyper-lightweight, low-latency, memory-safe, production-grade Windows screenshot application** that preserves full functional parity for the core **Region Capture -> Edit -> Save/Clipboard** workflow while replacing the .NET 10 + Avalonia + SkiaSharp runtime stack.

Core principles:
- **Prefer Windows Native APIs** (`windows` crate `0.62`, Win32 HWND, GDI `BitBlt`/DIB, DXGI Desktop Duplication / HDR tone-mapping, Direct2D/DirectWrite, D3D11, Win32 Tray/Hotkeys/Clipboard/Named Pipes, UI Automation) over heavy cross-platform abstractions.
- **Zero wasted idle runtime**: when windows are closed to the tray, all D3D11/Direct2D/GUI GPU resources and transient bitmap caches are torn down, leaving only the Win32 message loop, tray icon, and global hotkey table.
- **Strict unsafe boundary discipline**: `unsafe_op_in_unsafe_fn = "deny"`, `undocumented_unsafe_blocks = "warn"`, RAII wrappers for every Win32 `HANDLE`, `HWND`, `HBITMAP`, `HDC`, `HICON`, `ATOM`, and clipboard lock, bounded image allocations, and sanitized filename/path handling.
- **Evidence-driven decisions**: every architecture choice has explicit re-evaluation triggers measured against real Windows `windows-latest` builds, UIA regression suites, and side-by-side benchmarks against the C# baseline.

---

## 2. C# Baseline Metrics (Reference Target)

These are planning targets from the rewrite. For measured results and the distinction between application logs and window readiness, see [Windows release verification](../releases/v0.1.0.md).

Measured on Windows 11 (Core 5 210H, 16 GB RAM, Release x64, 1920x1200 @ 125% scaling) from `docs/performance/README.md` and `Output/Stohs-portable`:

| Metric | C# Baseline (`804cdd4`) | Rust Target Budget |
| --- | ---: | ---: |
| Distribution size (unpacked) | 132 MB (86+ files; requires .NET 10 Desktop Runtime) | **< 8 MB single static `.exe`** (no external runtime) |
| Portable ZIP size | 50.85 MB | **< 4 MB** |
| Cold startup log time | 1,099 – 1,214 ms | **< 80 ms** |
| Idle 60s Working Set | 157.9 – 200.4 MB | **< 10 MB** |
| Idle 60s Private Bytes | 121.9 – 134.2 MB | **< 6 MB** |
| Idle Handles / Windows | ~799 – 838 handles / 8 windows | **< 150 handles / 1 hidden host window** |
| Post 3-cycle capture+editor WS (10s settle) | 472.0 MB (610 MB peak) | **< 25 MB** (full GPU/bitmap release on close) |
| Post 3-cycle Private Bytes (10s settle) | 347.8 MB | **< 15 MB** |
| Capture overlay open latency (cold / warm) | 1,127–1,153 ms / 312–379 ms | **< 50 ms cold / < 15 ms warm** |

---

## 3. Selected Hybrid Architecture

### Workspace Layout (`rust/`)

```
rust/
  crates/
    stohs-core/    # Pure Rust: config schemas (C# JSON compat), CLI, PersonalPath, NameParser,
                   # image encoding (PNG/JPEG/BMP + Auto-JPEG), SQLite HistoryStore, logging, i18n
    stohs-editor/  # Pure Rust + tiny-skia: 21 annotation tools, command undo/redo, hit-testing,
                   # crop/cutout, blur/pixelate/magnify/spotlight/beautify deterministic rasterizer
    stohs-win32/   # Windows-only: SingleInstance Named Pipe (DACL), Per-Monitor V2 DPI, GDI+DXGI capture,
                   # Win32+UIA control detector, Direct2D v21 Region Overlay, Tray, Hotkeys, Clipboard,
                   # Toast, Color Picker, PinToScreen, WGC/GIF recording, lean D3D11 egui+AccessKit host
    stohs-ui/      # Pure egui 0.38 UI views (Main, Editor, Settings, Hotkeys, History, AfterCapture, About)
                   # testable headlessly via egui_kittest on Linux & Windows
    stohs-app/     # Thin WinExe entry point orchestrating stohs-core, stohs-editor, stohs-win32, stohs-ui
```

### Stack Decisions & Critical Trade-off Analysis

1. **OS Shell, Tray, Hotkeys, IPC, Clipboard, Capture -> `windows` crate `0.62` (Direct Win32/COM)**
   - Matches `accesskit_windows 0.35.2` exactly so only a single version of `windows` exists in `Cargo.lock`.
   - Avoids fragmented third-party tray/hotkey/clipboard crates that hide Win32 error handling or leak `HWND`/`HGLOBAL`/`ATOM` handles.

2. **Region Capture Overlay & Toast -> Native Win32 `HWND` + Direct2D / DirectWrite / D3D11 (with WARP fallback)**
   - Why not `egui` for the capture overlay? The ShareX v21 overlay requires pixel-exact 1:1 physical coordinates spanning arbitrary multi-monitor DPI layouts, 16 ms marching ants (`-15 px/s`, `[5,5]` dash), 200 ms linear hover morph, nearest-neighbor magnifier with light-blue crosshair and pixel grid, and instant < 15 ms warm reuse. Native Direct2D over a cached desktop bitmap texture gives hardware-accelerated sub-millisecond frame redraws with zero UI framework overhead and automatic `D3D_DRIVER_TYPE_WARP` fallback on headless Windows CI runners.

3. **Main Window, Image Editor, Settings, History, Hotkeys -> `egui 0.38` on Custom Win32 + D3D11 + `accesskit_windows 0.35.2`**
   - **Why `egui 0.38` over `eframe`/`winit`/`wgpu`/`glow`?**
     - `wgpu` pulls ~150+ crates and ~10 MB binary overhead.
     - `winit` ties the app to a single event loop that makes true zero-GPU-allocation tray hibernation and Win32 message-level control (`WM_QUERYENDSESSION`, `TaskbarCreated`, `WM_HOTKEY`, custom frameless window chrome) awkward.
     - `glow` (OpenGL) fails on clean Windows VMs / `windows-latest` runners that lack hardware OpenGL 3.2 drivers.
     - A lean ~350-line Win32 + Direct3D 11 host (`ID3D11Device` + `IDXGISwapChain1` + `egui` 0.38 + `accesskit_windows` 0.35.2) uses built-in Windows inbox DLLs (`d3d11.dll`, `dxgi.dll`, `d3dcompiler_47.dll` or precompiled DXBC shaders), supports `D3D_DRIVER_TYPE_WARP` automatically, allows **complete D3D11 swapchain/context teardown** when windows close to tray, and still exposes full Microsoft UI Automation (`UIA`) trees via `accesskit_windows` (required for `simplified-ui-smoke.ps1`, `after-capture-copy-regression.ps1`, and screen readers).
   - **Why not Tauri / WebView2?** Spawns multi-process Chromium (~120–200 MB RAM), violating the lightweight goal.
   - **Why not Slint?** Higher binary size, weaker immediate-mode canvas ergonomics for an interactive 21-tool annotation editor, and heavier widget tree retention.
   - **Why not pure raw Win32 controls?** High engineering cost for dark/light modern theming, 21-tool annotation canvas, zoom/pan, color pickers, and responsive layouts without UI glitches across mixed DPI monitors.
   - **Font strategy**: Exclude `egui/default_fonts` in Windows release builds and load Windows system `segoeui.ttf` / `consola.ttf` / `seguisym.ttf` at runtime (~1 MB binary savings + native Windows typography). Keep `default_fonts` enabled under `dev-dependencies` so `egui_kittest` headless UI tests run identically on Ubuntu.

### Re-evaluation Triggers (Self-Critique Rules)
We will immediately reconsider and replace a chosen component if any of the following occurs:
- Custom D3D11 `egui` host binary exceeds **10 MB** stripped or idle tray working set exceeds **15 MB** -> inspect dependency bloat (`cargo-bloat`) or strip/replace offending crates.
- `accesskit_windows` fails to expose UIA `TogglePattern` / `InvokePattern` / `Name` needed by PowerShell UIA tests -> fix tree emission or switch affected dialog controls to native Win32/UIA providers.
- `cargo-xwin` or bundled C dependencies (e.g., `rusqlite` `libsqlite3-sys`) block clean cross-compilation or static linking -> evaluate pure-Rust storage or CI-assisted builds cleanly.

---

## 4. Functional Scope Parity Checklist

Preserved from Stohs `HEAD` (`9249760`):
- **Single-instance & CLI**: Mutex + user-ACL Named Pipe forwarding args; `-portable`/`-p`, `-sandbox`, `-silent`/`-s`, `-multi`/`-m`, `-NoHotkeys`, `-AutoClose`, `-RectangleRegion`, `-PrintScreen`, `-ExitStohs`, `-ImageEditor <path>`, `-Task <name>`.
- **PersonalPath 6-level resolution**: `-sandbox` > `-portable`/`-p` > `Portable` file > registry/env > `PersonalPath.cfg` > `Documents\Stohs`.
- **Main UI (simplified screenshot-focused)**: 9 nav sections (`Capture`, `After capture`, `Tools`, `History`, `Screenshots folder`, `Application settings`, `Task settings`, `Hotkey settings`, `About`), Capture header card (`Region`, `Window`, `Monitor`, `Screen recording`, `GIF`), recent capture thumbnail grid with drag-combine, hotkey tips empty state.
- **Removed jobs permanently filtered/sanitized**: `PrintScreen`, `ActiveWindow`, `RectangleTransparent`, `LastRegion`, and all upload/destination workflows removed from UI, hotkeys, menus, and cleaned from loaded JSON configs.
- **Default Hotkeys**: `Ctrl+PrintScreen` (Region), `Shift+PrintScreen` (Screen recording), `Ctrl+Shift+PrintScreen` (GIF recording).
- **Region Capture (v21 fidelity)**: GDI `BitBlt` + optional DXGI HDR tone-mapping, native `EnumWindows`/`EnumChildWindows` + background `IUIAutomation` control cache, 16 ms marching ants (`-15 px/s`, `[5,5]`), 200 ms linear hover morph, 15x15 circular/square magnifier with `rgba(173,216,230,125)` crosshair, wheel zoom, area label, `QuickCapture`, multi-region, live annotation toolbar, window reuse + 60s idle trim.
- **Image Editor**: all 21 `EditorTool`s, undo/redo, zoom/pan, beautify, crop/cutout, `Ctrl+C`/`Ctrl+S`/`Ctrl+Shift+S`/`Ctrl+P`, task-mode `Continue`/`Cancel`, strict `SuppressAutoCopyImageToClipboard`.
- **After-Capture Pipeline**: deterministic flag order, `UseDefaultAfterCaptureJob` resolution & override rules, PNG/JPEG/BMP + Auto-JPEG size threshold, `NameParser` tokens + path-traversal protection, Win32 `CF_DIB`+PNG clipboard, SQLite `History.db`, reused Toast Notification with 5s idle trim, sounds, Color Picker, Screen Color Picker, Pin to Screen.
