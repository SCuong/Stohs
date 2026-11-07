# Region Capture Scope Audit

**Date:** 2026-11-07
**Repository:** `V:\repos\Stohs`
**Baseline:** `88c10f9` — `Update feature parity after additional UI verification`
**Working tree:** uncommitted feature change; this audit did not commit or modify source
**Final snapshot:**
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs` — SHA256 `8B90677345FC1B99A17451DF5B00F34493CB23DECC0B733E19EEE907C9BD9768` (2026-11-07 10:14:01)
- `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs` — SHA256 `8476B601E68B9D0F64EB38F71105C6DA2C00C2380B16455852F4F23F93743C6C` (2026-11-07 10:12:48)

> Audit note: the working tree was being actively edited while this audit ran. The hashes above identify the exact snapshot reviewed. An intermediate snapshot briefly failed to compile with `CS7036` (missing `CancellationToken` argument) while the caller was mid-update; the final snapshot below builds cleanly. This is not a finding against the final state.
>
> **Post-audit resolution:** R1 (stale UIA hover after selection), R2 (CTS
> disposal race) and the fast-click top-level selection were fixed before merge.
> A press-time query plus a release wait now selects the control even for a quick
> click; the UIA result also re-checks `hoverBlocked`. Native child HWNDs are
> intentionally left on the native path to match v21. See
> [`region-capture-verification.md`](region-capture-verification.md).
>
> **Rendering/interaction follow-up:** the change now also touches
> `RegionSelectionOverlay.cs` (black/white marching ants, 200 ms hover morph,
> static selection underlay) and `MagnifierPixelGrid.cs` (v21 light-blue
> crosshair). Both files are part of the Region Capture experience and remain in
> scope. The per-pointer UIA query was replaced by a per-window control-list cache;
> see [`region-capture-uia-cache-review.md`](region-capture-uia-cache-review.md)
> and [`region-capture-v21-rendering.md`](region-capture-v21-rendering.md).

## Scope verdict

**Scope: PASS.** The change set is confined to Region Capture hover/click/drag. No out-of-scope modules, XAML/toolbar layout, annotation toolbar, image editor/photo editor/image effects, upload/task/settings code, or unrelated projects are modified.

**Behavior: PASS WITH FOLLOW-UPS.** The feature is correctly gated, has a fallback, and does not mutate the selection during a drag. The async UIA refinement has two concrete robustness issues worth fixing before merge: a stale-result path that can re-enable hover after a selection, and immediate `CancellationTokenSource` disposal racing with a just-started task. A fast click can also select the top-level window instead of the control because UIA refinement is asynchronous.

## 1. Files changed and why each is in scope

| File | Status | Scope rationale |
|---|---|---|
| `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs` | Modified (`+194 / -4`) | Region Capture hover pipeline only: UIA refinement state, async request/cancel/cache, and lifecycle cleanup. The existing `UpdateHover` logic is extracted into `ApplyHoverCandidate` without changing the rectangle math. No toolbar, annotation, or editor behavior changed. |
| `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs` | New, untracked (229 lines) | UI Automation helper used only by Region Capture hover. It finds the deepest control under the cursor and returns a `SimpleWindowInfo`; it has no callers outside `RegionCaptureWindow`. |
| `Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj` | Modified (`+5`) | Adds the `Microsoft.WindowsDesktop.App` framework reference so the library can compile against `System.Windows.Automation` (`UIAutomationClient`/`UIAutomationTypes`). No target-framework or output-type change. |

`git diff --stat` shows only two files because `UiAutomationControlDetector.cs` is untracked. The complete change set is the three files above. `git status --short` confirms there are no other tracked or untracked source changes.

The audit document itself (`docs/region-capture-scope-audit.md`) is the only additional file and was created at the user's request.

## 2. Out-of-scope changes

**None found.**

Specifically, there are no changes to:

- Region Capture XAML/UI/toolbar layout or the annotation toolbar.
- Image editor, photo editor, or image effects.
- Upload, task, or settings modules.
- Other projects beyond the one framework reference needed for UIA detection.
- `RegionCaptureOptions` defaults or existing settings.
- Existing behavior unrelated to hover/click/drag.

The two lifecycle additions in `RegionCaptureWindow.axaml.cs` (`CancelUiaHover()` in `OnClosed` and in `ActivateAnnotationTool`) are cleanup for the new async hover query, so they are in scope.

## 3. Project-file check

Only the following project change exists:

```xml
<ItemGroup>
  <!-- UI Automation is used to detect Avalonia/WPF/WinUI controls for the
       region capture hover, because those controls are not native HWNDs. -->
  <FrameworkReference Include="Microsoft.WindowsDesktop.App" />
</ItemGroup>
```

Verified:

- `TargetFramework` remains `net10.0-windows`.
- `OutputType` remains `Library`.
- No package reference, version, project reference, or build-property change.
- `Microsoft.WindowsDesktop.App` is the standard framework reference that supplies `UIAutomationClient` and `UIAutomationTypes`.
- `Stohs.HelpersLib` already has the same `FrameworkReference`, so the main `Stohs` app already carried the WindowsDesktop shared framework transitively. The addition does not create a new runtime requirement for the main app. A standalone consumer of `Stohs.ScreenCaptureLib` now explicitly requires the WindowsDesktop shared framework; the library is already Windows-only (`net10.0-windows`).
- Both `Stohs.ScreenCaptureLib` and the main `Stohs` app build with 0 warnings and 0 errors.

## 4. Options and settings check

`RegionCaptureOptions.cs` and `TaskSettingsPageBuilder.cs` have zero diff.

Existing defaults remain unchanged:

| Option | Value |
|---|---|
| `QuickCapture` | `true` |
| `MultiRegionMode` | `false` |
| `DetectWindows` | `true` |
| `DetectControls` | `true` |
| `RegionCaptureActionRightClick` | `RemoveShapeCancelCapture` |
| `RegionCaptureActionMiddleClick` | `SwapToolType` |
| `RegionCaptureActionX1Click` | `CaptureFullscreen` |
| `RegionCaptureActionX2Click` | `CaptureActiveMonitor` |

The settings UI still binds `DetectControls` under `DetectWindows` (`BindEnabled(detectControls, detectWindows)`), still disables `QuickCapture` in multi-region mode, and still exposes the same mouse-action options. Multi-region logic is untouched.

## 5. Behavioral verification

### 5.1 UIA does not run when `DetectControls` is false

`UpdateHover` only enters the UIA branch when `_request.RegionCaptureOptions.DetectControls` is true (`RegionCaptureWindow.axaml.cs:1245`). When false:

- `UiAutomationControlDetector.FindControl` is never called.
- `_windows` is still built with `IncludeChildWindows = DetectControls` (`:544`), so the native path is unchanged.
- `ApplyHoverCandidate` receives the native candidate exactly as before.

### 5.2 UIA is effectively unavailable when `DetectWindows` is false

`LoadWindowRegionsAsync` returns early when `DetectWindows` is false (`:534`), so `_windows` stays empty, `UpdateHover` finds no candidate, and no UIA request starts. The settings UI prevents `DetectControls` from being enabled without `DetectWindows`. If a caller sets `DetectWindows = false` and `DetectControls = true` programmatically, UIA will not run; this is consistent with "also detect controls inside windows" semantics, but worth documenting.

### 5.3 Manual drag is preserved and the selection rectangle is not overwritten

- `UpdateHover` early-returns whenever `_interaction != RegionInteraction.None` (`:1228-1232`).
- `OnRegionPointerMoved` only calls `UpdateHover` for `RegionInteraction.None` (`:774-775`).
- Pressing on a valid hover starts `PendingHover`; moving at least 4 px switches to `Creating`, clears the pending selection, and starts a normal manual drag (`:778-785`).
- UIA refinement only writes `_regionOverlay.HoverRectangle` and `_hoverCandidate` through `ApplyHoverCandidate` (`:1294-1295`). It never writes `_regionOverlay.SelectionRectangle`.
- `ApplyUiaHover` refuses to apply while `_interaction != None` (`:1391`).

**Conclusion:** an active drag or the selected rectangle cannot be overwritten by hover. A stale async result can still set hover state *after* a selection exists (see risk R1), but it does not change the selection rectangle itself.

### 5.4 Click and quick-capture behavior

- Pressing on a valid hover selects the hovered rectangle and enters `PendingHover` (`:720-727`).
- Releasing without moving keeps the selection; `QuickCapture` then completes the capture (`:856-859`).
- Dragging beyond the 4 px threshold converts the gesture into a manual creation, so click-to-select and drag-to-draw coexist.

### 5.5 UIA failure fallback

`UiAutomationControlDetector.FindControl` catches:

- `OperationCanceledException`
- `ElementNotAvailableException`
- any other `Exception` (logged via `DebugHelper`)

and returns `null`. The caller uses `control ?? topLevel`, so the native top-level window remains highlighted. The async task also catches and logs unexpected exceptions. The top-level highlight is shown immediately before the UIA result arrives, so a failed or slow provider degrades to the old behavior rather than leaving no hover.

### 5.6 Async lifecycle and UI-thread safety

- The request/cancel/apply state is read and written on the UI thread.
- The background task only uses immutable captures (`topLevel`, `screenX`, `screenY`, `point`, `version`, `token`) and the static helper.
- `ApplyUiaHover` is marshaled back with `Dispatcher.UIThread.InvokeAsync`.
- `CancelUiaHover` is called on window close (`:168`) and when switching to an annotation tool (`:623`).
- A version counter and a per-request `CancellationTokenSource` discard older results.
- `ApplyUiaHover` revalidates that the pointer is still within 4 px of the query point, that the top-level handle is still under the cursor, and that `_windows` still maps the point to the same top-level window.

## 6. Threading and race risks

### R1 — Stale UIA result can re-enable hover after a selection (medium-low)

`ApplyUiaHover` checks `_closing`, `_request`, `_regionToolActive`, and `_interaction`, but it does **not** re-check the same `hoverBlocked` condition used by `UpdateHover`:

```csharp
bool hoverBlocked = IsMultiRegionMode ? IsPointInAnyRegion(imagePoint) : HasValidSelection();
```

A UIA query started before a click can complete after the click has selected a region. Because `_interaction` is back to `None`, the result is applied and sets `_hoverCandidate`/`HoverRectangle` even though a selection exists. In single-region mode the hover overlay is hidden (`ShowHoverWithSelection` is only true in multi-region mode), so the practical impact is limited: the next pointer move calls `UpdateHover`, sees `HasValidSelection()`, and clears it. In multi-region mode the stale hover may be visible around the active selection. It is still an inconsistency with the intended "no hover while a selection is active" rule.

**Recommendation:** apply the same `hoverBlocked` guard in `ApplyUiaHover` before writing hover state, and call `CancelUiaHover()` when a pointer press starts a selection/drag (or whenever `SetInteraction` moves away from `None`). A simple place is the top of `OnRegionPointerPressed` and the blocked branch of `UpdateHover`.

### R2 — Immediate `CancellationTokenSource.Dispose()` can race with a just-started task (medium-low)

`CancelUiaHover` calls `Cancel()` and immediately `Dispose()` (`:1428-1429`). If the previous task has been scheduled but has not yet reached `Task.Delay(40, token)`, the delay's token registration can run against a disposed source and throw `ObjectDisposedException`. The task's outer `catch (Exception)` catches and logs it, so this is not a crash, but rapid pointer movement can produce avoidable exception-log noise.

**Recommendation:** cancel in `CancelUiaHover`, but let the task dispose its own `CancellationTokenSource` in a `finally` block after it finishes, or keep the source alive until the task completes. Do not dispose a source that an in-flight task may still register against.

### R3 — UIA calls can block and abandoned queries can accumulate (medium-low)

`FindControl` is synchronous and checks the cancellation token only between tree operations. A slow or hung accessibility provider can block inside `AutomationElement.FromHandle`, `GetFirstChild`, `GetNextSibling`, or property reads. The UI stays responsive because the query runs on a thread-pool thread, but moving across several windows while a query is blocked can leave multiple abandoned tasks running until the COM calls return.

**Recommendation:** serialize UIA queries with a single-flight/latest-wins worker, add a bounded timeout around the UIA work, and prefer `AutomationElement.FromPoint` over a full tree walk. `FromPoint` both reduces work and improves accuracy. A `CacheRequest` can also batch property reads.

### R4 — Fast click can select the top-level window instead of the control (medium-low, behavior)

The async path deliberately shows the native top-level window immediately, then debounces for 40 ms before starting UIA. If the user clicks before the refined result arrives, the click selects the top-level window, not the control. `ApplyUiaHover` refuses to apply during `PendingHover`, so even a result that arrives between press and release is ignored. ShareX 21's native child-window enumeration was effectively immediate, so this is a perceptible difference for fast clicks.

**Recommendation:** if exact click feel matters, allow `ApplyUiaHover` to update a `PendingHover` selection when the pointer has not moved and the result is for the same point, or refine the selection on release using a cached result for that point. Reducing the debounce also helps but increases UIA traffic. This is a tuning/UX decision rather than a correctness defect.

### R5 — Tree-walk selection is first-containing, not topmost (low)

The helper descends by taking the first child whose bounding rectangle contains the point. Overlapping controls, popups, or unusual provider trees can produce a control that is not the topmost element under the cursor.

**Recommendation:** start with `AutomationElement.FromPoint(new System.Windows.Point(x, y))`, verify the element belongs to the hovered top-level window, then walk ancestors for the preferred interactive container.

### R6 — One-entry, 500 ms cache can be stale (low)

`TryGetCachedHover` caches one control rectangle keyed by top-level handle, query point, and a 500 ms timestamp. If the window moves, resizes, or its UI changes within that window, the old rectangle can be reused briefly.

**Recommendation:** acceptable for hover; optionally invalidate the cache when `_windows` is refreshed or when the top-level window rectangle changes.

### R7 — `DetectControls` without `DetectWindows` is a no-op (low)

As noted in 5.2, a programmatic combination of `DetectWindows = false` and `DetectControls = true` will not run UIA because `_windows` is empty. The settings UI prevents this, but external callers could hit it. Document the dependency or make the UIA path independent of `_windows` if that combination is meant to be supported.

## 7. Build and verification results

Commands run from `V:\repos\Stohs`:

```text
dotnet build Stohs.ScreenCaptureLib\Stohs.ScreenCaptureLib.csproj -nologo -v:minimal --no-restore
  Build succeeded. 0 Warning(s), 0 Error(s)

dotnet build Stohs\Stohs.csproj -nologo -v:minimal --no-restore
  Build succeeded. 0 Warning(s), 0 Error(s)

git diff --check
  clean
```

No tests were added or changed. There is no existing Region Capture/UIA test coverage in `tests/`.

## 8. Recommendations before merge

1. **Fix R1:** re-check `hoverBlocked` in `ApplyUiaHover`, and cancel pending UIA work when a selection/drag begins.
2. **Fix R2:** do not dispose the `CancellationTokenSource` while its task can still register against it; dispose in the task's `finally`.
3. **Harden R3:** single-flight/latest-wins UIA worker, bounded timeout, and `AutomationElement.FromPoint`.
4. **Decide R4:** if fast-click parity with ShareX 21 matters, allow a same-point UIA result to refine a `PendingHover` selection before release, or refine on release.
5. **Manual test matrix:** quick capture on/off, multi-region on/off, `DetectControls` off, `DetectWindows` off, Avalonia/WPF/WinUI target, classic Win32 target with no UIA provider, high-DPI multi-monitor, slow/hung target app, click vs drag threshold, right-click cancel, and switching to the annotation toolbar while a query is pending.
6. **Optional hygiene:** the new `.cs` file is LF-only while `.gitattributes`/`.editorconfig` specify CRLF for `*.cs`; Git will normalize it on add, but converting it keeps the working tree consistent.

## 9. Final scope verdict

**No out-of-scope file or module was found.** The change is limited to Region Capture hover/click/drag, the new UIA helper, and the one framework reference needed to compile UIA. Options, settings, multi-region behavior, mouse actions, the annotation toolbar, the image editor, and the upload/task modules are untouched.

**Scope: PASS. Merge readiness: PASS WITH FOLLOW-UPS.** Address R1 and R2 before merge; R3 and R4 are recommended hardening/UX follow-ups. The final snapshot builds cleanly.
