# Window reuse plan: region capture, notifications, and image editor

Status: implemented on 2026-11-08 (Option B + Option A2). See
`docs/perf-window-reuse-results.md` for the measured before/after. Option C is
still not implemented.
Date: 2026-11-08
Scope: `Stohs.ScreenCaptureLib`, `Stohs`, `Stohs.ImageEditor`
Constraints: no architecture rewrite, no user-visible capture/editor behavior change,
no new dependencies, existing smoke tests must stay green.

Line numbers refer to the working tree as inspected on 2026-11-08. Other agents
are actively editing the perf docs and some editor/capture files; re-check the
line references before implementing.

## 1. Evidence and target

### 1.1 Controlled 1920x1200 benchmark

From `docs/perf-optimization.md` and `artifacts/perf/round2/before/summary.md`:

| Point | Gen2 heap | Committed heap | Working set |
|---|---:|---:|---:|
| Fresh idle 60 s | 2.14 MB | 16.80 MB | 196.4 MB |
| Cycle 1 + 10 s | 107.88 MB | 126.62 MB | 389.5 MB |
| Cycle 2 + 10 s | 211.04 MB | 230.25 MB | 521.2 MB |
| Cycle 3 + 10 s | 306.69 MB | 323.74 MB | 634.8 MB |
| Live managed heap after forced GC, 3 cycles | 34.26 MB / 389,561 objects | - | - |

The run allocated 845 MiB in total and triggered 11 gen2 collections. The gen2
slope is ~99.4 MB per cycle (R² = 1.000). The live heap is small, so this is
uncollected garbage, not a live-object leak.

### 1.2 Per-window attribution

The benchmark does 10 region captures + 10 toasts + 3 editor open/close cycles
per cycle. The gen2 deltas are consistent:

| Phase | Gen2 delta | Per item |
|---|---:|---:|
| 10 region captures + 10 toasts | +83.1, +83.0, +82.0 MB | ~8.25 MB per capture |
| 3 editor open/close cycles | +17.8, +20.1 MB (cycle 3 was masked by a GC) | ~6 MB per editor |

The visual trees are large enough to explain this:

- `RegionCaptureWindow.axaml` (165 lines) hosts `EditorView.axaml` (736 lines,
  48 KB) plus `AnnotationToolbar.axaml` (514 lines, 35 KB).
- `EditorWindow.axaml` hosts the same `EditorView` plus
  `EditorBuiltInToolbars.axaml` and its `AnnotationToolbar`.
- `NotificationWindow.axaml` is small (134 lines), but it is still a complete
  window, style scope, visual tree and compositor surface per toast.

The earlier copy reductions removed redundant full-screen `SKBitmap` copies
(about 8.8 MB native at 1920x1200), but those copies are native memory. They are
not the ~300 MB of managed visual-tree garbage that drives the 10 s high-water.

### 1.3 Design principle

Reuse the expensive, mostly immutable visual tree. Rebuild only the cheap
per-use state (view model, request, selection, timers). A hidden reused window
is a fixed live retention of one tree, not per-use gen2 garbage. Any anomaly
(reset exception, DPI change, stale async work) must discard the instance and
fall back to the current "create a new window" path.

### 1.4 Guardrails (do not do these)

- Do not reuse a window after a startup/reset exception; discard it.
- Do not reuse across a screen-bounds or render-scaling/DPI change; discard it.
- Do not call `EditorView.DisposeWorkspace()` on hide; it permanently disposes
  the core and canvas.
- Do not call `AttachHostAnnotationToolbar` once per capture; it subscribes
  events and is not idempotent. For `Helpers.LockCursorToWindow`, attach/detach
  only around active-monitor captures (it also subscribes events).
- Do not use `Closed` as the per-capture completion signal after switching to
  `Hide()`; use an explicit completion/session event.
- Do not keep the last full-screen screenshot forever; release it on idle trim
  or real close.

## 2. Current creation and lifetime paths

### 2.1 RegionCaptureWindow

Call chain:

1. `Stohs/CaptureHelpers/CaptureRegion.cs:48-115` (`ExecuteRegionCaptureAvaloniaAsync`)
   captures a frozen screenshot and calls `RegionCaptureIntegration.CaptureAsync`.
   `Stohs.ScreenCaptureLib/RegionCaptureTasks.cs:105-134` does the same for tools.
2. `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureIntegration.cs:53-94`
   posts to the UI thread, calls `ImageEditorIntegration.Initialize()`, then
   `new RegionCaptureWindow(request)` at line 78.
3. `RegionCaptureWindow.axaml.cs:136-147` is the request constructor. It stores
   the request, sets image size, locks the cursor in active-monitor mode, calls
   `InitializeCaptureWorkspace()` and subscribes `Opened`.
4. `RegionCaptureWindow.axaml.cs:149-159` (`CaptureAsync`) configures initial
   pixel bounds, calls `Show()`, and returns `_completionSource.Task`.
5. `OnOpened` (`487-541`) applies pixel size/position, configures the workspace,
   loads the screenshot into `EditorView`/`EditorCore`, inserts the optional
   cursor annotation, activates/focuses, starts window-region detection and the
   input delay.
6. Completion: `Complete` (`2329-2386`) takes a snapshot, builds the result, sets
   `_closing = true`, and calls `Close()`. `CancelCapture` (`2419-2429`) sets
   `_pendingResult = null` and calls `Close()`.
7. `OnClosed` (`161-212`) cancels UIA work, disposes the magnifier bitmap,
   detaches the host toolbar, unsubscribes view-model events, disposes the
   workspace and view model, disposes the request/cursor bitmaps, and completes
   the `TaskCompletionSource`.

State owners:

| State | Owner |
|---|---|
| Screenshot, screen bounds, options, cursor bitmap | `AvaloniaRegionCaptureRequest` |
| Annotations, undo/redo history, canvas source image | `EditorView` / `EditorCore` |
| Selection, hover, multi-region list, animation timer | `RegionSelectionOverlay` |
| Toolbar items and tool state | `MainViewModel` + `AnnotationToolbar` |
| Magnifier pixels | `_magnifierBitmap` (`WriteableBitmap`) |
| Window/UIA cache and background queries | `RegionCaptureWindow` |
| Completion | `_completionSource` |

The expensive part is step 3 (XAML parse, full `EditorView` + `AnnotationToolbar`
tree, styles, bindings) and the initial `EditorCore`/canvas setup. The per-use
request and view model are comparatively cheap.

### 2.2 NotificationWindow

Call chain:

1. `Stohs/TaskManager.cs:328-351` creates a `NotificationWindowConfig` for a
   completed task and calls `NotificationWindow.Show`.
   `Stohs/TaskHelpers.cs:2808-2828` does the same for tips/errors.
2. `Stohs/Presentation/Notification/NotificationWindow.cs:96-133` uses the
   static `_instance`; if it is null it creates a window, otherwise it calls
   `LoadConfig` and shows the existing one if hidden.
3. `LoadConfig` (`145-180`) stops both timers, resets fade/pointer state,
   disposes the previous preview and config, loads the new preview/content,
   rebuilds action buttons, and starts the duration timer.
4. `StartFade` (`386-401`) and `OnFadeTick` (`403-420`) call `Close()` when the
   fade finishes. `OnCardPointerReleased` (`537-561`) and
   `OnActionButtonClick` (`563-579`) also call `Close()` before executing an
   action. `CloseActiveWindowAsync` (`135-143`) calls `Close()`.
5. `OnClosed` (`693-706`) stops timers, disposes the preview/config, and sets
   `_instance = null`.

The singleton is therefore defeated on every normal dismissal: sequential
toasts each construct a new window. The benchmark's 10 toast windows per cycle
match this path.

### 2.3 EditorWindow

Call chain:

1. `Stohs/TaskHelpers.cs:1423-1511` (`AnnotateImageModern`) runs on a dedicated
   STA thread and calls `ImageEditorIntegration.ShowEditorDialog`.
2. `Stohs.ImageEditor/Integration/ImageEditorIntegration.cs:99-164`
   (`ShowEditorDialogCore`) posts to the UI thread, creates
   `new EditorWindow(options)` at line 108, configures the `MainViewModel`,
   loads the image, calls `SetupEvents`, subscribes `window.Closed`, places the
   window, and shows it.
3. `Stohs.ImageEditor/Presentation/Views/EditorWindow.axaml.cs:44-69` creates a
   new `MainViewModel`, sets `DataContext`, and wires `CloseRequested`.
   `EditorWindow.axaml:14` sets `UseBuiltInToolbars="True"`, so each window also
   creates `EditorBuiltInToolbars` and another `AnnotationToolbar`.
4. `OnClosing` (`71-81`) cancels a normal close and calls
   `_viewModel.RequestClose(ignoreModal: true)`. If the document is dirty this
   opens the save/discard/cancel confirmation. `CloseRequested` sets
   `_allowClose = true` and calls `Close()`.
5. `OnClosed` (`83-98`) saves window state, disposes the workspace and view
   model, clears `DataContext` and `Content`.
6. The `Closed` handler in `ImageEditorIntegration` (`139-157`) reads
   `MainViewModel.TaskResult`, obtains the result bitmap, and completes the
   blocking `TaskCompletionSource`.

The perf docs already note that one `EditorWindow`/`EditorView` remains rooted
through Avalonia's shared style/Transitions/NameScope path after close
(`docs/perf-optimization.md:153-156`). A warm reused editor would turn that
bounded retention into intentional retention and avoid creating the other two
trees per cycle.

## 3. State that must be reset for reuse

### 3.1 RegionCaptureWindow

| State | Current lifetime | Reset for reuse |
|---|---|---|
| `_completionSource` (`61-62`) | readonly, one per window | Replace with a new `TaskCompletionSource` per capture; complete exactly once. |
| `_request` (`64`) | request constructor | Assign per capture; old screenshot is owned by `EditorCore` after `LoadWorkspaceImage`. |
| `_pendingResult` (`65`) | per capture | Set to null on begin, set on complete. |
| `_viewModel` (`67`) | new per window, disposed on close | Recommended A2: create a new `MainViewModel` per capture and reattach it to `EditorView`; dispose the previous VM after detach. A1 variant: keep one VM and reset every tool property (higher state-drift risk). |
| `_editorWorkspace` (`66`) | new per window, `DisposeWorkspace()` on close | Keep alive. Call `CancelActiveInteractionOrSelection()` and `LoadWorkspaceImage()` per capture. `DisposeWorkspace()` only on a real close. |
| `_regions`, `_hoverCandidate`, `_selectedCandidate` (`87-89`) | per window | Clear. |
| `_regionOverlay` selection/hover/regions/crosshair | per window | Set `SelectionRectangle = default`, `HoverRectangle = default`, `Regions = []`, `IsSelectionPending = false`, `ShowCursorCrosshair = false`. This also stops the 16 ms animation timer (`RegionSelectionOverlay.cs:412-475`). |
| `_regionResizeNodes`, `_regionResizeNodeCanvas` (`85`, `70`) | created in `InitializeRegionResizeNodes` | Create once. Never call `InitializeRegionResizeNodes` again; hide the canvas per capture. |
| `_windows` (`84`) | per capture | Clear on begin. |
| `_uiaControlLists`, `_uiaCacheBuilds`, `_uiaCacheFailed` (`90-92`) | per capture | Cancel/clear. Add a capture token or generation check; the current `WeakReference` liveness trick no longer protects a reused window. |
| `_pressUiaTask`, `_pressUiaCts`, `_pressUiaFallback` (`95-97`) | per capture | Cancel/clear on finish; check the capture token after `WaitForPressUiaAsync`. |
| `_interaction`, `_resizeNode`, `_pressPoint`, `_lastPointerPoint`, `_lastCreationPoint`, `_interactionStartRectangle` (`98-103`) | per capture | Reset to defaults. |
| `_magnifierTransform`, `_magnifierBitmap` (`104`, `83`) | per window | Reset transform. Keep the bitmap if the pixel count/scaling is unchanged; dispose on real close. |
| `_captureToolbarCenterX`, `_captureToolbarTop`, `_positionedCaptureToolbarSize`, drag fields (`105-109`) | per capture | `NaN`/default/false. |
| `_imageWidth`, `_imageHeight` (`110-111`) | per capture | Set from the new request. |
| `_regionToolActive`, `_keyboardInputEnabled`, creation/button flags (`112-118`) | per capture | Reset. |
| `_annotationToolbar.IsCompact`, `MainToolbarCornerRadius`, `ShowToolOptions`; `_captureToolbar` `"hidden"` class | per capture | Reset to defaults before applying the new options. A new window starts non-compact, visible and with tool options hidden. |
| `_workspaceOwnsScreenshot`, `_workspaceInitialized`, cursor-inserted flag (`119`) | per window/capture | Track separately. The workspace owns the current screenshot after `LoadWorkspaceImage`; the current request owns it only if load failed. |
| `_closing`, `_startupException` (`120-121`) | per capture | Reset; any startup exception discards the window. |
| `Title`, theme, width/height/position/DPI | per capture | Reapply. Discard the window if screen bounds or render scaling changed. |
| `Opened` event | subscribed in the request constructor (`146`) | Subscribe once in the parameterless constructor; `OnOpened` reads the current request. |
| `_captureToolbar.LayoutUpdated` | subscribed in `ResolveControls` (`338`), removed in `OnClosed` (`174`) | Keep subscribed for the window lifetime; remove only on real close. |
| VM `PropertyChanged` / `ToolSelectionRequested` (`371-372`) | per window | Subscribe per new VM, unsubscribe the old VM before disposing it. |
| `_editorWorkspace.AttachHostAnnotationToolbar` (`376`) | per window | Call once. It hooks toolbar events and is not idempotent. |
| `Helpers.LockCursorToWindow` (`143`) | per request constructor | Attach only for captures with `RegionCaptureOptions.ActiveMonitorMode`, and detach in `FinishCapture`/`OnClosed`. The helper currently only subscribes `Activated`, `Deactivated` and `Closed` (`Stohs.HelpersLib/Helpers/Helpers.cs:937-953`), so it needs a small `UnlockCursorFromWindow`/disposable counterpart for reuse. Do not call it unconditionally in the constructor: that would clip the cursor during normal full-desktop captures. |
| Overlay animation timer | started by visual-tree attach / selection state | Clearing selection/hover/crosshair before `Hide()` stops it. Verify that `Hide()` does not keep the timer alive. |

Ownership notes:

- `EditorView.LoadWorkspaceImage` (`EditorView.axaml.cs:950-975`) transfers the
  screenshot to `EditorCore.LoadImage`, which disposes the previous
  `SourceImage` (`EditorCore.cs:171-178`). Do not dispose the previous request's
  screenshot separately after a successful load.
- `InsertWorkspaceImageAnnotation` (`EditorView.axaml.cs:1726-1735`) gives the
  cursor bitmap to an `ImageAnnotation`, which owns and disposes it. Do not
  dispose `_request.CursorBitmap` again after insertion.
- `EditorView.DisposeWorkspace` (`EditorView.axaml.cs:1046-1068`) permanently
  sets `_workspaceDisposed = true`. It must only run on a real close, never on
  hide/reuse. On a real close, call it whenever the workspace was ever
  initialized (`_workspaceInitialized`), not only when the current request is
  workspace-owned; otherwise a failed capture before `LoadWorkspaceImage` could
  leave the previous workspace undisposed.

Async hazards that are specific to reuse:

- `LoadWindowRegionsAsync` (`543-576`) awaits `Task.Run` and then assigns
  `_windows`. A stale completion can populate the next capture's window list.
- `OnOpened` (`487-541`) awaits `Task.Delay(inputDelay)` and then enables
  keyboard input. A stale continuation can enable input for the next capture.
- `OnRegionPointerReleased` (`854-948`) awaits `WaitForPressUiaAsync`; a stale
  continuation can apply a selection to the next capture.
- `CompleteUiaControlListBuild` (`1504-1538`) posts back from a background UIA
  build. The current check is `_closing || _request == null`; after reuse both
  are false again for the next capture.

Use one `CancellationTokenSource` per capture and pass its token through these
paths, or add a monotonically increasing capture generation and check it after
every await and in every posted callback.

DPI hazard:

`ConfigureInitialPixelBounds` (`2534-2547`) deliberately sets `Position` once
while the HWND still has its small initial size, so Win32 selects the DPI of the
monitor at the virtual desktop origin. A reused hidden window already has its
old size and DPI. Gate reuse on the same `ScreenBounds` and the same
`Screens.ScreenFromPoint(...).Scaling`; otherwise discard and create a fresh
window. This preserves the current multi-monitor/DPI behavior.

### 3.2 NotificationWindow

| State | Current lifetime | Reset for reuse |
|---|---|---|
| `_config` (`66`) | per toast, disposed on close | Dispose and null on dismiss/load. |
| `_previewBitmap` (`67`) | per toast, disposed on close | Dispose and null; clear `PreviewImage.Source` and `Clip`. |
| `_durationTimer`, `_fadeTimer`, `_fadeStopwatch` (`63-65`) | per window | Stop/reset on load and dismiss. |
| `_durationEnded`, `_pointerInside` (`68-69`) | per toast | False. |
| `_isCardPressed`, `_isDragCandidate`, `_fileDragStarted`, `_isFileDragActive`, `_dragStart`, `_dragEvent` (`70-75`) | per toast | False/default/null. `LoadConfig` currently does not reset `_isFileDragActive`; add it. |
| `Opacity` | per toast | 1. |
| `ActionButtons.Children` | rebuilt per toast (`274-328`) | `BuildActionButtons` clears the children; old buttons become collectable. |
| `PreviewImage.Source/Clip`, card width/height, text visibility | per toast | Reapplied by `LoadPreview`/`ApplyContent`. |
| `Position` | per toast | `OnOpened`/`LoadConfig` posts `PositionWindow`. |
| `RequestedThemeVariant` | constructor | Update if the theme changed. |
| `_instance` (`61`) | static | Keep across dismiss. Clear only on a real close/shutdown. |

Events: `_durationTimer.Tick` and `_fadeTimer.Tick` are subscribed once in the
constructor (`85-87`); `NotificationCard.PointerEntered/Exited` once (`89-90`);
`Opened`/`Closed` once (`92-93`). Action-button handlers are attached to buttons
that are cleared per toast, so they do not accumulate.

### 3.3 EditorWindow

Option C is materially larger than A or B. The full reset surface:

| State | Current lifetime | Reset for reuse |
|---|---|---|
| `_options` (`39`, readonly) | per window | Make mutable or gate reuse on compatible `RememberWindowState`/window-state options. The new session's `MainViewModel` gets the new `ImageEditorOptions`; `_options` is only needed for window state/title. |
| `_viewModel` (`40`) | readonly, new per window, disposed on close | Make mutable. Recommended: new `MainViewModel` per session, reattached to `EditorView`; dispose the old VM after detach. |
| `_pendingFilePath`, `_allowClose` (`41-42`) | per window | Reset per session. |
| `DataContext`, `Content` | cleared on close (`91-97`) | Keep for the window lifetime; only clear on real close. |
| `EditorView`/`EditorCore`/history/annotations | disposed on close (`87`, `DisposeWorkspace`) | Keep. `CancelActiveInteractionOrSelection()`, clear annotations/history and load the new image per session; `DisposeWorkspace()` only on real close. |
| `EditorView` VM subscriptions | `AttachViewModel`/`DetachViewModel` (`EditorView.Subscriptions.cs:34-99`) | Add a `DataContextChanged` path (or an explicit `SetViewModel`) so a new VM attaches while the window is loaded; detach the old VM first. |
| Controllers (zoom/selection/input) | per view | Clear selection, cancel crop/clone, reset scroll offset (`EditorZoomController.ResetScrollViewerOffset`), reset cursor override, reset `_lastZoom`. |
| Toolbars (`EditorBuiltInToolbars`, `AnnotationToolbar`) | per view | Keep. Their DataContext follows the view model; do not re-hook toolbar events twice. `AnnotationToolbar.OnDataContextChanged` (`AnnotationToolbar.axaml.cs:235-238`) already swaps adapters. |
| `_workspaceDisposed`, `_isWorkspaceHostMode`, sync flags, pending versions (`EditorView.axaml.cs:73-83`) | per view | Reset. Never leave `_workspaceDisposed = true` on a reused view. |
| Effect panel/cache, easter eggs | per view | `ClearEffectPreviewCache`, close effects panel, stop easter eggs before hiding. |
| Window width/height/state | per window | `ApplySavedWindowState` per session, `SaveWindowState` on session end. |
| `CloseRequested` subscription | per VM | Subscribe per session; unsubscribe before disposing the VM. |
| `Closed` event | per session | Replace with a `SessionEnded` event/task; `Closed` only fires on a real close. |
| Dirty/TaskResult/FilePath/Zoom/Background/Effects/Modal/Recent files | per session | A new VM per session gives clean defaults and preserves the current per-open behavior. |

The unsaved-changes flow is the highest-risk part. `OnClosing` currently cancels
the close and calls `RequestClose(ignoreModal: true)`, which may open the
save/discard/cancel confirmation (`MainViewModel.cs:171-193`). Reuse must run
that same flow and only hide the window after `CloseRequested` fires. If the
user cancels the dialog, the session stays open.

## 4. Options

### Option summary

| Option | What is reused | Expected gen2 reduction | Risk | Effort | Verdict |
|---|---|---|---:|---|---|
| A1 | Window + `EditorView` + one `MainViewModel` | 55-75 MB/cycle | Medium (tool/option state drift) | 1-2 days | Not recommended |
| A2 | Window + `EditorView`; new VM per capture | 55-75 MB/cycle | Medium | 1.5-2.5 days | **Recommended primary** |
| B | One `NotificationWindow` | 3-10 MB/cycle | Low | 1-2 hours | Land first/companion |
| C | One `EditorWindow` + `EditorView` | 8-15 MB/cycle | High | 3-5 days | Later, only if needed |
| D1 | Styles/brush caching | 1-3 MB/cycle | Low | 0.5 day | Companion |
| D2 | Full-screen capture buffer pool | Native only | Medium | 1-2 days | Optional |
| D3 | Task thumbnail cap | Live heap ~5 MB/cycle | Low/medium | 0.5 day | Optional |
| D4 | Lazy `EditorView` for annotation-free captures | 50-70 MB/cycle (annotation-free) | Medium-high | 2-3 days | Fallback if A fails |

### Option A: reuse one hidden RegionCaptureWindow (recommended primary)

Two variants:

- **A1 - keep one `MainViewModel` for the window lifetime.** Fewer files touched,
  but tool state (active tool, colors, stroke width), options and dirty state
  persist across captures. That is a behavior change and needs a broad reset
  method on `MainViewModel`.
- **A2 - keep the window + `EditorView`, create a new `MainViewModel` per
  capture and reattach it.** This preserves the current per-capture defaults and
  options while reusing the expensive visual tree. Recommended.

#### A2 design

1. Split `RegionCaptureWindow` initialization:
   - `EnsureInitialized()` (once): `ResolveControls`, subscribe
     `_captureToolbar.LayoutUpdated`, subscribe `Opened`, call
     `InitializeRegionResizeNodes`, and call `AttachHostAnnotationToolbar` once.
     Cursor locking is not part of this one-time setup: attach it per capture
     only when `ActiveMonitorMode` is true, and detach it in `FinishCapture`
     (add an unlock/disposable counterpart to
     `Helpers.LockCursorToWindow`).
   - `BeginCapture(AvaloniaRegionCaptureRequest request)` (per capture): create a
     new `MainViewModel(request.ImageEditorOptions)`, set the `EditorView`
     DataContext, set the host toolbar DataContext to the new
     `ToolbarAdapter`, subscribe the new VM events, reset all per-capture state,
     apply capture options/dimensions, and assign a new
     `TaskCompletionSource`.
   - `CaptureAsync(request)` = `BeginCapture` + `ConfigureInitialPixelBounds` +
     `Show()` + return the TCS task. If Avalonia does not re-raise `Opened` on a
     second `Show()`, call the open-capture logic (`OpenCaptureAsync`) explicitly
     after `Show()` instead of relying on the event.
   - `FinishCapture()` = cancel the capture token, clear the overlay selection/
     hover/crosshair, hide the window, complete the TCS. Do not call `Close()`.
   - `TryReleaseForReuse()` returns false if the window was closed, a startup
     exception occurred, the capture token is still active, or the screen/DPI
     gate failed.
   - `DisposePooled()` calls `Close()` (and the real-close path runs the
     cleanup). If the window was never shown, ensure the close path still runs
     the cleanup (or dispose the window content directly). A user-initiated
     Alt+F4 close can be allowed to close and discard the instance; no
     `OnClosing` guard is required for the minimal design.
   - `OnClosed` remains the real-close path: dispose the workspace and current
     VM, detach events, dispose bitmaps, complete the TCS if it is still
     pending.
2. Add a `DataContextChanged` hook in `EditorView` (or an internal
   `SetViewModel(MainViewModel)` method) that detaches the old VM, sets the new
   DataContext, calls `AttachViewModel(newVm)`, sets
   `_editorCore.ActiveTool = newVm.ActiveTool`, initializes zoom/cursor, and
   leaves image loading to `LoadWorkspaceImage`. Guard `_workspaceDisposed` so a
   real-closed view does not reattach. This is also the reusable primitive for
   Option C.
3. Pool in `RegionCaptureIntegration`:
   - One static idle slot, `RegionCaptureWindow? _idleWindow`.
   - Acquire: take the idle window if present, otherwise `new
     RegionCaptureWindow()`.
   - Release after the capture task completes: if `TryReleaseForReuse()` is true,
     keep it in the idle slot; otherwise `DisposePooled()`.
   - If a second capture starts while the first is busy, the idle slot is empty,
     so a new window is created. This preserves current concurrency behavior.
   - If release finds the idle slot already occupied, dispose the extra window.
   - Exception cleanup: the current integration disposes the request bitmaps when
     `window == null || !window.IsVisible` (`RegionCaptureIntegration.cs:83-88`).
     That test is wrong for a hidden reused window that already owns the
     screenshot. Expose a `HasTakenOwnership`/`OwnsRequest` flag (or let the
     window's real-close path dispose the request) and use that instead.
   - Optional: a 60 s `DispatcherTimer` that disposes the idle window and
     releases its last screenshot/canvas. The 10 s benchmark settle keeps the
     window; a long idle returns the memory.

   Sketch (all calls stay on the UI thread):

   ```csharp
   private static RegionCaptureWindow? _idleWindow;

   // inside the Dispatcher.UIThread.Post callback
   RegionCaptureWindow window = _idleWindow ?? new RegionCaptureWindow();
   _idleWindow = null;
   try
   {
       completion.TrySetResult(await window.CaptureAsync(request));
   }
   catch (Exception ex)
   {
       completion.TrySetException(ex);
   }
   finally
   {
       if (window.TryReleaseForReuse())
       {
           if (_idleWindow == null) _idleWindow = window;
           else window.DisposePooled();
       }
       else
       {
           window.DisposePooled();
       }
   }
   ```
4. Reset order for `BeginCapture`:
   - Cancel/clear UIA builds and press-UIA; increment the capture generation or
     create a new linked CTS.
   - Clear `_windows`, `_regions`, hover/selected candidates, interaction,
     resize node, points, rectangles, toolbar anchors, drag flags, keyboard/
     creation/button flags.
   - Clear overlay selection/hover/regions/crosshair, hide resize nodes,
     magnifier and info panels; call
     `_editorWorkspace.CancelActiveInteractionOrSelection()` before detaching
     the old VM.
   - Detach old VM events; create/attach new VM; swap toolbar adapter; dispose
     the previous VM after it is detached.
   - Apply request dimensions, overlay options, magnifier shape/visibility,
     toolbar items, annotation visibility/compactness, title/theme.
   - Set `_workspaceOwnsScreenshot = false`, `_workspaceInitialized` unchanged,
     `_closing = false`, `_startupException = null`, `_pendingResult = null`.
   - On `OnOpened`: `LoadWorkspaceImage`, insert cursor annotation, activate/
     focus, start window-region detection with the capture token, delay with the
     token, then enable keyboard input.
5. Async hardening:
   - Add `CancellationTokenSource _captureCts`; cancel and dispose it in
     `FinishCapture` and `OnClosed`.
   - Pass the token to `Task.Run` in `LoadWindowRegionsAsync`, to
     `Task.Delay` in `OnOpened`, and to `WaitForPressUiaAsync`'s delay.
   - Add `UiaCacheBuildState.Generation` (or link its CTS to `_captureCts`) and
     ignore completions from an older generation.
   - After every `await`, check `token.IsCancellationRequested` before touching
     window state.
6. DPI/screen gate:
   - Store `_lastScreenBounds` and `_lastScaling` after a successful capture.
   - In `TryReleaseForReuse`, return false if the new request's bounds/scaling
     differ. This avoids the Win32 DPI caveat in
     `ConfigureInitialPixelBounds` (`2534-2547`).
7. Rollout switch:
   - For the prototype, an internal switch
     (`RegionCaptureWindowReuseEnabled`, optionally overridable through an
     environment variable such as `STOHS_REGION_WINDOW_REUSE=1`) keeps the old
     path available for A/B measurement. Default it off for the prototype and
     on after validation; remove the switch once the pooled path has shipped.
     Do not add a user-facing setting.
   - Log create/reuse/discard events through `DebugHelper` so the benchmark
     artifacts can prove the path was exercised.

#### Expected reduction

The capture batch is ~82-83 MB gen2 per cycle. The `RegionCaptureWindow` tree is
the dominant part. Reusing 9 of 10 windows should remove roughly 55-75 MB of
gen2 growth per cycle. Expected cycle-3 10 s gen2: about 180-240 MB (from
306.69 MB). The hidden window retains one visual tree plus its last screenshot
and canvas bitmap (roughly 20-25 MB native/managed); this is a fixed retention,
not per-use garbage.

#### Risk

Medium. The main risks and mitigations:

| Risk | Mitigation |
|---|---|
| Stale `LoadWindowRegionsAsync`/press-UIA/input-delay continuation touches the next capture | Per-capture `CancellationTokenSource` + generation check after every await |
| Stale UIA build posts a result into the next capture | Generation field on `UiaCacheBuildState`; ignore mismatches |
| Selection/annotation/region/toolbar state leaks | New `MainViewModel` per capture; explicit reset checklist; smoke test for annotation/multi-region/cancel |
| DPI/monitor change while the HWND keeps its old size | Discard on `ScreenBounds`/`RenderScaling` change |
| Hidden overlay animation timer keeps running | Clear selection/hover/regions/`ShowCursorCrosshair` before `Hide()`; CPU check |
| Shutdown with a hidden window | `ShutdownMode.OnExplicitShutdown`; real-close path disposes; test exit |
| Request bitmap double dispose or leak | `_workspaceOwnsScreenshot`/`_workspaceInitialized`/cursor-inserted flags; no `IsVisible` ownership checks |

A2 removes the largest state-drift risk (view-model tool state) by creating a
new VM per capture.

#### Test plan

- `tests/region-capture-smoke.ps1` (hover/click control capture, marching ants,
  magnifier, 300x200 drag, Escape cancel).
- New reuse smoke test (extend the existing script or add
  `tests/region-capture-reuse-smoke.ps1`):
  1. Two consecutive 300x200 captures at different positions; verify both PNG
     dimensions and content.
  2. Escape then capture; right-click cancel then capture.
  3. Draw an annotation, complete, then capture again; verify no annotation
     leaks into the second result.
  4. Multi-region: select two regions, complete, then capture one region; verify
     only the new region is used.
  5. Active-monitor mode twice.
  6. Cursor capture enabled twice; verify one cursor, not two.
  7. Toolbar drag then capture; verify saved position is used.
  8. Theme switch between captures.
  9. Monitor/DPI change between captures (manual or scripted display switch);
     verify the window is discarded and a fresh one is created.
- `tests/after-capture-copy-regression.ps1` and
  `tests/simplified-ui-smoke.ps1` for the surrounding task flow.
- Controlled benchmark:
  `artifacts/perf/round2/tools/benchmark.ps1 -OutDir artifacts/perf/window-reuse/after -Label window-reuse`
  (defaults: 3 cycles, 10 captures, 3 editors, 10 s settle). Compare
  `cycle3-10s` gen2, committed and working set.
- `dotnet-gcdump` after 3 cycles with a forced GC; verify exactly one live
  `RegionCaptureWindow`, one `EditorView`/`EditorCore` for capture, and no
  duplicate `AnnotationToolbar`/resize nodes.

#### Files and entry points

- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs`:
  constructors `123-147`, `CaptureAsync` `149-159`, `OnClosed` `161-212`,
  `ResolveControls` `330-350`, `InitializeCaptureWorkspace` `352-402`,
  `InitializeRegionResizeNodes` `449-462`, `OnOpened` `487-541`,
  `LoadWindowRegionsAsync` `543-576`, `Complete` `2329-2386`,
  `CancelCapture` `2419-2429`, `ConfigureInitialPixelBounds` `2534-2547`.
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureIntegration.cs`:
  `CaptureAsync` `53-94` (pool/acquire/release).
- `Stohs.ImageEditor/Presentation/Views/EditorView.axaml.cs`: `OnLoaded`
  `492-551`, `OnUnloaded` `553-563`, `LoadWorkspaceImage` `950-975`,
  `DisposeWorkspace` `1046-1068`; add the DataContextChanged/SetViewModel hook.
- `Stohs.ImageEditor/Presentation/Views/EditorView.Subscriptions.cs`:
  `AttachViewModel`/`DetachViewModel` `34-99`.
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs`:
  `OnAttachedToVisualTree`/`OnDetachedFromVisualTree` `412-475` (verify timer
  stops after clearing state).

### Option B: reuse one NotificationWindow

This is the smallest viable change. The class already has a static `_instance`;
it only needs to stop destroying it on every dismissal.

#### Design

1. Add `private void Dismiss()`:
   - stop `_durationTimer` and `_fadeTimer`, reset `_fadeStopwatch`;
   - reset `_durationEnded`, `_pointerInside`, `_isCardPressed`,
     `_isDragCandidate`, `_fileDragStarted`, `_isFileDragActive`, `_dragEvent`,
     `_dragStart`;
   - `Opacity = 1`;
   - `Hide()`;
   - dispose and null `_previewBitmap` and `_config`;
   - clear `PreviewImage.Source`/`Clip` and `ActionButtons.Children`.
2. Replace the `Close()` calls in `StartFade` (`395`), `OnFadeTick` (`413`),
   `OnCardPointerReleased` (`558`) and `OnActionButtonClick` (`575`) with
   `Dismiss()`.
3. Change `CloseActiveWindowAsync` (`135-143`) to call `Dismiss()` instead of
   `Close()`. This is the "hide the old toast before a new capture" path.
4. If Avalonia does not re-raise `Opened` on a second `Show()`, post
   `PositionWindow` and `UpdatePointerInside` from `Show` after `Show()` so a
   hidden toast still repositions correctly.
5. Keep `OnClosed` (`693-706`) as the real-close/shutdown path. It should still
   dispose any current config/preview and clear `_instance` if it is this
   instance.
6. Add `_isFileDragActive = false` to `LoadConfig`'s reset block (it currently
   resets the other pointer flags but not this one).
7. Optional: an internal `CreatedInstanceCount` counter or a debug log line so a
   test can assert that 10 toasts created only one window.

#### Expected reduction

The toast tree is small compared with the capture/editor trees. Reusing it
should save roughly 3-10 MB of gen2 per cycle (10 windows to 1), plus window/
compositor churn and toast show latency. It does not address the main 80+ MB
capture churn.

#### Risk

Low. The behavior is already singleton-shaped. The main edge cases are a
dismiss during an in-progress file drag, a click action that uses the config
after `Dismiss`, and shutdown closing the hidden window. `Dismiss` disposes the
config after the action path has copied the values it needs, matching the
current `Close()`-then-`ExecuteAction` order.

#### Test plan

- Show a toast, let it auto-hide, show another; verify the second appears at the
  correct position/size and the first is gone.
- Hover to pause the duration; move away; verify fade resumes.
- Left/right/middle click actions, action buttons, delete confirmation, file
  drag.
- Back-to-back toasts while one is visible (LoadConfig replace path).
- `CloseActiveWindowAsync` before a region capture; verify no stale toast and no
  exception.
- Multi-monitor placement and theme change.
- Shutdown with a hidden toast; verify the process exits.
- Optional assertion: one `NotificationWindow` instance across 10 toasts.

#### Files and entry points

- `Stohs/Presentation/Notification/NotificationWindow.cs`: `Show` `96-133`,
  `CloseActiveWindowAsync` `135-143`, `LoadConfig` `145-180`, `StartFade`
  `386-401`, `OnFadeTick` `403-420`, `OnCardPointerReleased` `537-561`,
  `OnActionButtonClick` `563-579`, `OnClosed` `693-706`.
- No change needed in `NotificationWindowConfig.cs`.

### Option C: keep a warm EditorWindow and reload a new workspace

This is the largest option. It can reuse the `EditorWindow` + `EditorView` +
toolbar visual tree, but the document/view-model/session lifecycle is much more
complex than A or B.

#### Design

1. Add a single idle `EditorWindow` slot in `ImageEditorIntegration`.
   `ShowEditorDialogCore` acquires it when no other editor session is active;
   otherwise it creates a normal one-off `EditorWindow` (preserves multi-editor
   behavior).
2. Add `EditorWindow.BeginSession(options, callbacks, ...)`:
   - set `_allowRealClose = false`;
   - apply saved window state;
   - create a new `MainViewModel(options)`, set `DataContext`, subscribe
     `CloseRequested`;
   - attach the new VM to the existing `EditorView` (same DataContextChanged/
     SetViewModel primitive as A2);
   - set the host flags (`ShowFileMenu`, `ShowTaskButtons`, `UseContinueWorkflow`,
     `ShowBottomToolbar`, `ShowStartScreen`, `SuppressAutoCopyImageToClipboard`,
     `IsSettingsPanelOpen`);
   - load the image or show the start screen;
   - `Show()` and activate.
3. Add `EditorWindow.EndSession()`:
   - run the normal `RequestClose(ignoreModal: true)` flow, including the dirty
     confirmation; only continue when `CloseRequested` fires;
   - capture `TaskResult` and the result bitmap;
   - save window state;
   - `Hide()`;
   - complete the session TCS/event;
   - release the document: detach and dispose the old VM, release the
     `EditorCore` source image/history/annotations and the canvas bitmap, but
     keep the visual tree (`EditorView`, controllers, toolbars) alive.
4. Add `EditorCore.ReleaseImage()` and `EditorView.ReleaseWorkspaceImage()`:
   - dispose `SourceImage`, clear annotations/history, reset `CanvasSize`;
   - dispose the `SKCanvasControl` backing bitmap;
   - do **not** set `_workspaceDisposed`; the next session re-initializes the
     canvas;
   - suppress or generation-guard the `ImageChanged`/`InvalidateRequested`
     callbacks so a release cannot post a stale render or `SyncImageDimensions`
     into the next session.
5. Replace the `window.Closed` handler in `ImageEditorIntegration` (`139-157`)
   with a `SessionEnded` event/task that carries the result. `Closed` remains
   the real-close/shutdown path.
6. `EditorWindow.OnClosed` (`83-98`) becomes the real-dispose path only:
   `DisposeWorkspace`, dispose the current VM, clear `DataContext`/`Content`.
   The reuse path never calls it.
7. Reset the `EditorView` controllers and caches per session:
   `CancelActiveInteractionOrSelection`, `ClearEffectPreviewCache`, close the
   effects panel, `ResetScrollViewerOffset`, reset `_lastZoom`, cursor override,
   `_pendingZoomToFit*`, `_pendingAutoCopyImageVersion`,
   `_isSyncingFromVM/ToVM`, `_skipNextCoreImageChanged`,
   `_lastOverlayCanvasRect`, `_lastOverlayCanvasZoom`, `_lastRenderScaling`,
   `_workspaceDisposed`, `_isWorkspaceHostMode`.
8. Keep `EditorWindow.OnClosing` behavior for the direct/standalone
   `Stohs.ImageEditor.App` path; only `ImageEditorIntegration` enables reuse
   mode. In reuse mode, allow a real close for application/OS shutdown
   (`WindowCloseReason.ApplicationShutdown`/`OSShutdown`); otherwise route the
   close through `EndSession`.

#### Expected reduction

The editor batch is ~18-20 MB gen2 per cycle. Reusing the visual tree should
save roughly 8-15 MB per cycle; image decode, preview copies, canvas work and
history remain. The hidden editor retains one visual tree (~6-8 MB managed) if
the document image is released on session end.

#### Risk

High. A missed reset can leak the previous document's annotations, history,
file path, dirty flag, background, effects or callbacks into the next session.
The dirty-close confirmation must not be bypassed. The `EditorView` VM
subscriptions and `EditorCore` event handlers are numerous, and the editor has
more user-visible state than the capture overlay. This should not be the first
change.

#### Test plan

- Open/close with a clean document; open/close with unsaved changes and test
  Save / Don't Save / Cancel.
- Task mode: Continue, ContinueNoSave, Cancel, `AutoCloseEditorOnTask`, and the
  `CloseAfterTaskActionIfEnabled` path.
- Copy, Save, Save As, Print, Pin, Upload callbacks; verify they target the
  current document only.
- Undo/redo, crop, cut-out, image replacement, new image, open image, start
  screen, background panel, effects panel, emoji/text tools.
- Multi-editor: open a second editor while the warm one is busy; verify the
  fallback creates a separate window and both results are correct.
- Window state remember/maximize, multi-monitor placement, theme.
- Result bitmap ownership: no disposed bitmap, no double dispose.
- Gcdump after 3 cycles: one live `EditorWindow`/`EditorView`; no old
  `MainViewModel`/document images retained.

#### Files and entry points

- `Stohs.ImageEditor/Integration/ImageEditorIntegration.cs`:
  `ShowEditorDialogCore` `99-164`, `SetupEvents` `166-275`.
- `Stohs.ImageEditor/Presentation/Views/EditorWindow.axaml.cs`: constructor
  `44-69`, `OnClosing` `71-81`, `OnClosed` `83-98`, `ApplySavedWindowState`
  `105-119`, `SaveWindowState` `126-151`, `LoadImage` `168-253`.
- `Stohs.ImageEditor/Presentation/Views/EditorView.axaml.cs`: `OnLoaded`
  `492-551`, `OnUnloaded` `553-563`, `LoadWorkspaceImage` `950-975`,
  `DisposeWorkspace` `1046-1068`.
- `Stohs.ImageEditor/Presentation/Views/EditorView.Subscriptions.cs`:
  `AttachViewModel`/`DetachViewModel` `34-99`.
- `Stohs.ImageEditor/Presentation/ViewModels/MainViewModel.Lifetime.cs`:
  `Dispose` `33-71`.
- `Stohs.ImageEditor/Presentation/ViewModels/MainViewModel.cs`: constructor
  `855-909`, `RequestClose` `171-193`, `AttachEditorCore` `982-994`.
- `Stohs.ImageEditor/Core/Editor/EditorCore.cs`: `LoadImage` `171-178`,
  `ClearAll` `571-595`, `Dispose` `1576+` (add `ReleaseImage`).
- `Stohs/TaskHelpers.cs`: `AnnotateImageModern` `1423-1511`.

### Option D: lower-risk churn reductions (fallback / companion)

These do not require window reuse. They are useful if A or C is rejected, and
some can be combined with A.

| Option | Change | Expected gen2 reduction | Risk | Effort |
|---|---|---:|---|---|
| D1 | Move `RegionCaptureWindow.axaml` `Window.Styles` (`16-48`) to app-level styles; cache `SolidColorBrush`/`EllipseGeometry` in `NotificationWindow.ApplyContent` (`233-272`) and `ApplyMagnifierShape` (`404-447`). | 1-3 MB/cycle | Low | 0.5 day |
| D2 | Pool the full-screen capture buffer (`Screenshot.CaptureFullscreen` `54-59`, `CaptureActiveMonitor` `106-111`, `WindowsImageInterop.Capture` `76-93`). Add a destination-buffer overload and return buffers to a pool instead of disposing them. | Native only; little or no gen2 reduction | Medium (ownership) | 1-2 days |
| D3 | Cap completed-task thumbnails / release `WorkerTask.Image` after the toast/thumbnail is created (`TaskManager.cs:333-351`, `WorkerTask.cs:329`, `WorkerTask.Dispose` `1259-1272`). | Live heap ~5 MB/cycle; not the 300 MB gen2 high-water | Low/medium (product behavior) | 0.5 day |
| D4 | Lazily create the `EditorView` only when annotations are actually used. Render the screenshot with a lightweight image host for region-only captures; create `EditorView` on first annotation-tool activation. | Potentially 50-70 MB/cycle for annotation-free captures | Medium-high (rendering/annotation timing) | 2-3 days |

D4 is the only D option that could approach A's benefit, but it changes the
rendering path and the first-annotation latency. Keep it as a fallback if A
fails its correctness gate.

D test plans:

- **D1:** compare capture toolbar/notification screenshots before/after; switch
  themes and verify no style leakage into other windows; verify brush/geometry
  caches are keyed by size/color.
- **D2:** run 10 consecutive full-screen captures; compare output pixels with
  the current path; verify no buffer is returned to the pool while the editor
  or toast still owns it; measure private bytes/native high-water.
- **D3:** load a task list with 100+ completed tasks; verify thumbnails still
  render, images are released after the toast/thumbnail, no use-after-dispose,
  and the cap is product-approved.
- **D4:** compare annotation-free captures (pixels, magnifier, selection,
  toolbar) with annotation captures; verify the first annotation-tool
  activation creates a correct workspace and measure the activation hitch;
  verify multi-region and cursor captures.

## 5. Recommendation and first step

### Recommended first step

**First step: implement Option A2 behind the internal reuse switch.** The
go/no-go below is the gate for this step. Option B is an optional 30-line
companion that can land before or with A2; it is not a prerequisite and its
absence does not change the gate.

Order:

1. (Optional, 1-2 hours) Land Option B; it validates the hide-and-reset
   pattern and removes the toast churn.
2. Implement A2. Keep the old `new RegionCaptureWindow(request)` path as the
   fallback when the pool is empty or `TryReleaseForReuse()` is false.
3. Re-run the 3-cycle benchmark and the reuse smoke test.
4. Only if the editor portion is still a meaningful part of the high-water,
   evaluate Option C. Do not start C before A is measured.

### Go/no-go criterion

**Correctness gate (must pass before any memory claim):**

- All existing region-capture, after-capture-copy and simplified-UI smoke tests
  pass.
- New reuse smoke: 10/10 consecutive captures produce the correct dimensions
  and content; Escape-cancel then capture, right-click-cancel then capture,
  annotation-then-capture, multi-region-then-single-region, active-monitor,
  cursor capture, toolbar position and theme all pass.
- No stale UIA result, no duplicate resize nodes/toolbar items, no annotation
  or selection from the previous capture, no window that fails to appear or
  activate.
- App exits cleanly with a hidden reused window.

**Memory gate:**

- Target cycle-3 10 s gen2 ≤ **220 MB**; minimum go threshold ≤ **240 MB**
  (from 306.69 MB), and per-cycle gen2 growth ≤ **60 MB** (from ~99 MB).
- Cycle-3 10 s working set ≤ **560 MB** (from 634.8 MB).
- If Option B is also enabled, target cycle-3 10 s gen2 ≤ **225 MB**.
- Run the benchmark twice and use the per-cycle gen2 slope as the primary
  signal; the absolute 10 s point depends on GC timing.

**No-go:**

- Any correctness failure above, or a gen2 reduction below **40 MB/cycle**.
  In that case keep the A2 refactor behind the disabled switch, ship Option B +
  D1/D3, and do not proceed to Option C.

**Rollout / rollback:**

- The pool is isolated in `RegionCaptureIntegration`; disabling the switch
  restores the current one-window-per-capture behavior without touching the
  capture/editor semantics.
- Log create/reuse/discard counts. If the reset path throws, dispose the window,
  log the exception, and create a fresh one for the next capture.
- The optional 60 s idle trim returns the hidden window's screenshot/canvas and
  visual tree when the app is idle, so the fixed retention is not permanent.

## 6. Open questions to verify during the spike

1. Does Avalonia `Window.Hide()` keep the visual tree loaded, or does it raise
   `Unloaded`? If it unloads, `EditorView.OnUnloaded`/`OnLoaded` already detach/
   reattach the VM, which is compatible with A2/C but must be tested.
2. Does `Window.Opened` fire on every `Show()` after `Hide()` for both the
   capture and toast windows? If not, call the open-capture logic explicitly
   after `Show()` and position the toast explicitly in `LoadConfig`/`Show`.
3. Does `Show()` after `Hide()` preserve `RenderScaling` and DPI on the same
   monitor? The proposed gate discards the window on any screen/scaling change,
   so this is a fallback question rather than a blocker.
4. Does `RegionSelectionOverlay`'s 16 ms timer stop after clearing selection/
   hover/crosshair and hiding? Verify with a CPU sample of an idle hidden window.
5. Does `NotificationWindow.Show()` after `Hide()` with `SizeToContent` and
   transparent/topmost windows reposition correctly on every monitor?
6. Does `Application.Current.Shutdown()` close hidden reused windows under
   `ShutdownMode.OnExplicitShutdown`? Test the exit path.
7. Does `Helpers.LockCursorToWindow`'s `Deactivated` handler fire on `Hide()` in
   active-monitor mode, releasing `ClipCursor`?
8. Does a new `MainViewModel` per region capture add measurable latency or
   allocations compared with the visual tree? Measure capture open time.
9. Does `EditorView` DataContextChanged reliably attach/detach the VM while the
   control is loaded, including the toolbar adapter and core history state?
10. Does `EditorCore.ReleaseImage()` leave the core reusable for the next
    session (canvas, controllers, history) without a `DisposeWorkspace()`?
11. Does `Window.Close()` on the hidden toast during shutdown still run
    `OnClosed` and dispose the current config?

## Appendix: measurement commands

Build (not run by this investigation):

```powershell
dotnet build Stohs.sln -c Release -p:Platform=x64
```

Controlled 3-cycle benchmark:

```powershell
$env:STOHS_REGION_WINDOW_REUSE = '1'
pwsh artifacts/perf/round2/tools/benchmark.ps1 `
  -OutDir artifacts/perf/window-reuse/after `
  -Label window-reuse `
  -MainFormPosition '388, 165'
```

For the baseline/A-B run, unset `STOHS_REGION_WINDOW_REUSE` (or set it to `0`)
so the current one-window-per-capture path is used.

Defaults are 3 cycles, 10 captures/cycle, 3 editors/cycle, 60 s fresh idle and
10 s settle. Compare the `cycle3-10s` rows in `samples.csv`/`analysis.txt`.
Pin `-MainFormPosition` to the same value used for the baseline (the round-2
before run used `388, 165`) and keep the main window clear of the
`(300,300)-(600,500)` capture region, otherwise capture content and thumbnail
work differ between runs.

To attribute the savings, run variants with `-EditorsPerCycle 0` (capture-only)
and with `ShowToastNotificationAfterTaskCompleted=false` in the capture config
(capture without toasts). The capture-batch gen2 delta then isolates the
`RegionCaptureWindow` and toast contributions respectively.

Useful counters:

```powershell
dotnet-counters collect --process-id <pid> --counters System.Runtime --format csv
dotnet-gcdump collect --process-id <pid> --output artifacts/perf/window-reuse/final.gcdump
```

For the live-object check, force a GC before the gcdump and verify one
`RegionCaptureWindow`, one capture `EditorView`/`EditorCore`, one
`NotificationWindow`, and no old `MainViewModel`/document images.
