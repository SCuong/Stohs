# Performance optimization and measurement

Date: 2026-11-07
Build: `Stohs.sln -c Release -p:Platform=x64` (0 warnings, 0 errors)

## What was changed

### Startup / lazy loading

- `ImageEditorIntegration.Initialize()` is no longer called during startup;
  Region Capture, the Image Editor and the toolbar customization UI call it on
  first use. `Initialize` now marshals to the Avalonia UI thread, because the
  async annotation worker can reach it from a background thread.
- `UploadersConfig` is loaded lazily on first upload/settings use. Save/shutdown
  paths use `UploadersConfigIfLoaded`, so they do not force a load.
- History SQLite is opened lazily on first append/window/export; migration runs
  before the first open. Shutdown/close do not force it open.
- The first automatic update check is deferred 30 s; disabling auto-update
  cancels it. Manual checks and the existing hourly cadence remain.
- File-association registry writes and temp/backup cleanup run after the UI is
  idle instead of before Avalonia startup.

### Memory / lifecycle

- Thumbnail previews use a path/size/write-time cache, coalesce in-flight
  decodes, bound both width and height, and dispose previews on removal/close.
- `WorkerTask` releases uploader/thread/progress references on completion; the
  pre-editor capture and editor input copies are disposed by their owners.
- The editor disposes annotations in `ClearAll`/`Dispose`, releases discarded
  undo/redo mementos, disposes old annotation visuals on restore, clears
  visuals before image replacement, and releases host callbacks/`DataContext`
  on close.
- Removed/closed thumbnail items release their `WorkerTask` selection snapshot.
- `TaskManager` progress UI is coalesced to ~10 fps; title/tray/taskbar update
  only when the integer percentage changes; duplicate `TaskChanged` from
  image-ready was removed.
- `RecentTaskManager` no longer rebuilds the full navigation/hotkey menu for
  every recent-task change; the native tray menu is built on demand.
- Notification hover uses pointer enter/exit instead of a 40 ms polling timer.
- Logger memory is capped at 128K chars and file writes are batched every
  200 ms; `DebugHelper.Flush` still flushes synchronously.
- Icon packs are built lazily per module (App first; Editor/Photo/Effect on
  first matching key) instead of all 512 icons on first lookup.

## Measured results

Environment: Windows 11, Intel Core 5 210H (8C/12T), 16 GB, 2560x1440 for the
after-1/after-2 runs. The original baseline was 1920x1200, so **capture/editor
memory is not directly comparable** (1.6x more pixels); startup and idle are
much less affected. ShareX 22.2 baseline: 1207 ms startup, 227.7 MB idle WS,
141.3 MB private, 0.009% idle CPU.

| Metric | Baseline (1920x1200) | After-1 (2560x1440) | After-2 (2560x1440) |
|---|---:|---:|---:|
| Startup log time | 1214 ms | 1142 ms | **1099 ms** |
| WS at 60 s | 208.6 MB | 158.2 MB | **157.9 MB** |
| Private at 60 s | 125.6 MB | 141.4 MB | **133.4 MB** |
| Idle WS | 200.0 MB | 159.1 MB | **159.0 MB** |
| Idle private | 127.5 MB | 142.8 MB | **134.2 MB** |
| Idle heap committed | 23.65 MB | 16.74 MB | **16.8 MB** |
| Idle gen2 | 9.16 MB | 2.11 MB | **2.13 MB** |
| Idle assemblies | 97 | 89 | **85** |
| Idle timers | 4 | 2 | **2** |
| Idle CPU (% of 12 cores) | 0.0129% | 0.0171% | 0.0429%* |
| Capture WS 10 s after | 284.1 MB | 244.7 MB | **242.2 MB** |
| Capture private 10 s after | 183.1 MB | 202.7 MB | 206.8 MB |
| Editor WS 10 s after | 308.6 MB | 255.8 MB | 263.6 MB |
| Editor private 10 s after | 205.0 MB | 304.9 MB | 323.2 MB |
| Stress WS 60 s after | 560.7 MB** | 360.8 MB | 382.1 MB |
| Stress private 60 s after | 361.6 MB** | 468.3 MB | 463.8 MB |
| Stress committed heap | 81.3 MB** | 114.8 MB | 119.0 MB |
| Stress gen2 | 55.4 MB** | 104.6 MB | 103.7 MB |
| Stress assemblies | 118** | 102 | **95** |
| Stress handles | 1510** | 988 | **963** |
| Stress live GC heap | 20.15 MB** | 15.52 MB | 16.66 MB |

`*` The after-2 idle CPU sample had build-server/dotnet activity; 0.013–0.043%
is noise-level and not a confirmed regression.
`**` Baseline long-running process, not the same controlled stress sequence.

### Verdict

- **Startup improved:** 1214 → 1099 ms (−9.5%); WS at 60 s −24.2%; managed
  assemblies 97 → 85; timers 4 → 2. Private at 60 s is 7.8 MB above baseline
  but 8 MB below after-1.
- **Fresh idle improved:** WS −20.5%, committed heap −29%, gen2 −77%; private
  +5% vs baseline and −6% vs after-1. CPU is noise-level.
- **Capture/editor WS improved vs baseline**, but private/gen2 are higher and
  the desktop resolution differs. No capture-memory target is claimed.
- **Stress retention is not proven improved.** After 10 captures + 3 editor
  cycles, after-2 is 382 MB WS / 464 MB private / 119 MB committed / 104 MB
  gen2, versus after-1 361/468/115/105. Live managed heap is only 16.66 MB, so
  the retained amount is mostly native/allocator high-water, not live managed
  objects. The user-visible ~400 MB state is therefore **not solved** by this
  pass; the app is stable at that level, but it does not return to fresh-idle
  memory after heavy capture/editor use.

## Regression verification

- `tests/after-capture-copy-regression.ps1`: **192/192 PASS** after the final
  editor-thread fix.
- `tests/simplified-ui-smoke.ps1`: **PASS** (clean Copy+Save config).
- `tests/region-capture-smoke.ps1`: **PASS 10/10** after the final editor-thread
  fix; overlay hover/ants/magnifier and 300x200 capture verified.
- `tests/ui-smoke.ps1`: **PASS**.
- `tests/removed-capture-features.ps1`: **PASS 8/8** after making its hotkey-tip
  wait and task-dropdown lookup robust to the current window layout.
- Image Editor opened from the CLI, annotation toolbar, undo/redo and crop
  actions were exercised after the thread fix; no new unhandled exception.
  The automation saved the original 1920x1200 image rather than a cropped file,
  so crop output remains covered by the earlier manual evidence.

## Artifacts

- `docs/perf-audit.md` — source-level cause audit.
- `docs/perf-baseline.md` — baseline method and raw measurements.
- `artifacts/perf/baseline/` — baseline CSVs, traces, gcdumps.
- `artifacts/perf/after-1/`, `artifacts/perf/after-2/` — before/after runs and
  stress gcdumps.
- `artifacts/after-capture-copy-regression/`, `artifacts/region-capture-smoke/`,
  `artifacts/simplified-ui-smoke/`, `artifacts/ui-smoke/`,
  `artifacts/removed-capture-features/` — final regression evidence.

## Follow-ups (not done)

- Native memory after heavy capture/editor use: investigate Avalonia/Skia
  render-target and allocator retention; the live GC heap is small.
- The 2 MB `Byte[]` seen in the stress gcdump and the LOH increase after PNG
  encoding.
- A controlled same-resolution stress run for baseline vs optimized builds.
- Completed-task `TaskSettings` retention and optional task-count caps.
