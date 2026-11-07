# Region Capture v21 hover/click restoration

## Scope

This change is limited to Region Capture hover and selection. It does not change
the modern Avalonia window, capture toolbar, annotation toolbar, annotation
tools, image/photo editors, upload/task/settings modules, or any other feature.

Changed files:

| File | Change |
| --- | --- |
| `Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs` | Native candidate + async UI Automation refinement, press-time click query, fallbacks, lifecycle cleanup |
| `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs` | New helper: finds the deepest UIA control under the cursor |
| `Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj` | Adds `FrameworkReference Microsoft.WindowsDesktop.App` for UIAutomationClient |

`RegionCaptureOptions`, `TaskSettingsPageBuilder`, the XAML, and all other source
files are unchanged.

## What ShareX v21 did

- `RegionCaptureForm.Prepare` built a `WindowsRectangleList` once in the
  background with `IncludeChildWindows = DetectControls` and ignored its own
  overlay handle.
- `ShapeManager.FindSelectedWindow` returned the first rectangle containing the
  cursor, so the priority was native child control → client area → full window.
- `CheckHover` created a region rectangle from that window/control and drew the
  animated dashed hover outline.
- A click created an invalid 1×1 shape; on release, `EndRegionSelection` replaced
  it with the hovered rectangle, and `QuickCrop` closed the capture immediately.
- A real drag (≥5 px) beat the hover fallback and created the manual selection.

## What current Stohs did

- The native `WindowsRectangleList` is still built asynchronously and still
  provides the native child/client-area/top-level rectangles.
- Avalonia, WPF, WinUI and other non-HWND frameworks expose only one native
  window; `EnumChildWindows` cannot see their individual controls. The old
  control-level hover therefore collapsed to the whole window (or its client
  area).
- Click-to-select, `PendingHover`, the 4 px drag threshold and `QuickCapture`
  already existed, but without control-level candidates the click selected the
  window.

## Implementation

1. **Native fast path unchanged.** `_windows` is still built from
   `WindowsRectangleList` with the same z-order/child/client/top-level rules.
   Native child HWNDs win immediately, exactly as in v21.
2. **UIA refinement for non-HWND controls.** When `DetectControls` is true and
   the native candidate is a top-level window or its client area, a UI
   Automation tree walk finds the deepest visible control containing the cursor.
   It prefers the nearest interactive ancestor (button, menu item, list item,
   tab, tree item, data item, etc.), picks the smallest containing sibling, and
   rejects window-sized or title-bar/caption elements. The result is clipped to
   the native window rectangle.
3. **Immediate native hover, async refinement.** The native rectangle is shown
   immediately. The UIA query is debounced by 40 ms and runs on a background
   task; results are marshaled back to the UI thread and validated against the
   current pointer position, top-level window and interaction state. A version
   counter and cancellation token discard stale results. The CTS is disposed by
   the task itself to avoid disposal races.
4. **Click-to-select.** Pressing starts a best-effort UIA query for the press
   point without blocking the drag. On release without movement, the overlay
   waits up to 300 ms for that result; if it finds a control, the control
   rectangle is selected, otherwise the native client-area/top-level fallback is
   used. A movement of 4 px or more cancels the press query and starts a normal
   manual drag.
5. **Title bar guard.** If the cursor is outside the native client area (title
   bar/non-client chrome), UIA is skipped and the whole-window hover is kept, as
   in v21.
6. **Settings respected.** `DetectControls = false` disables UIA entirely;
   `DetectWindows = false` leaves `_windows` empty and disables hover. Existing
   `QuickCapture`, multi-region and mouse-action behavior is untouched.

## Verification

Environment: Windows 11 build 10.0.26300, 1920×1200 at 125%, .NET 10, Release x64.

Comparison method: ShareX v21.0.0 was cloned at `V:\repos\ShareX-v21` and
compared at source level (`RegionCaptureForm`, `ShapeManager`,
`WindowsRectangleList`, `RegionCaptureOptions`). The v21 WinForms app itself was
not launched in this environment because it targets `net9.0-windows` and only the
.NET 10 SDK/runtime is installed; the Stohs behavior was validated against the
v21 algorithm and the dedicated smoke test below.

| Test | Result | Evidence |
| --- | --- | --- |
| Build `Stohs.sln` Release x64 | **Pass** — 0 warnings, 0 errors | build log |
| Hover over Stohs `Capture` nav button | **Pass** — 249×39 button outlined, not the 1125×878 window | `verification/region-capture/hover-control.png` |
| Fast click (50 ms after moving) on the button | **Pass** — saved PNG 249×39 | smoke summary |
| Normal click after hover | **Pass** — saved PNG 249×39 | smoke summary |
| Manual drag 300×200 | **Pass** — saved PNG 300×200 (also 301×201 in a manual run) | smoke summary |
| Hover over title bar | **Pass** — whole-window outline, no caption-button highlight | `verification/region-capture/hover-titlebar.png` |
| `DetectControls = false` | **Pass** — whole-window hover, no UIA query | manual run |
| Escape during selection | **Pass** — overlay closed, no new PNG | smoke summary |
| Switch to annotation tool and back | **Pass** — annotation toolbar active; region hover returns | manual run |
| UI smoke / other features | **Pass** — existing `tests/ui-smoke.ps1` still passes | `verification/ui-smoke-log-tail.txt` |
| End-to-end smoke script | **Pass** — 10/10 steps | `verification/region-capture/smoke-summary.txt` |

The dedicated `tests/region-capture-smoke.ps1` summary:

```text
[PASS] 1. Launch or reuse Stohs
[PASS] 2. Find main window and dismiss start screen
[PASS] 3. Resolve Capture nav target
[PASS] 4. Trigger region capture (CLI forwarding)
[PASS] 5. Wait for Region capture window and move over Capture nav item
[PASS] 6. Click Capture nav item and verify control-sized PNG (249x39)
[PASS] 7. Drag 300x200 region and verify dimensions (300x200)
[PASS] 8. Press Escape and verify no new PNG
[PASS] 9. Exit Stohs gracefully
[PASS] 10. Write summary
```

## Comparison with v21

- v21's native child-window hover is preserved for classic Win32 apps; native
  child HWNDs still win over UIA.
- v21's client-area-before-full-window priority is preserved as the fallback
  when UIA returns no control.
- v21's click-without-drag selection and QuickCrop behavior are preserved.
- v21's manual drag remains the override for any movement ≥4 px.
- The new UIA layer is the Avalonia-era equivalent of v21's `EnumChildWindows`
  child controls: it restores component-level hover for frameworks that do not
  create child HWNDs.
- Chromium/Electron/WebView2 child content HWNDs still select the native content
  rectangle, matching v21. Individual web elements are not detected unless the
  browser exposes them through UI Automation (Chrome's default UIA tree exposes
  a content pane, not the tab strip).

## Known limitations

- A hung accessibility provider can leave a background UIA query running; the
  UI thread is not blocked and stale results are discarded, but there is no hard
  kill for a COM call already inside a provider.
- UIA is best-effort; apps without a UIA provider fall back to the native
  client-area/top-level hover.
- `QuickCapture = false` keeps the selected control editable instead of closing
  immediately, matching the existing setting semantics.
- Multi-region mode was not part of this change; its existing behavior is
  preserved.
