# Performance optimization and measurement

Date: 2026-11-07/08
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
| Stress live GC heap | 20.15 MB** | 15.52 MB | 17.47 MB |

`*` The after-2 idle CPU sample had build-server/dotnet activity; 0.013–0.043%
is noise-level and not a confirmed regression.
`**` Baseline long-running process, not the same controlled stress sequence.

### Verdict

- **Startup improved:** 1214 → 1099 ms (−9.5%); WS at 60 s −24.3%; managed
  assemblies 97 → 85; timers 4 → 2. Private at 60 s is 7.8 MB above baseline
  but 8 MB below after-1.
- **Fresh idle improved:** WS −20.5%, committed heap −29%, gen2 −77%; private
  +5% vs baseline and −6% vs after-1. CPU is noise-level.
- **Capture/editor WS improved vs baseline**, but private/gen2 are higher and
  the desktop resolution differs. No capture-memory target is claimed.
- **Stress retention is not proven improved.** After 10 captures + 3 editor
  cycles, after-2 is 382 MB WS / 464 MB private / 119 MB committed / 104 MB
  gen2, versus after-1 361/468/115/105. Live managed heap is only 17.47 MB
  (16.66 MiB), so the retained amount is mostly native/allocator high-water,
  not live managed objects. The user-visible ~400 MB state is therefore **not
  solved** by this pass; the app is stable at that level, but it does not return
  to fresh-idle memory after heavy capture/editor use.

## Round 2: controlled 1920x1200 before/after

The 2560x1440 after-2 numbers above came from a different-resolution run and
are not directly comparable to the current 1920x1200 desktop. A controlled
3-cycle run was therefore repeated on the same panel, with the same script,
config and main-window position (`388, 165`). Each cycle is 10 region captures
(301x201 output) plus 3 image-editor open/close cycles, then a 10 s settle. The
"before" binary was the 2026-11-07 21:47 build; the "after" binary contains the
copy and lifetime fixes in `docs/perf-native-audit.md`.

| 10 s after cycle | Before WS | After WS | Before private | After private | Before committed | After committed | Before gen2 | After gen2 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Fresh idle 60 s | 196.4 | 200.6 | 124.5 | 126.6 | 16.80 | 16.74 | 2.14 | 2.17 |
| 1 | 389.5 | 397.7 | 277.9 | 284.9 | 126.62 | 124.90 | 107.88 | 106.20 |
| 2 | 521.2 | 517.5 | 406.6 | 403.5 | 230.25 | 223.73 | 211.04 | 204.65 |
| 3 | 634.8 | 622.9 | 519.0 | 506.8 | 323.74 | 327.57 | 306.69 | 309.40 |

The after run is 11.9 MB lower in WS and 12.2 MB lower in private at cycle 3,
but 3.8 MB higher in committed heap and 2.7 MB higher in gen2. Cycle 2 is
3-7 MB lower in all four metrics; cycle 1 is slightly higher in WS/private and
slightly lower in committed/gen2. The differences are within run-to-run noise
and the copy reductions did **not** materially change the 10 s high-water (no
material high-water win). The reason is the finding above: the high-water is
~300 MB of uncollected Avalonia visual-tree garbage, not the 9.2 MB full-screen
copies. The copies are still removed because they are redundant and they reduce
transient/native peak pressure.

The "live managed heap" must be measured with a GC, not with a plain gcdump.
The 279.75 MiB (293.34 MB) / 3.36 M-object gcdump in
`round2/before/final.gcdump` is **not live**: the gcdump did not trigger a gen2
collection (gen2 stayed at 306.69 MB). `dumpheap -live` on a one-cycle full
dump found 23.29 MB live (264,390 objects); a three-cycle gcdump after a GC
left 34.26 MB live (389,561 objects). The live heap grows about 5 MB/cycle,
consistent with task-list/history/cache growth rather than 10 retained capture
windows. `dumpheap -live` found 0 live RegionCaptureWindow and 0 live
NotificationWindow instances; only 1 EditorWindow and 1 EditorView were live
after both one and three cycles.

GC policy was tested and neither setting shipped: `System.GC.ConserveMemory=5`
did not reduce the high-water, and `System.GC.HeapHardLimit=192 MB` caused an
`OutOfMemoryException` while loading `AnnotationToolbar.axaml`. See
`docs/perf-native-audit.md` for the exact evidence.

### Round-2 regression verification

- `tests/region-capture-smoke.ps1`: **PASS** - hover/click control capture,
  marching-ants animation, hover-frame animation, magnifier tracking, 300x200
  drag, and Escape-cancel all passed.
- `tests/after-capture-copy-regression.ps1`: **192/192 PASS**, 0 FAIL, 0 WARN.
- `tests/simplified-ui-smoke.ps1`: **PASS** - navigation, Capture menu,
  Task/Application settings, 300x200 save and clipboard checks.

The final review-fix build (PNG premultiplied-alpha guard, editor ownership on
handler exceptions, capture exception disposal, effect-brush swap order) was
re-run: after-capture **192/192 PASS**, region smoke **PASS**, simplified UI
**PASS**. These are edge-path fixes; the normal benchmark path is unchanged.

### Round-2 follow-ups

- Implemented Option B + Option A2 window reuse: one NotificationWindow
  (with a 5 s idle close) and one RegionCaptureWindow + EditorView (new
  MainViewModel per capture). Controlled cycle-3 gen2 fell from 306.94 MB to
  112.12 MB and private from 486.8 MB to 347.8 MB; warm overlay open is
  40-50 ms faster. See `docs/perf-window-reuse-results.md`. Option C
  (warm EditorWindow) is still not implemented.
- The single bounded EditorWindow/EditorView retention is rooted through
  Avalonia's shared style/Transitions/NameScope path. Clearing the window
  content on close did not remove it. A targeted Avalonia-side fix or a
  different window-reuse design is needed.
- A safe GC hard limit would need to be at least 256 MB and tested with large
  editor images; 192 MB is not safe.
- Handle counts still rise over cycles: before 799 → 1130 → 1131 → 1138;
  after 834 → 1146 → 1146 → 1149 (fresh idle → cycles 1-3). Threads and
  windows stay flat; a separate handle audit is still worthwhile.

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
- `artifacts/perf/round2/` — controlled 1920x1200 before/after, gc5/gc192.
- `artifacts/perf/native-profile/` — one-cycle dump/gcdump, gcroot chains,
  three-cycle gcdump.
- `artifacts/after-capture-copy-regression/`, `artifacts/region-capture-smoke/`,
  `artifacts/simplified-ui-smoke/`, `artifacts/ui-smoke/`,
  `artifacts/removed-capture-features/` — final regression evidence.

## Follow-ups (not done)

- Native memory after heavy capture/editor use: investigate Avalonia/Skia
  render-target and allocator retention; the live GC heap is small.
- The 2 MB `Byte[]` seen in the stress gcdump and the LOH increase after PNG
  encoding.
- A longer (5+ cycle) same-resolution run to confirm the ~5 MB/cycle live-heap
  slope and whether it plateaus.
- Completed-task `TaskSettings` retention and optional task-count caps.
