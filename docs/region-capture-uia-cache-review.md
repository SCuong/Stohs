# Region capture UIA control-list cache review

## Scope and snapshot

Read-only review of the working tree in `V:\repos\Stohs` on 2026-11-07.

Files reviewed:

- `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs`
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs`
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs` (hover animation)
- Supporting code: `WindowsRectangleList.cs`, `SimpleWindowInfo.cs`, `RegionCaptureOptions.cs`

The tree was actively being edited: all three main files are modified in the working tree (`git status` shows `M` for each), and the cache implementation is uncommitted. Line numbers are from the snapshot read for this review and may have shifted. No build, unit test, or runtime test was run; this is static analysis. The existing `region-capture-verification.md` describes the earlier 40 ms-debounce implementation, not this cache.

> **Post-review resolution (final implementation):** H1 (offscreen/clipped
> bounds), H2 (smallest-target ranking), H3 (per-window cache storage decoupled
> from hover; concurrent builds), H4 (2 s watchdog, four-build limit, failed
> handle memory), H5 (client-area guard in hover, cache apply and press query;
> title-bar ancestor rejection), M2 (per-element exception isolation), M3
> (`IsComplete` + point-query fallback), M5 (weak reference in the background
> task, `_closing` set in `OnClosed`) and M6 (dispatcher callback guard) were
> addressed. The final build and the region-capture/ui smoke tests pass. The
> remaining items are follow-ups, not blockers; see
> [`region-capture-verification.md`](region-capture-verification.md).

## Verdict

The architecture is sound: build a per-top-level-window list once, hit-test it locally on pointer moves, show the native client/window rectangle until the list is ready, and keep a press-time point query for fast clicks. The cache-hit path is cheap and does not touch UIA.

The main problems are:

1. **Cache lifetime is coupled to hover state.** `ClearHover()` and switching to another window cancel a build and bump the version, so a completed list can be discarded and never stored. Moving between windows can starve every build; first hover per window is never reliably warmed.
2. **Offscreen elements are not filtered.** The design says offscreen elements are skipped, but `BuildControlList` never reads `IsOffscreen`; hidden/virtualized elements can win hit-testing.
3. **Depth dominates the tie-break.** A deep, non-interactive descendant of a large container can beat a shallower, smaller interactive control, returning the large container rectangle.
4. **A failed or hung build leaves `_uiaCacheBuilding == true` for that handle.** There is no retry and no timeout; a blocked UIA call can also retain the capture window and its screenshot.
5. **The title-bar guard is only in `UpdateHover`.** The press-time `FindControl` path (and the cache-apply path if the provider exposes caption buttons outside `TitleBar`) can still select a caption button or title text on the non-client area.

There is no blocker for the overall architecture, but there are blockers for the two stated goals:

- **"Instant hover":** the lazy build plus cancel-on-leave/version coupling means the first hover per window is not instant, and the cache may never populate under normal window switching. Fix the cache lifetime first.
- **"No regression":** the missing offscreen filter and the depth-first ranking can change which control is highlighted; the title-bar press path can capture a caption button. Fix those before calling the cache a drop-in replacement.

---

## 1. Threading and race analysis

### 1.1 Thread ownership

| State | Owner | Notes |
| --- | --- | --- |
| `_uiaControlLists` | UI thread | Read in `TryGetCachedHover` / `StartPressUiaForHover`; written in `ApplyUiaControlList`. All three run on the UI thread, so the `Dictionary` needs no lock. |
| `_uiaCacheVersion`, `_uiaCacheHandle`, `_uiaCacheBuilding` | UI thread | `RequestUiaControlList`, `ApplyUiaControlList`, `CancelUiaCacheBuild` are UI-thread methods. |
| `_uiaCacheCts` | **both** | UI thread sets/cancels it; the background task's `finally` disposes and may set it to `null`. This is the only cross-thread field in the cache. |
| `UiAutomationControlList` | immutable | Constructor copies to an array of structs; no UIA elements retained; safe to hand to the UI thread. |
| `AutomationElement` objects | background task only | Created and used only in `BuildControlList` / `FindControl`; never touched by the UI thread. Correct. |

**Finding T1 (Low/Medium): `_uiaCacheCts` is written off the UI thread without synchronization.**

`RequestUiaControlList`'s task ends with:

```csharp
finally
{
    cts.Dispose();

    if (ReferenceEquals(_uiaCacheCts, cts))
    {
        _uiaCacheCts = null;
    }
}
```

`_uiaCacheCts` is not `volatile`, and there is no `Interlocked`/lock. Reference writes are atomic on .NET, so this will not corrupt the reference, but there is no memory barrier and no formal happens-before. In practice the failure modes are benign (a stale non-null read leads to `Cancel()` on a disposed CTS, which is caught), but the invariant "this field is UI-thread-only" is broken. Prefer posting a completion/failure callback to the UI thread and clearing state there, or use `Interlocked.Exchange`.

### 1.2 CTS disposal race

`CancelUiaCacheBuild` deliberately does not dispose the CTS; the background task disposes it in `finally`. The comment explains why: a task that just started may still be registering cancellation callbacks. That is a reasonable pattern, but it does not eliminate the race:

- UI thread: `_uiaCacheCts?.Cancel()`.
- Background thread: `cts.Dispose()` in `finally`.

`CancellationTokenSource.Dispose()` is not documented as safe concurrently with other members. The `ObjectDisposedException` catch in `CancelUiaCacheBuild` handles the common interleaving, but `Cancel()` can still race with disposal internally. A cleaner pattern is:

1. Cancel on the UI thread.
2. Let the task finish (or abandon it on timeout).
3. Dispose on the UI thread from a posted completion callback, or use a small request-state object with a lock.

Alternatively, do not dispose at all: a `CancellationTokenSource` without a timer/WaitHandle is cheap, and the capture window is short-lived. The current catch is a pragmatic mitigation, not a proof of safety.

### 1.3 Version counter

`_uiaCacheVersion` is incremented in two places:

- `CancelUiaCacheBuild`: `_uiaCacheVersion++`
- `RequestUiaControlList`: `int version = ++_uiaCacheVersion`

`ApplyUiaControlList` rejects a result when `version != _uiaCacheVersion`. This correctly prevents a stale result from being applied after a newer request, a window switch, a selection, or close.

The problem is that the same counter serves two different purposes:

1. **Cache validity** — is this list still for the right window?
2. **Hover application generation** — should this result be allowed to update the current hover?

Because `ClearHover()` calls `CancelUiaCacheBuild()` (which bumps the version), a list that completed successfully is discarded if the pointer left the window, a selection appeared, or another window's client area was entered before the UI thread processed the posted result. The list was valid for its HWND, but it is never stored. This is the main reason the cache can fail to warm under normal movement.

**Finding T2 (High): separate "store the completed list" from "apply the hover".**

A completed list should be stored for `topLevel.Handle` if the window is still the same capture snapshot, regardless of the current pointer/hover generation. Only the *application* of the hover should be gated by the version/current-window checks. In practice:

- Store the list on completion (subject to a handle/generation check that does not change on `ClearHover`).
- Use a separate `_hoverGeneration` (or the current window/point check already in `ApplyUiaControlList`) to decide whether to call `ApplyHoverCandidate`.
- Do not cancel a build merely because `ClearHover()` ran.

This also makes the version counter easier to reason about and avoids double increments per request.

### 1.4 Stale results

`ApplyUiaControlList` re-checks:

- version
- `_closing`
- `_request != null`
- `_regionToolActive`
- `_interaction == RegionInteraction.None`
- `hoverBlocked` (`HasValidSelection()` or multi-region point-in-region)
- pointer still inside `topLevel.Rectangle`
- current native top-level under the pointer has the same handle

That is a good set of guards, and it fixes the earlier "late result re-shows hover over a selection" issue. Two gaps remain:

1. **No client-area/title-bar guard.** `UpdateHover` rejects UIA when the point is outside the client area; `ApplyUiaControlList` does not repeat that check. If the pointer moves from the client area to the title bar while a build is in progress, `FindControl` can return a cached element whose bounds cover the title-bar point (for providers that expose caption buttons/title text outside a `TitleBar` element), and the hover becomes that element instead of the whole window. The `BuildControlList` `TitleBar` skip helps only when the provider nests those elements under `ControlType.TitleBar`.
2. **`_lastPointerPoint` can be stale.** It is updated by `_regionInputSurface` pointer events only. If the pointer moves over the capture toolbar/HUD while a build completes, `ApplyUiaControlList` uses the last point over the input surface, not the current cursor position. The resulting hover can be applied at a point the cursor has already left. This is usually cosmetic (the toolbar covers that area), but it is another reason to resolve the candidate from a shared helper that uses the current pointer position.

The `currentTopLevel` check does preserve native-child priority: if the pointer is over a native child HWND, `current` is a child entry, there is no `IsWindow` entry with that handle, `currentTopLevel` is `null`, and the method returns without applying UIA. Good.

### 1.5 UI-thread affinity and posted callbacks

UIA work is correctly kept off the UI thread. `Dispatcher.UIThread.Post(() => ApplyUiaControlList(...))` runs the application on the UI thread, and `ApplyUiaControlList` touches only UI objects. That part is correct.

However, `Post` is fire-and-forget: if `ApplyUiaControlList` throws (e.g., during shutdown, or if the overlay has been detached), the exception is raised on the dispatcher and can crash the app. The background task's `catch` does not cover the posted callback. Wrap the callback body in `try/catch` and log, or use `Dispatcher.UIThread.InvokeAsync` and observe the returned task. This is especially relevant during close, when `CancelUiaCacheBuild` and the posted callback can be adjacent in time.

### 1.6 Cancellation during `BuildControlList`

`BuildControlList` checks the token:

- before the walk
- for every popped element
- for every sibling during child enumeration

That is good granularity for a cooperative walk. But `CancellationToken` cannot interrupt a UIA COM call that is already blocked inside `AutomationElement.Current`, `GetFirstChild`, `GetNextSibling`, or `FromHandle`. There is no timeout and no watchdog. A hung provider can:

- keep a thread-pool thread blocked indefinitely;
- keep the `Task.Run` closure alive, which captures the `RegionCaptureWindow` (`ApplyUiaControlList` is an instance method) and therefore the window's screenshot/bitmap resources;
- leave `_uiaCacheBuilding == true` for that handle, blocking retries;
- allow a new build for the same handle after `CancelUiaCacheBuild` (the old task is still blocked), so repeated hover cycles can accumulate blocked tasks.

The old 40 ms-debounce implementation also could not kill a blocked COM call, but it started queries frequently; the cache design reduces the frequency but adds a new permanent "building" state and a longer-lived retained window. This is the most important stability issue.

**Finding T3 (High): add a time budget / watchdog and a per-handle build state.**

Suggested shape:

- A `UiaCacheBuild` state object per handle: `{ CancellationTokenSource Cts, int Version, bool IsRunning, bool IsFailed, long StartedTicks }`.
- Do not start a second build for a handle while `IsRunning` is true, even if the first was canceled; the first may still be blocked.
- After a budget (e.g., 250-500 ms for the first attempt, longer for a background warm), mark the handle as failed/incomplete and use the native fallback. Do not retry on every pointer move; retry after a cooldown or on explicit re-entry.
- Use a dedicated long-running thread or a bounded worker queue for UIA calls rather than the shared thread pool, so blocked providers do not starve other `Task.Run` work.
- On close, do not capture `this` in the background task; post a callback through a weak reference or a separate immutable state object. That lets the window and screenshot be collected even if the UIA call never returns.

### 1.7 Window closing

`OnClosed` calls `CancelUiaCacheBuild()` and `CancelPressUia()`. For the normal close paths (`Complete`, `CancelCapture`), `_closing` is set before `Close()`, so the posted cache callback and the async release continuation are guarded. The version bump in `OnClosed` also invalidates a queued cache result for an externally initiated close.

Two issues remain:

1. **`OnClosed` does not set `_closing = true`.** If the window is closed externally (WM_CLOSE/Alt+F4 or another path that bypasses `Complete`/`CancelCapture`), `OnClosed` runs with `_closing == false` and `_request != null`. An `OnRegionPointerReleased` continuation that is awaiting `WaitForPressUiaAsync()` can resume after `OnClosed`, pass the `_closing || _request == null` check, and call `SetSelectionFromScreen` / `UpdateSelectionInfo` against a window whose screenshot/workspace has been disposed. Set `_closing = true` at the top of `OnClosed` (before cleanup) and use it in the continuation.
2. **Background tasks retain `this`.** The cache task's posted lambda captures `this`; the press task's `finally` accesses `_pressUiaCts`, which also captures `this`. A blocked UIA call keeps the whole `RegionCaptureWindow` (including the full-screen screenshot) alive after close. The cache dictionary is retained with it. This is a real leak with hung providers and repeated captures. The weak-reference/static-callback pattern above fixes it.

`_uiaControlLists` is not cleared in `OnClosed`; normally the window object dies and the dictionary is collected. With a blocked task retaining the window, it is retained too. Clearing it on close is cheap and makes the lifetime explicit.

### 1.8 Dictionary access

All current accesses are on the UI thread, so the plain `Dictionary<IntPtr, UiAutomationControlList>` is correct. Keep that invariant documented; if a future change stores results directly from the build task, it must switch to `ConcurrentDictionary` or post to the UI thread. The dictionary itself is not the race risk; `_uiaCacheCts` and the stuck `_uiaCacheBuilding` state are.

---

## 2. Correctness

### 2.1 Z-order and overlap selection

The cache is a flat list of entries. It loses the tree structure and the sibling order that the old `FindControl` walk used. `FindControl` picks:

1. the deepest entry whose `Bounds` contains the point;
2. at equal depth, the smallest `Bounds` area;
3. otherwise the first entry in list order (document order).

This is not a z-order hit-test. Two concrete failure modes:

- **Deep large-target element beats a shallow small control.** A `Button` at depth 5 and a `List` at depth 5 overlap. A non-interactive `TextBlock` inside the `List` is at depth 8 and its `Target` is the whole `List`. The point is over the `Button`, but the `TextBlock` is deeper, so the cache returns the `List` rectangle. The old smallest-sibling descent would have picked the smaller `Button` at depth 5. This is a real "no regression" risk in overlapping layouts (transparent adorners, flyouts, list overlays, designer surfaces).
- **Ties keep the first entry.** For two siblings with the same depth and area, the first one in document order wins. Depending on the provider, the topmost element may be the last sibling, so the cache can pick the element underneath.

`entry.Bounds` is the element's **unclipped** own rectangle (see 2.7), so the area used for the tie-break can include parts outside the window or outside a scroll viewport. That makes the "smallest" comparison less meaningful.

**Finding C1 (High): rank by the most specific *Target*, not by depth alone.**

Recommended ranking for `UiAutomationControlList.FindControl`:

1. only consider entries where both `Bounds` and `Target` contain the point (after clipping);
2. prefer the smallest **Target** area (use `long`);
3. then the greatest depth;
4. then the last entry in enumeration order (a heuristic for topmost sibling);
5. never return a target that does not contain the point.

This preserves the "deepest control" intent while preventing a deep non-interactive descendant from promoting its large interactive ancestor over a smaller sibling control. It also makes the result independent of the unclipped `Bounds` area.

If strict z-order is required for ambiguous overlaps, the only authoritative answer is a UIA hit-test (`AutomationElement.FromPoint`) at the point. That is a per-pointer UIA call, so use it only when the cached candidates are ambiguous (e.g., two candidates with the same target area or overlapping targets), not on every move.

### 2.2 Deepest-vs-smallest tie-break

The current rule applies the area tie-break only at equal depth. That is the root of C1: depth is treated as more important than specificity. A deep container can be less specific than a shallow control.

Other details:

- `entry.Bounds.Width * entry.Bounds.Height` is `int` multiplication; large virtual-desktop rectangles can overflow. Use `long`.
- The area should be computed from the clipped visible bounds/target, not the raw UIA rectangle.
- A point on a shared edge can match two controls. `DrawingRectangle.Contains` is right/bottom-exclusive; the old `System.Windows.Rect.Contains` may be inclusive. A 1 px difference is acceptable, but be consistent.

### 2.3 Interactive ancestor target

`BuildControlList` computes `target` top-down:

```csharp
DrawingRectangle target = IsInteractive(type) || !IsUsable(own) ? own : parentTarget;
```

For a non-interactive element with a usable own rectangle, `target` is the nearest interactive ancestor's rectangle. For an element with no interactive ancestor, `parentTarget` is `Rectangle.Empty`, `IsUsable(target)` is false, and the element is **not added at all**. Consequences:

- Static text, images, `Document`, `Pane`, `Group`, and `Custom` elements with no interactive ancestor never appear in the cache.
- The old press-time `FindControl` returns the deepest element when `PreferInteractiveAncestor` finds no interactive ancestor. So the same point can behave differently:
  - Before the cache is ready: a fast click uses `FindControl` and may select a text/image rectangle.
  - After the cache is ready: `FindControl` on the list returns `null`, and the click selects the native client area.
- Custom controls exposed as `ControlType.Custom`/`Pane` but supporting `Invoke`/`SelectionItem`/`Toggle` patterns are treated as non-interactive unless they sit under one of the hard-coded types.

The design says "nearest interactive ancestor rectangle", which could mean "interactive-only" intentionally. But the implementation is inconsistent with the press-time query, and the hard-coded `IsInteractive` list is narrow.

**Finding C2 (High/Medium): decide the policy and apply it everywhere.**

Options:

- **Interactive-only (v21-like):** keep dropping elements with no interactive ancestor, and make `FindControl` return `null` for them too, so press and hover agree. Document that static text/images are not hoverable.
- **Deepest-element (current press behavior):** include no-ancestor elements with `Target = own`. Because the target is computed top-down, this needs a `hasInteractiveAncestor` flag: if true, `Target = interactive ancestor`; if false, `Target = own`. Then the flat list contains the element itself and the ranking (C1) picks the most specific one.
- **Pattern-based interactivity:** in addition to `ControlType`, consider `IsKeyboardFocusable`, `IsContentElement`, or supported patterns (`Invoke`, `SelectionItem`, `Toggle`, `Value`, `ExpandCollapse`) for `Custom`/`Pane`. This costs extra UIA calls, so use it only for elements that would otherwise be dropped, or cache the pattern availability.

Whichever option is chosen, `BuildControlList` and `FindControl` must agree. The current mismatch is a user-visible inconsistency.

### 2.4 Client-area fallback

The client-area fallback is now correct in the normal paths:

- `UpdateHover` keeps `nativeCandidate` and uses it while the cache is missing; it does not replace it with the full top-level window.
- `ApplyUiaControlList` falls back to `current` (the native candidate under the current point) and then `topLevel`, so a miss inside the client area shows the client area, and a miss on the title bar shows the window.

One corner case remains: `WindowsRectangleList` adds the client-area entry only when `clientRect != windowRect`, and its `rectVisible` filter drops a non-window entry if any earlier result entry contains it. If a native child HWND covers the entire client area (a WebView2/Chromium content surface is the common case), the client-area entry is dropped. For points not over that child, `_windows.FirstOrDefault` returns the top-level window entry, so the fallback includes the title bar. In practice the child covers the client area, so this is rare; it is still a reason not to rely on a separate client entry existing. A live `GetClientRect(topLevel.Handle)` or a stored client rectangle on `SimpleWindowInfo` would make the fallback robust.

### 2.5 Title-bar guard

There are three different behaviors:

1. **`UpdateHover`:** finds the client-area entry for the top-level handle (when one exists) and rejects UIA if the point is outside it. This is the correct guard for hover.
2. **`BuildControlList`:** skips `ControlType.TitleBar` and its subtree. This helps when providers nest caption buttons/title text under `TitleBar`, but it is not a complete guard: a provider can expose a caption `Button` as a direct child of the window, and the build will include it. The `inTitleBar` parameter is effectively dead because children are always pushed with `false`; the subtree is skipped by the `continue`, not by inheritance.
3. **`ApplyUiaControlList` and `StartPressUiaForHover`:** **no client-area guard.** `StartPressUiaForHover` checks only `ContainsPoint(topLevel.Rectangle)`, and `FindControl` filters only when the *selected element itself* is `TitleBar`/`Window`; a `Button` under a `TitleBar` passes the filter because `PreferInteractiveAncestor` stops at the Button.

This produces a concrete bug:

- Hover the title bar of a window whose cache is not built. `UpdateHover` shows the whole window (correct).
- Press and release without moving. `StartPressUiaForHover` starts `FindControl` for the title-bar point. The walk descends into the title bar, selects the close/minimize `Button`, and `FindControl` returns its rectangle because the selected type is `Button`, not `TitleBar`.
- `OnRegionPointerReleased` waits for the press query and calls `SetSelectionFromScreen(pressControl.Rectangle, pressControl)`, so the capture is the caption button, not the whole window.

If the window's cache was already built from a previous client-area hover and the provider nests caption buttons under `ControlType.TitleBar`, the cache contains no title-bar descendants, so the same click selects the whole window. The behavior therefore depends on whether the cache is warm: a "no regression" failure and an inconsistency. For providers that expose caption buttons as direct window children, the cache can contain them and the apply path has the same problem.

**Finding C3 (High): enforce the client-area guard in every UIA path.**

Recommended fix:

- Factor a `TryGetClientArea(topLevel)` / `IsPointInClientArea(topLevel, point)` helper and use it in `UpdateHover`, `ApplyUiaControlList`, and `StartPressUiaForHover`.
- Alternatively, pass a `clientArea` rectangle into `BuildControlList` and clip every `Target`/`Bounds` to it, and make `FindControl` reject any element with a `TitleBar` ancestor. Clipping the cache to the client area is the strongest fix, but it also means the cache cannot represent custom title bars implemented inside the client area (those are client area and should remain hoverable, so the guard, not a blanket clip, is safer).
- Make `FindControl` walk ancestors and reject `TitleBar` for the selected element's whole chain, not just the selected type. This fixes the press query independently of the cache.

This is a blocker for "no regression" on title-bar clicks, even if hover looks correct.

### 2.6 Native child HWND priority

The native-child fast path is preserved:

- In `UpdateHover`, a native child candidate has `IsWindow == false` and a child handle. The `topLevel` lookup requires an `IsWindow` entry with the same handle, which does not exist for a child, so `topLevel == null` and UIA is skipped.
- In `ApplyUiaControlList`, the current native child yields `currentTopLevel == null`, so the method returns without applying UIA.
- In `StartPressUiaForHover`, `_hoverCandidate` for a native child has a child handle, so `topLevel == null` and no press query starts.

This matches the documented v21 parity and is fast. The trade-off is that a large native container (Chromium/Electron/WebView2 content, some WinForms panels) is never refined into its UIA descendants; the whole content rectangle is selected. That is intentional per `region-capture-v21-analysis.md`; keep it documented. If control-level hover inside WebView2 is ever required, the owner root must be resolved with `GetAncestor(GA_ROOT)` and the UIA result must be accepted only if it is strictly smaller and contains the point.

### 2.7 UIA elements outside the window

The design says each element's own bounds are "clipped to the window". The implementation clips only `Target`:

```csharp
DrawingRectangle clipped = Clip(target, topLevel.Rectangle);
entries.Add(new UiAutomationControlEntry(own, clipped, depth));
```

`own` is stored unclipped. Hit-testing uses `entry.Bounds.Contains(point)`. Because the caller only queries points inside `topLevel.Rectangle`, an element entirely outside the window cannot normally be hit. But a huge element whose UIA rectangle extends across the window (a virtualized list item, an offscreen pane, a provider bug) can be hit even though its visible portion is elsewhere. Combined with the missing `IsOffscreen` check, this is how hidden/offscreen elements can win.

**Finding C4 (High): skip offscreen elements and clip `Bounds` as well as `Target`.**

- Read `element.Current.IsOffscreen`; if true, do not add the entry (continue traversing children if you want to be conservative, because a visible child can theoretically live under an offscreen container).
- Require `own` to intersect `topLevel.Rectangle`; skip the entry if the intersection is empty.
- Store `Bounds = Clip(own, topLevel.Rectangle)` and `Target = Clip(target, topLevel.Rectangle)`; the hit-test then only considers visible-in-window parts.
- This is a direct deviation from the stated design and a regression from the old `FindControl`, which checks `IsOffscreen` for every sibling.

### 2.8 Dynamic UI, menus, HWND reuse

During region capture the screenshot is frozen and the overlay takes input, so the underlying UI normally does not change. That limits the practical risk of a stale cache. Still:

- The cache has no invalidation. If the window moves/resizes, or a background app updates its UI, the cached rectangles are stale. The native list is also a snapshot, but the UIA cache lives for the whole capture instead of 500 ms.
- Popup menus/tool windows are often `WS_EX_TOOLWINDOW`/`WS_EX_NOACTIVATE` and are skipped by `WindowsRectangleList`; they may not be a top-level candidate, and the owner window's UIA tree may not include them. A menu visible in the frozen screenshot can therefore be non-hoverable, and the hover may fall through to the window behind it. This is a pre-existing gap, not introduced by the cache, but it is a "control hover" limitation to document and test.
- HWND reuse is mostly moot because `_windows` is a frozen snapshot: a reused handle would not have a matching top-level entry for the new window. The stale list can only be used for the old snapshot entry, which still matches the frozen screenshot. Low risk; a live `GetWindowRect`/process-id check would make it robust if the snapshot is ever refreshed.
- A cheap freshness check on re-entry (`GetWindowRect(topLevel.Handle)` equals the snapshot rectangle, and the list age is below a TTL) would catch window moves without a full rebuild. Low/Medium priority.

### 2.9 Memory

- Each entry is two `Rectangle`s (32 bytes) plus an `int` depth, roughly 36-40 bytes. A 4,000-element list is ~150-160 KB. The observed 63-element list is ~2.5 KB.
- `_uiaControlLists` has no cap/eviction. It is bounded by the number of distinct top-level windows hovered, not by time. A long capture that sweeps 50 large windows could reach a few MB; not catastrophic, but unbounded by design. A cap (e.g., 32 windows) or an LRU would make the bound explicit.
- Transient UIA wrappers/COM RCWs during the walk can be much larger than the final list; they are released when the build returns, unless the build is blocked.
- The serious memory risk is the blocked task retaining `this` (the window and its screenshot) after close, as described in 1.6/1.7. A full-screen RGBA screenshot can be tens of MB per capture.

### 2.10 Truncation and per-element failures

- `MaxElements = 4000` and `MaxDepth = 64` are silent truncation points. If the walk stops at 4,000 visited elements, the list is partial; controls later in document order are missing, and `FindControl` returns the native fallback for them. The list is still cached, so there is no retry. For large browser/Explorer/Office trees this is likely. Mark the list `IsComplete = false` when `pending.Count > 0` after the loop, and either fall back to a press-time point query for misses or prioritize visible/interactive elements during the walk.
- `BuildControlList` catches only `ElementNotAvailableException` around property reads and child enumeration. Other common UIA exceptions (`InvalidOperationException`, `COMException`, provider-specific errors) propagate to the outer catch-all, which aborts the **entire** window list and returns `null`. One flaky element can therefore discard hundreds of good entries. Catch broadly per element (except `OperationCanceledException`) and continue; log at debug level.
- `IsValid(System.Windows.Rect)` does not check `Width`/`Height` for NaN/Infinity. `Width > 0` excludes NaN and negatives, but `+Infinity` passes; `ToRectangle` then casts infinity to `int`, producing a garbage rectangle. Add finite checks for all four components. Low likelihood, cheap fix.
- `FindControl` uses `ReferenceEquals(current, root)` to stop the ancestor walk. `AutomationElement` wrappers are not guaranteed to be reference-equal for the same element; the walk can climb past the root. In practice the desktop has no interactive ancestor, so the result is usually the original element, but use `Equals`/`RuntimeId` for correctness. Low.

---

## 3. Performance

### 3.1 Observed rate and worst-case estimate

The observed Stohs main-window build was **63 elements in 158 ms**, about **2.5 ms per visited element**. That is plausible for UIA: `ControlType` and `BoundingRectangle` are separate cross-process property reads, plus `GetFirstChild`/`GetNextSibling`.

Linear extrapolation at the same rate:

| Visited elements | Estimated build time |
| --- | ---: |
| 63 (observed) | ~158 ms |
| 250 | ~0.6 s |
| 500 | ~1.25 s |
| 1,000 | ~2.5 s |
| 2,000 | ~5 s |
| 4,000 (`MaxElements`) | ~10 s |

These are order-of-magnitude estimates, not benchmarks. Cross-process providers can be slower (Chromium/Electron/Office), and some providers are faster. The 4,000 cap is the worst case; a 10-second background build is unacceptable for a hover refinement even though it does not block the UI thread. The cap protects memory/CPU but not latency.

### 3.2 First-hover latency

- **Initial window:** `LoadWindowRegionsAsync` populates `_windows` and calls `UpdateHover(_lastPointerPoint)`, which starts the build for the window under the initial cursor. With the default 500 ms `InputDelay`, a 158 ms build is usually warm before the user can interact if the native enumeration itself finishes within the delay. This is good.
- **Other windows:** the build starts on first hover. The native client/window rectangle is shown immediately, so the UI is responsive, but the control outline is not accurate until the build completes and is applied.
- **End-to-end accuracy:** build time + dispatcher hop + up to 200 ms hover animation. For the observed 158 ms build, the control outline is fully accurate roughly **0.35 s** after entering a new window (if the build is not canceled). That is not "instant".
- **Fast click before the cache is ready:** `StartPressUiaForHover` starts `FindControl`, and release waits up to 300 ms. If the query finishes, the control is selected with a delay; if it does not, the native fallback (client area) is captured. The 300 ms cap is a reasonable safety valve, but it is a visible delay on a "fast" click and can still produce the wrong rectangle for large trees.

### 3.3 Repeated builds and starvation

- `ClearHover()` calls `CancelUiaCacheBuild()`. `ClearHover` runs when the pointer leaves all windows, when a selection exists, and when the region tool is inactive. Leaving a window to the desktop therefore cancels an in-progress build and loses the work.
- `RequestUiaControlList` cancels any build for a *different* handle before starting the new one. Moving A → B → A before either build finishes cancels both in turn. If the user alternates faster than the build time (158 ms+), **no window ever gets cached**. This is the "instant hover" blocker: the cache is the mechanism for instant hover, but normal window switching can prevent it from ever filling.
- Once a window is cached, switching away and back is instant and does not cancel other builds. The problem is the first build per window.
- A failed build (`null`) leaves `_uiaCacheBuilding == true`, so that handle is never retried while the pointer stays in the window. A build that returns an empty list *is* cached and retried never; that is fine if the window truly has no controls, but it also caches a transient empty result.

### 3.4 Cache size and hit-test cost

- Per-window memory is bounded by `MaxElements` (~150-160 KB worst case). The dictionary is unbounded by distinct windows but session-scoped; see 2.9.
- `FindControl` is a linear scan of up to 4,000 entries per pointer move. At 4,000 entries, a simple rectangle test is well under 0.1 ms on a modern CPU, so this is negligible compared with rendering. The bigger per-move cost is `ApplyHoverCandidate` → `UpdateSelectionInfo` (string formatting, text layout, canvas positioning) on every move, and the 200 ms animation timer. Those are not cache-specific but they dominate the "instant" feel.
- The cache-hit path allocates a new `SimpleWindowInfo` per move (`FindControl` returns a new object). Minor; could reuse a mutable result or return the entry, but not worth optimizing before the correctness items.

### 3.5 Does the 200 ms hover animation hide the first build?

**No.** The animation starts only when the cache result is applied:

- On first hover, `ApplyHoverCandidate(native)` sets `HoverRectangle` while `_hoverDisplayRectangle` is invalid, so it is applied immediately (no animation).
- When the cache arrives, `ApplyHoverCandidate(control)` changes `HoverRectangle` from the native rectangle to the control; because both are valid, `RegionSelectionOverlay.HoverRectangle` starts a 200 ms linear interpolation.

So the user sees the native outline for the build duration, then a 200 ms morph. The animation makes the correction look smooth and can mask a fast build, but it does not hide the latency; it adds up to 200 ms to the time until the control outline is exact. The animation is always enabled (`_animationsEnabled = true` and nothing sets it to false), and it retargets on every control change, so fast movement across many controls can leave the outline trailing the cursor. If "instant" is the goal, consider jumping directly (or using a shorter animation) for the first correction after a cache build, and keep the 200 ms morph for control-to-control moves.

### 3.6 Performance opportunities

- **UIA `CacheRequest`:** request `ControlType`, `BoundingRectangle`, and `IsOffscreen` in one cache request and use the cached tree walker. This can cut the 2.5 ms/element substantially by batching property fetches. It also makes the offscreen check free once the request includes it.
- **Time budget and visible-first traversal:** stop after a budget (e.g., 250-500 ms) and mark the list incomplete, or prioritize elements whose bounds intersect the window and are not offscreen. A 10-second build that is canceled on leave is wasted work.
- **Dedicated worker:** use a dedicated long-running MTA thread/queue for UIA. It avoids thread-pool starvation from blocked providers and reuses the COM apartment.
- **First-hover point query:** if the first-hover latency must be near zero, use one `AutomationElement.FromPoint` / bounded `FindControl` on the first hover (like the press-time path) while the full list builds in the background. This restores immediate control feedback without per-move UIA calls.
- **Diagnostics:** log the visited count, elapsed time, and `IsComplete` at debug level. That turns the 63/158 ms observation into a repeatable measurement and makes large-window regressions visible.

---

## 4. Recommendations

Priority is relative to the two goals: "instant hover" and "no regression". "Blocker" means it should be fixed before the cache is considered complete for that goal.

| # | Priority | Recommendation | Blocker? |
| --- | --- | --- | --- |
| H1 | **High** | Skip `IsOffscreen` elements, require `own` to intersect the window, and store clipped `Bounds` as well as clipped `Target`. | **Yes — "no regression"**: hidden/offscreen elements can win hit-testing; this is a direct deviation from the design and from `FindControl`. |
| H2 | **High** | Rank candidates by smallest clipped `Target` area first, then depth, then last-enumerated; require `Target.Contains(point)`. Use `long` area. | **Yes — "no regression"** in overlapping layouts: a deep descendant of a large container can beat a smaller control. |
| H3 | **High** | Decouple cache storage from hover application: store a completed list for its HWND even if the pointer left; do not cancel a build on `ClearHover`; use a separate hover generation/current-window check for applying. | **Yes — "instant hover"**: normal A→B→A movement can cancel every build and leave the cache cold. |
| H4 | **High** | Add a build time budget/watchdog and a per-handle build state. Reset `_uiaCacheBuilding` on `null`/exception; do not start a second build for a handle while the first may still be blocked; retry only after a cooldown. | **Yes — stability/no regression** with UIA-hung apps: current code can wedge the cache, accumulate blocked tasks, and retain the window. |
| H5 | **High** | Enforce the client-area/title-bar guard in `UpdateHover`, `ApplyUiaControlList`, and `StartPressUiaForHover`; make `FindControl` reject elements with a `TitleBar` ancestor. | **Yes — "no regression"**: a click on the title bar can select a caption button when the cache is cold. |
| H6 | **High/Medium** | Unify the interactive-only vs deepest-element policy between `BuildControlList` and `FindControl`; consider pattern-based interactivity for `Custom`/`Pane`. | Conditional: if static text/image hover is expected, yes; otherwise document the change and align the press query. |
| M1 | **Medium** | Factor a shared `ResolveHoverCandidate(point)` used by `UpdateHover` and `ApplyUiaControlList` (client-area guard, native-child priority, fallback, current point). | No; removes divergence and the stale `_lastPointerPoint` case. |
| M2 | **Medium** | Catch per-element UIA exceptions (except cancellation) and continue; do not let one bad element abort the whole list. | No; robustness. |
| M3 | **Medium** | Mark lists incomplete when `MaxElements`/`MaxDepth` is hit; fall back to a point query for misses, or prioritize visible elements. | No; large-app correctness. |
| M4 | **Medium** | Use UIA `CacheRequest` for `ControlType`/`BoundingRectangle`/`IsOffscreen` and cached tree walking; add a time budget. | No; performance. |
| M5 | **Medium** | Do not capture `this` in background tasks; use a weak reference/static state; set `_closing = true` in `OnClosed`; guard the async release continuation. | No, but important for hung providers and close races. |
| M6 | **Medium** | Wrap the posted `ApplyUiaControlList` callback in `try/catch` (or use `InvokeAsync` and observe) to avoid a dispatcher exception during close. | No; stability. |
| M7 | **Medium** | Add a press-time fallback when the cache is complete but returns `null`, or when the list is incomplete; verify `HoverRectangle.Contains(pressPoint)` before selecting. | No; fast-click robustness. |
| L1 | **Low** | Cap/evict `_uiaControlLists`; validate the live window rect/TTL on re-entry; clear the dictionary on close. | No. |
| L2 | **Low** | Use `long` for area; clip area; check `Width`/`Height` finite; remove the dead `inTitleBar` parameter; use `Equals`/`RuntimeId` instead of `ReferenceEquals` in `FindControl`. | No. |
| L3 | **Low** | Consider shortening/skipping the 200 ms animation for the first correction after a cache build; throttle `UpdateSelectionInfo` on pointer moves. | No; perceived latency. |
| L4 | **Low** | Add debug diagnostics: visited count, elapsed ms, entry count, `IsComplete`, cache hits/misses. | No; makes performance regressions measurable. |
| L5 | **Low** | Unit-test `UiAutomationControlList.FindControl` with synthetic entries (overlap, ties, negative coordinates, target containment) by extracting the ranking into a pure method. | No; prevents regressions in the highest-risk logic. |

### Blockers summary

- **For "instant hover":** H3 is the blocker. The lazy build is acceptable only if completed work is retained; otherwise normal window switching keeps the cache cold, and first hover per window remains a native client/window outline plus a 200 ms morph. If the acceptance criterion requires an exact control outline on the very first hover of every window, H3 alone is not enough — add a first-hover point query or prewarm the topmost windows.
- **For "no regression":** H1, H2, and H5 are the blockers. H1 can highlight invisible controls; H2 can highlight a large container instead of a smaller control; H5 can capture a caption button when the user clicks the title bar. H4 is a stability blocker for UIA-hung apps and should be fixed before shipping even though it is not a visual regression in the common case.
- **Not blockers:** the performance optimizations (M4), cache cap (L1), animation tuning (L3), and unit tests (L5) are important follow-ups but do not prevent the cache from working.

---

## 5. Test checklist for the cache

### 5.1 First hover and cache warm-up

- [ ] Start a capture with the cursor over a normal app window. The native client/window outline appears immediately; within the build time the control under the cursor is outlined. The UI never freezes.
- [ ] Move to a *different* window that has not been hovered. The native outline appears immediately; the control outline appears after the build. Note the actual delay (target: < 200 ms for a 63-element window).
- [ ] Move A → B → A quickly, faster than the build time. Verify whether A's cache survives; with the current code, expect rebuilds and possibly no control hover. This is the H3 reproduction.
- [ ] Hover the same control for 1 s, then move 2 px within it. The control stays outlined; no flicker back to the client area.
- [ ] Hover a window with a large UIA tree (browser/Explorer/Office). Measure the build time and confirm the UI stays responsive; check whether controls after `MaxElements` are missing (H1/M3).
- [ ] Hover a window with offscreen/virtualized items (scrolled list, collapsed panel). Only visible controls should be outlined (H1).

### 5.2 Moving between controls

- [ ] Move slowly across a toolbar: each control outlines in turn; the 200 ms animation does not leave a stale outline behind.
- [ ] Move quickly across many controls: the outline follows the most recent control; no flicker to the whole window.
- [ ] Hover a control inside a container (list item, tab item, menu item): the item outlines, not the whole list/tab/menu.
- [ ] Hover overlapping content (transparent adorner/flyout over a button): the smaller/more specific control outlines, not the large container (H2).
- [ ] Hover a static text/image area: record the behavior. It should match the chosen policy (interactive-only → client area; deepest-element → the text/image rectangle) and the press-time behavior should agree (H6).

### 5.3 Fast click before the cache is ready

- [ ] Enter a window and click a control as fast as possible, before the cache build finishes. The press-time query should select the control; if it exceeds 300 ms, the native client area is captured. Verify no dead selection and no 1×1 selection.
- [ ] Repeat with `QuickCapture = true`: the capture should complete with the control rectangle after the wait, not the window/client area.
- [ ] Repeat with `QuickCapture = false`: the selection should remain editable; resize nodes appear.
- [ ] Click the title bar before the cache is ready. Expect the whole window, **not** the caption button (H5). Also click directly on a caption button; record whether the whole window or the button is selected and compare with v21 parity.
- [ ] Click the border/non-client area; expect the whole window.
- [ ] Click a native child control (WinForms/Win32 button, WebView2 content); expect the native child rectangle and no UIA delay.

### 5.4 Drag

- [ ] Press on a hovered control and drag ≥ 4 px: the result is the dragged rectangle; the press-time query is canceled; no control rectangle leaks into the drag.
- [ ] Press on a hovered control and drag < 4 px: the release falls back to the hovered control (v21 behavior).
- [ ] Press on empty space and drag: normal rectangle creation.
- [ ] Press on a control, drag, and release back at the press point: the sub-5 px fallback selects the hovered control.
- [ ] Shift-square and Ctrl-move-during-creation still work.

### 5.5 Escape and cancellation

- [ ] Press Escape while a build is in progress: the capture closes; no crash; no capture; the background task does not apply a hover after close.
- [ ] Press Escape during `PendingHover` (after pressing a control but before release): the capture cancels; no control selection.
- [ ] Right-click during `PendingHover`/`Creating`: cancels the region creation; the pending press query does not later apply a selection.
- [ ] Switch to the annotation tool and back while a build is in progress: the build is canceled; the region hover returns when the tool is re-activated.
- [ ] Close the capture window while a build is in progress: no dispatcher exception; no capture; verify the window/screenshot is not retained (weak-reference or memory check) (H4/M5).

### 5.6 Window switching

- [ ] Hover window A's client area (start build), switch to B's client area before A completes, then return to A. Record whether A's cache survived (H3).
- [ ] Hover A until cached, switch to B, then back to A: A should be instant; B should build independently.
- [ ] Move from A's client area to A's title bar while a build is in progress: the hover should become the whole window, not a cached caption button (H5).
- [ ] Move from A's client area to a native child of A: the child should win immediately; no UIA apply (2.6).
- [ ] Move to the desktop/no window: hover clears; the build is canceled; re-entering restarts it.

### 5.7 Title bar

- [ ] Hover the title bar: whole-window outline; no caption-button highlight; no UIA build started for the title bar.
- [ ] Hover the title text and caption buttons: whole-window outline (v21 parity).
- [ ] Click the title bar/caption button before and after the cache is warm: both should capture the whole window (H5).
- [ ] Custom title bar implemented in the client area (Chrome/VS Code): its tabs/buttons should still be hoverable as client-area controls.

### 5.8 Settings matrix

- [ ] `DetectControls = false`: no UIA build, no press-time UIA; hover is client area then full window; click captures client/window.
- [ ] `DetectWindows = false`: no hover; manual drag works; a plain click does not capture.
- [ ] `QuickCapture = false`: click a control → selection stays with resize nodes; Enter captures.
- [ ] `QuickCapture = true`: click a control → immediate capture of the control rectangle.
- [ ] Multi-region mode: hover outside existing regions works; hover inside an existing region does not apply a late cache result; clicking adds a region; Enter captures the union.
- [ ] `ActiveMonitorMode = true`: hover is confined to the captured monitor; a window spanning monitors is clipped correctly.

### 5.9 UIA-hung or unavailable app

- [ ] Hover a window with no UIA provider (old game/custom-rendered app): native client/window fallback; no crash; no stuck "pending" state.
- [ ] Hover an elevated app (Task Manager/elevated console): UIA may be blocked; native fallback; no exception dialog.
- [ ] Simulate a hung provider (debugger break in the provider or a test app): the UI stays responsive; only one build per handle is attempted; after the budget the cache is marked failed; no unbounded thread/task growth (H4).
- [ ] Close the capture while the provider is hung: no crash; the window/screenshot can be collected once the call returns or is abandoned (M5).

### 5.10 DPI and multi-monitor

- [ ] 100%, 125%, 150%, 200% scaling: hover outlines align with the control edges within 1 px; captured pixels match.
- [ ] Mixed-DPI setup (e.g., 100% + 150% monitors): capture on each monitor; hover and capture align.
- [ ] Monitor with negative coordinates (left/above primary): hover and capture align; no zero/overflow rectangles.
- [ ] 8K/ultrawide virtual desktop: `Rectangle` area and coordinate conversions do not overflow (L2).

### 5.11 Unit tests (no UIA required)

- [ ] Extract the `UiAutomationControlList.FindControl` ranking into a pure method and test synthetic entries:
  - overlapping entries with different depths and target sizes (H2);
  - equal depth/equal area ties (z-order heuristic);
  - entries whose `Target` does not contain the point (must be rejected);
  - negative-coordinate rectangles and window clipping;
  - `long` area near overflow;
  - empty list and `Target == topLevel.Rectangle` (returns `null`).
- [ ] Add a timing test/instrumentation for `BuildControlList` on the Stohs main window (63 elements) to keep the 158 ms observation from regressing.

---

## 6. Files and references

- `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs`
  - `BuildControlList`: lines 58-157
  - entry filter: 97-111
  - child walk: 114-139
  - `ToRectangle`/`Clip`/`IsUsable`: 159-181
  - `FindControl`: 183-298
  - `IsPointInside` (`IsOffscreen` check): 300-322
  - `PreferInteractiveAncestor`: 324-339
  - `IsInteractive`: 341-364
  - `IsValid`: 366-375
  - `UiAutomationControlEntry`/`UiAutomationControlList`: 378-425
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs`
  - cache fields: 90-96
  - `OnClosed`: 161-209
  - `UpdateHover`: 1260-1325
  - `ApplyHoverCandidate`: 1327-1349
  - `ClearHover`: 1351-1357
  - `TryGetCachedHover`: 1359-1374
  - `RequestUiaControlList`: 1376-1422
  - `ApplyUiaControlList`: 1424-1468
  - `StartPressUiaForHover`: 1470-1510
  - `StartPressUia`/`CancelPressUia`: 1512-1554
  - `WaitForPressUiaAsync`: 1556-1580
  - `CancelUiaCacheBuild`: 1596-1612
  - press/release paths: 698-702, 853-872
- `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs`
  - 200 ms animation: 52, 99-133, 465-487
- `Stohs.ScreenCaptureLib/Helpers/WindowsRectangleList.cs`
  - z-order/visibility filter: 77-101
  - client-area/top-level entries: 183-193
- `Stohs.ScreenCaptureLib/RegionCaptureOptions.cs`
  - `MinimumSize = 5`: 34
  - `DetectControls = true`: 47
