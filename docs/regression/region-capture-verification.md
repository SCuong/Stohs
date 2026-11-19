# Region Capture v21 experience restoration

## Scope

This change is limited to Region Capture interaction and rendering. It does not
change the modern Avalonia window, capture toolbar, annotation toolbar, annotation
tools, image/photo editors, upload/task/settings modules, or any other feature.

Changed source files:

| File | Change |
| --- | --- |
| `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs` | Black/white marching ants, 200 ms linear hover morph, static selection underlay, timer lifecycle |
| `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs` | Per-window UIA control-list cache, press-time query, title-bar/client-area guard, hover area label, magnifier offset/wheel |
| `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs` | UIA tree enumeration, per-window control list, cached hit-testing |
| `Stohs.ScreenCaptureLib/Presentation/RegionCapture/MagnifierPixelGrid.cs` | ShareX v21 light-blue crosshair, black grid, center-cell outline |
| `Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj` | `FrameworkReference Microsoft.WindowsDesktop.App` for UIAutomationClient |

`RegionCaptureOptions`, `TaskSettingsPageBuilder`, the XAML layout and all other
source files are unchanged.

## ShareX v21 reference

The full evidence-based specification is in
[`region-capture-v21-rendering.md`](region-capture-v21-rendering.md). The parts
restored here are:

- **Border:** opaque black 1 px underlay plus white `DashPattern [5,5]` dashes,
  `DashOffset = elapsed * -15` (15 px/s, 10 px period, clockwise).
- **Hover morph:** `RectangleAnimation` with a 200 ms linear interpolation of
  x/y/width/height. The first hover is instant; leaving the window clears the
  outline instantly.
- **Selection:** the current selection is drawn with a static dash underlay plus
  the animated dash, exactly like v21's `ValidRegions` + `DrawRegionArea` pass.
- **Area label:** `X: n Y: n W: n H: n`, above-left of the hover/selection, and
  inside the top-left when there is no room above.
- **Magnifier:** light-blue `rgba(173,216,230,125)` arms, `rgba(0,0,0,75)` grid,
  black/white center cell, 10 px cursor offset, 10 px gap to the info text.
- **Wheel:** wheel up shows more source pixels, wheel down shows fewer and hides
  the magnifier at the minimum.
- **Input:** click without drag selects the hovered control; a real drag wins;
  title bar/non-client hover keeps the whole-window rectangle.

The v21 WinForms app was also downloaded and run locally (`ShareX 21.0.0`
portable, .NET 9 self-contained) to compare the visual result and the feel of the
hover, magnifier and click-to-select flow.

## Implementation

1. **Native fast path unchanged.** `_windows` is still built from
   `WindowsRectangleList` with the same z-order/child/client/top-level rules.
   Native child HWNDs win immediately, exactly as in v21.
2. **Per-window UIA control list.** For Avalonia/WPF/WinUI windows that do not
   expose child HWNDs, a background task enumerates the UI Automation tree once
   per top-level window and caches `(bounds, target, depth)` entries. Hit-testing
   on every pointer move is then local and instant. Lists are built lazily, up to
   four concurrently, with a 2 s watchdog, offscreen filtering, client-area
   clipping and smallest-target ranking. Failed providers are remembered and fall
   back to the native rectangle instead of being queried on every move.
3. **Immediate native hover, instant cache hit.** The native client/window
   rectangle is shown immediately. When the cached list is ready, the control
   rectangle replaces it; later moves within the same window are instant. The
   window under the cursor is pre-warmed as soon as the native list is ready.
4. **Click-to-select.** Pressing uses the cached list when possible; otherwise it
   starts one short point query. On release without movement, the overlay waits up
   to 300 ms for that result. A movement of 4 px or more cancels the press query
   and starts a normal manual drag. Title-bar/non-client points are rejected by
   the client-area guard, so a caption button can never be selected.
5. **Rendering.** `RegionSelectionOverlay` now owns a 16 ms `DispatcherTimer` for
   the marching ants and the hover morph. The timer only runs while a hover,
   selection, multi-region outline or screen crosshair is visible.
6. **Settings respected.** `DetectControls = false` disables UIA entirely;
   `DetectWindows = false` leaves `_windows` empty and disables hover. Existing
   `QuickCapture`, multi-region and mouse-action behavior is untouched. The
   existing `DimAllExceptSelection` setting still controls whether the hovered
   area is undimmed; enabling it gives the exact v21 dimmed-hover look.

## Verification

Environment: Windows 11 build 10.0.26300, 1920×1200 at 125%, .NET 10, Release x64.
The portable UI was configured in Vietnamese for part of the run; the smoke test
resolves the main/overlay windows structurally instead of relying on English
titles.

| Test | Result | Evidence |
| --- | --- | --- |
| Build `Stohs.sln` Release x64 | **Pass** — 0 warnings, 0 errors | build log |
| Hover over the first left-nav button | **Pass** — 272×39 button outlined, not the 1125×878 window | `evidence/region-capture-v21/stohs-hover-control.png` |
| Marching-ants animation | **Pass** — black/white dash phase changes between frames ~180 ms apart | `stohs-ants-frame1.png`, `stohs-ants-frame2.png` |
| 200 ms hover morph | **Pass** — manual frames and the smoke-test frame at 156 ms show the border between the old and new rectangles | `stohs-hover-animation-000/050/100.png`, `stohs-hover-animation-intermediate.png` |
| Fast click before the cache is ready | **Pass** — press-time query selects the 272×39 button | manual run |
| Normal click after hover | **Pass** — 272×39 | smoke summary |
| Manual drag 300×200 | **Pass** — 301×201 (300×200 + pixel rounding) | smoke summary |
| Hover over title bar | **Pass** — whole-window outline, no caption-button highlight | `stohs-hover-titlebar.png` |
| Click title bar with a cold cache | **Pass** — whole window 1125×878, not a caption button | manual run |
| `DetectControls = false` | **Pass** — whole-window hover, no UIA build | manual run |
| Magnifier crosshair/grid | **Pass** — light-blue arms, black grid, black/white center cell | `stohs-hover-control.png` |
| Escape during selection | **Pass** — overlay closed, no new PNG | smoke summary |
| Switch to annotation tool and back | **Pass** — annotation toolbar active; region hover returns | manual run |
| End-to-end smoke script | **Pass** — see `evidence/region-capture-v21/smoke-summary.txt` | smoke summary |

The dedicated `tests/region-capture-smoke.ps1` covers the click-to-select,
300×200 drag, Escape cancel, marching-ants animation, hover morph and magnifier
follow checks. The final run passed all 10 steps, including the two WARN-only
visual checks. The captured frame at ~150 ms
(`stohs-hover-animation-intermediate.png`) visibly shows the border halfway
between the old and new rectangles, and the manual frame series confirms the
same 200 ms linear motion. The core capture checks are hard PASS/FAIL.

## Comparison with v21

- v21's native child-window hover is preserved for classic Win32 apps; native
  child HWNDs still win over UIA.
- v21's client-area-before-full-window priority is preserved as the fallback
  when the cache has no control under the cursor.
- v21's click-without-drag selection and QuickCrop behavior are preserved.
- v21's manual drag remains the override for any movement ≥4 px.
- The UIA cache is the Avalonia-era equivalent of v21's `EnumChildWindows` list:
  it restores component-level hover for frameworks that do not create child
  HWNDs.
- Chromium/Electron/WebView2 child content HWNDs still select the native content
  rectangle, matching v21. Individual web elements are not detected unless the
  browser exposes them through UI Automation.

## Known limitations

- A hung accessibility provider cannot be killed inside a COM call. The build
  runs off the UI thread, has a 2 s watchdog, is limited to four concurrent
  windows, and the capture window is not retained by the background task.
- UIA is best-effort; apps without a provider fall back to the native
  client-area/top-level hover.
- Multi-region mode still shows one area label (selection or hover), not one per
  region as v21 did.
- The magnifier remains 150 DIP with a fixed modern size; v21 used 150 physical
  pixels and a fixed 10 px cell.
- `QuickCapture = false` keeps the selected control editable instead of closing
  immediately, matching the existing setting semantics.

The [source comparison](https://github.com/SCuong/Stohs/blob/804cdd4/docs/region-capture-v21-analysis.md),
[scope audit](https://github.com/SCuong/Stohs/blob/804cdd4/docs/region-capture-scope-audit.md)
and [UIA cache review](https://github.com/SCuong/Stohs/blob/804cdd4/docs/region-capture-uia-cache-review.md)
record the earlier designs. The cache is scoped to one capture. A background
UIA result can update the overlay only if its capture and hover target are
still current. A manual drag always takes priority over asynchronous refinement.
