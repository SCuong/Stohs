# Stohs idle memory and CPU audit

Date: 2026-11-07
Scope: `V:\repos\Stohs` source, current working tree (includes the performance
changes made during this audit).
Method: source inspection only; no process attach, no build, no launch.
Reported measurement: ~584 MB working set / ~380 MB private / ~63 MB .NET heap /
~3.4% CPU.

## Executive summary

- 584 MB working set is not 584 MB of managed memory. The 63 MB .NET heap is
  roughly 11% of it. The rest is native/shared: .NET runtime, Avalonia/Win32/
  Skia/ANGLE/HarfBuzz, fonts, GPU surfaces, Windows heap, Skia pixel buffers and
  SQLite page cache.
- The largest controllable RAM is (a) full-resolution bitmap copies/retention in
  the capture pipeline and (b) the unbounded completed-task list, where each
  `WorkerTask` keeps a deep-copied `TaskSettings`.
- The largest controllable CPU is (a) progress/thumbnail/menu refresh churn
  during captures/uploads and (b) startup work: Avalonia initialization,
  main-window/tray warm-up, icon catalog build and update check.
- There is no app-level continuous idle loop except the update timer and
  conditional notification/mouse-highlighter timers. Sustained 3.4% at true idle
  needs explanation; 3.4% immediately after launch or during a capture/upload is
  expected transient work.
- Measurement caveat: the running portable build may predate the uncommitted
  performance changes. Rebuild and re-measure the current tree before attributing
  the numbers to current source.

## Status of the current working tree

These fixes were already present as uncommitted changes during the audit. Verify
them rather than re-applying them.

- Eager `UploadersConfig` load removed; loaded lazily on first upload/settings
  use. `SettingManager.cs`, `ApplicationState.cs`.
- Eager History SQLite open removed; opened lazily on first append/window/export.
  `SettingManager.cs`, `ApplicationState.cs`.
- `ImageEditorIntegration.Initialize` removed from startup; Region Capture/editor
  call it on first use. `Program.cs`, `RegionCaptureIntegration.cs`.
- Immediate update check replaced by a 30-second deferred check.
  `StohsUpdateManager.cs`, `ApplicationSettingsRuntime.cs`.
- File-association writes and temp/backup cleanup deferred to `ApplicationIdle`.
  `Program.cs`.
- Thumbnail decode storm mitigated with a path/size/write-time cache.
  `ThumbnailItemViewModel.cs`.
- Editor annotation/history bitmap leaks addressed.
  `EditorCore.cs`, `EditorHistory.cs`, `EditorMemento.cs`, `EditorView.CoreBridge.cs`,
  `MainViewModel.Lifetime.cs`, `EditorWindow.axaml.cs`.
- `AnnotateImage` source bitmap disposed after the editor returns.
  `WorkerTask.cs`, `TaskHelpers.cs`.
- Completed-task uploader/thread/progress references released. `WorkerTask.cs`.
- Removed/closed main-window items release their `WorkerTask` references.
  `MainWindow.axaml.cs`, `UploadInfoManager.cs`.

## Startup / initialization inventory

| Component | Startup? | Needed at idle? | Evidence |
|---|---|---|---|
| ApplicationConfig JSON | Yes, synchronous | Yes: theme, defaults, recent/history settings | `SettingManager.cs` |
| HotkeysConfig JSON | Yes, background | Yes: global hotkey registration | `SettingManager.cs` |
| UploadersConfig JSON | No, lazy | No: only upload/settings | `SettingManager.cs`, `ApplicationState.cs` |
| History SQLite | No, lazy | No: only append/window/export | `SettingManager.cs`, `ApplicationState.cs` |
| Update manager | Created yes; first check 30 s | Auto-update feature | `StohsUpdateManager.cs` |
| Editor styles + wallpaper service | No, lazy | Only editor / Region Capture toolbar | `Program.cs`, `RegionCaptureIntegration.cs` |
| Photo editor | No, lazy | No | `PhotoEditorIntegration.cs` |
| Screen recording / FFmpeg | No, lazy | No | `ScreenRecordManager.cs`, `TaskSettings.cs` |
| Native messaging host | No, lazy | No | `Stohs.csproj`, `IntegrationHelpers.cs` |
| ImageEffectsLib default preset | Yes (small) | Only when effects are used | `TaskSettings.cs` |
| Tools options | Yes (assembly) | Only when tools are opened | `TaskSettings.cs` |
| Icon catalog | First icon render | App pack yes; editor/photo/effect no | `IconCatalog.cs` |
| Avalonia theme/styles/fonts | Yes | Required | `AvaloniaBootstrapper.cs` |
| Start screen | First run only | No | `Program.cs`, `StartScreenWindow.axaml.cs` |

Module-loading notes:

- `TaskSettings` field types force loading of `Stohs.Tools`, `Stohs.ImageEffectsLib`,
  `Stohs.ScreenCaptureLib`, `Stohs.ScreenRecordingLib`, `Stohs.ImageEditor`,
  `Stohs.HistoryLib` and `Stohs.UploadersLib` at startup. They are mostly
  metadata/options; heavy tool services are lazy.
- `UploaderFactory` instantiates every uploader service only when the static type
  is first touched, not at startup.
- `Stohs.PhotoEditor` is not loaded at startup.
- `Stohs.NativeMessagingHost` is not referenced
  (`ReferenceOutputAssembly=false`).
- ONNX/DirectML (`Stohs.Tools`) and Vortice/WinRT (`ScreenRecordingLib`) are
  loaded on first use of Background Remover / screen recording.
- Watch folders are intentionally not started.

## Background work, timers and event loops

| Work | When | Idle cost |
|---|---|---|
| Update timer | 30 s after launch, then hourly | Wakes process; network/TLS; may open update window |
| Notification duration timer | One-shot per toast | Negligible |
| Notification fade timer | 16 ms only during fade | Transient |
| Notification hover timer | 40 ms while toast visible | 25 fps polling; can be event-driven |
| Tray single-click timer | Only after a click when double-click action configured | None until used |
| Mouse highlighter | 60 fps + mouse hook + per-monitor overlays while active | Opt-in; real CPU/RAM when enabled |
| AutoCapture | 1 s screenshot + 250 ms status while window open | On demand |
| Screen recorder bar | 50 ms refresh while bar open | On demand |
| AfterUploadWindow close timer | 60 s one-shot | On demand |
| StohsClicker | 33 ms while game open | On demand |
| Video player | 33 ms position / 16 ms video while playing | On demand |

Not present at idle: clipboard polling, WMI/`ManagementEventWatcher`,
`PerformanceCounter`, `FileSystemWatcher` (watch folders not started), animation
storyboards in the main window. `SingleInstanceManager` awaits a named-pipe
connection asynchronously; the hotkey host blocks in the Win32 message loop.
Neither consumes CPU while idle.

## Top causes

| # | Cause | Evidence | Affects | Priority |
|---|---|---|---|---|
| 1 | Completed `WorkerTask`s never leave `TaskManager.Tasks`; each keeps a deep-copied `TaskSettings` graph. Per-progress scans are O(n). | `TaskManager.cs`, `TaskSettings.cs`, `TaskInfo.cs`, `MainWindow.axaml.cs` | RAM, CPU during tasks | P1 |
| 2 | Two full-resolution `SKBitmap` copies per capture: one in `WorkerTask.OnImageReady`, one in `MainWindow.OnTaskImageReady` (UI thread). | `WorkerTask.cs`, `MainWindow.axaml.cs` | RAM, CPU/UI latency | P1 |
| 3 | Upload-progress event storm: `UpdateProgressUI` + `TaskChanged` on every progress event; tray icon and title update per event. | `TaskManager.cs` | CPU during uploads | P1 |
| 4 | Every recent-task add calls `RefreshMenus`, rebuilding navigation and hotkey tips. | `RecentTaskManager.cs`, `MainWindow.axaml.cs` | CPU after each capture | P2 |
| 5 | Main window and invisible tray-menu warm-up created even for silent/tray-only runs. | `Program.cs`, `MainWindowIntegration.cs`, `MainWindow.axaml.cs` | Startup CPU/RAM | P2 |
| 6 | `IconCatalog` builds all four packs (512 icons) on first `Find`. | `IconCatalog.cs` | Startup CPU/RAM | P2 |
| 7 | Notification hover timer polls at 40 ms while a toast is visible. | `NotificationWindow.cs` | Idle CPU (conditional) | P2 |
| 8 | Mouse highlighter runs a 60 fps timer, mouse hook and overlays when `AutoActivate` is on. | `MouseHighlighterService.cs`, `Program.cs` | Idle CPU/RAM (opt-in) | P3 |
| 9 | Logger keeps an unbounded `StringBuilder` and spawns `Task.Run` + `File.AppendAllText` per line. | `Logger.cs` | Long-run RAM/CPU | P3 |
| 10 | Deferred update check fires 30 s after launch and hourly; may open `UpdateMessageWindow`. | `StohsUpdateManager.cs`, `GitHubUpdateManager.cs` | Transient CPU/RAM | P3 |

Other lower-impact items:

- `TaskMetadata.Image` aliases `WorkerTask.Image` but is never disposed by
  `TaskMetadata.Dispose`; ownership depends on the toast/after-upload path. This
  is a use-after-dispose/retention hazard, not a proven leak in the default path.
- Start screen loads ~30 flag bitmaps on first run; disposed on close.
- Deferred cleanup recursively deletes `%TEMP%\Stohs` after idle; can be heavy if
  the folder is large.

## Safe minimal fixes

Tier 1 — low risk:

- `TaskManager.cs`: coalesce progress UI to ~10 fps; update title/tray only when
  the integer percentage changes. Do not invoke `TaskChanged` from
  `Task_ImageReady`; the image-ready event already updates the item.
- `MainWindow.axaml.cs`: dictionary lookup for `WorkerTask` instead of scanning
  `ThumbnailItems`; metadata-only refresh; split `RefreshMenus` so recent-task
  adds do not rebuild navigation.
- `RecentTaskManager.cs`: guard `MaxCount` setter; do not call full
  `MainWindowIntegration.RefreshMenus()` from `UpdateTrayMenu`.
- `NotificationWindow.cs`: replace the 40 ms hover timer with
  `PointerEntered`/`PointerExited`.
- `Logger.cs`: cap `sbMessages` (e.g. 256 KB / 4K lines) and batch file writes.
- `SettingManager.cs` / `ApplicationState.cs`: keep lazy loaders lazy; add a lock
  around history append if concurrent tasks can complete.

Tier 2 — moderate risk:

- `WorkerTask.cs` + `MainWindow.axaml.cs`: remove one full-image copy. Create the
  small Avalonia preview before disposing the source, or transfer ownership of a
  single bitmap. Make `TaskMetadata.Image` ownership explicit.
- `TaskManager.cs` + `TaskSettings.cs`: cap completed tasks or replace per-task
  `TaskSettings` with a compact snapshot for the few context actions that need
  it. Do not share mutable global defaults.
- `IconCatalog.cs`: build per-pack dictionaries lazily.
- `Program.cs` + `MainWindowIntegration.cs`: defer `MainWindow` creation for
  silent/tray-only runs, or at least skip tray warm-up when hidden.
- Update check: keep deferral; consider 2-5 minutes and/or skip while a modal
  window is open.

Tier 3 — product/feature decisions:

- Mouse highlighter 60 fps is intentional while active; do not change defaults.
- Notification auto-hide/fade is required behavior; only replace polling.
- Do not remove tray warm-up without measuring first-click latency.

## What is not a real leak / must stay

- 584 MB working set includes shared runtime/Avalonia/Skia/ANGLE/font pages.
- 63 MB managed heap is plausible for Avalonia + styles + fonts + icon geometry
  + config graphs + task list.
- `TaskManager.Tasks` and the thumbnail view are intentional; completed tasks
  stay visible until cleared. A cap changes UI behavior and needs product approval.
- `TaskSettings` deep copies are intentional to prevent task execution from
  mutating global defaults.
- Notification duration/fade timers and auto-hide are required behavior.
- Mouse highlighter 60 fps is a feature, not a leak; it is opt-in.
- The update timer is required for auto-update; only timing/interval should be
  tuned.
- `ImageEditorIntegration.Initialize` must stay in the Region Capture/editor
  first-use paths; it registers editor styles used by the Region Capture
  annotation toolbar.
- `HistoryManagerSQLite` lazy open and `UploadersConfig` lazy load are correct.
- Main window, tray icon and hotkey host are required.
- Start screen flag bitmaps are disposed on close.
- Region Capture: do not change UIA detection, overlay rendering, toolbar styles,
  selection semantics or capture quality.
- Editor: do not change undo/redo/history semantics; verify disposal with
  annotation undo/redo, crop, image replacement and editor close.
- Config formats must remain compatible.

## 3.4% CPU: transient vs idle

- Clarify normalization. Task Manager reports percent of total CPU capacity;
  Process Explorer can report percent of one core. 3.4% of a 16-thread CPU is very
  different from 3.4% of one core.
- Immediately after launch, 3.4% is startup transient: Avalonia initialization,
  main-window/tray warm-up, icon catalog build, settings load and the 30 s update
  check.
- During/after a capture, 3.4% is the capture/thumbnail/progress path.
- A visible toast runs the 25 fps hover timer; a pinned toast can run it
  indefinitely.
- `MouseHighlighterOptions.AutoActivate=true` runs a 60 fps timer and overlays
  continuously.
- A Region Capture window, update window or animation is not idle.
- With all windows hidden, no toast and mouse highlighter off, the only app-level
  wakeup is the update timer. Sustained 3.4% then is likely measurement
  normalization, a child process, GPU driver/antivirus activity, or a dirty visual.

## Estimated impact

- ApplicationConfig load ~208 ms in the old log; UploadersConfig ~62 ms;
  HotkeysConfig ~25 ms; total startup ~1422 ms. Lazy loading removes most
  non-essential startup work; update deferral removes the immediate network burst.
- A 4K capture bitmap is 3840x2160x4 ~31.6 MiB; 1080p ~7.9 MiB. Removing one full
  copy saves that much transient native memory per capture and UI-thread copy time.
- A completed task retains ~10-30 KB of `TaskSettings` graph. 1,000 tasks ~10-30 MB
  managed; 3,000 tasks ~30-90 MB.
- Icon catalog builds 512 icons; estimated 5-15 MB managed and 50-150 ms first-use.
- Main-window + tray warm-up is roughly 100-300 ms of the post-hotkey-host startup.
- Progress/tray/title updates can fire hundreds of times per upload; coalescing to
  10 fps removes most dispatcher load.
- Notification hover polling is 25 ticks/s; event-driven hover removes it.
- Mouse highlighter 60 fps is estimated 1-5% CPU and several MB per monitor while
  active; expected for the feature.
- Logger growth is negligible at startup (~15 KB log) but unbounded over a long
  session.

## Verification checklist

1. Rebuild the current working tree and re-measure; confirm the binary is not the
   older portable build.
2. Fresh start, close the start screen, wait 60 s, record private bytes and CPU
   with all windows hidden. Compare with the main window visible.
3. Take 10-20 captures at 4K, clear the thumbnail view, compare private bytes
   before/after. Distinguish allocator high-water mark from retention.
4. Upload a large file and measure CPU/UI responsiveness; verify progress
   throttling and no thumbnail decode storm.
5. Open/close the image editor with annotations, undo/redo, crop and image
   replacement; verify no use-after-dispose and no retained editor window.
6. Trigger Region Capture and verify toolbar styles, UIA hover, selection and
   capture quality are unchanged.
7. Check `MouseHighlighterOptions.AutoActivate`,
   `ShowToastNotificationAfterTaskCompleted`, `AutoCheckUpdate` and
   `RecentTasksSave` before interpreting idle CPU/RAM.
