# Region capture smoke test

`region-capture-smoke.ps1` is a Windows PowerShell 5.1 end-to-end check for the
region capture control detection change and the ShareX 21-style hover rendering.
Clicking a UI Automation control inside the region capture overlay should capture
that control, not the whole window. The hover chrome should draw a black solid +
white animated 5/5 border (marching ants at about 15 px/s), animate the hover frame
for 200 ms, and show a cursor-following magnifier.

It uses only Stohs command-line commands, never global hotkeys, so ShareX can stay
running and is not modified. The Stohs UI language does not have to be English.

## Prerequisites

- Build the Release x64 app first:

  ```powershell
  dotnet build Stohs.sln -c Release -p:Platform=x64
  ```

- Run in an interactive desktop session at the same integrity level as Stohs.
- Close any other Stohs dialogs or windows so the main window is the only large
  Stohs window. The script dismisses the start screen and message boxes, but it
  does not close settings or editor windows.
- If you reuse an existing Stohs instance, restore its main window first; the
  script does not find an instance that is hidden only in the tray.
- The default task settings must save captures to PNG
  (`AfterCaptureJob` includes `SaveImageToFile`). The script does not change the
  configuration.
- The default region capture options should use `QuickCapture = true`. If a
  selection remains open after a click or drag, the script sends Enter as a
  fallback and records a warning.
- The UI may be English or localized (for example Vietnamese). The script finds
  the region capture window by its full-monitor bounds and `Avalonia-*` class, and
  resolves the first left-nav button by geometry. An English `Capture` name lookup
  is kept only as a bonus.

## Run

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\region-capture-smoke.ps1
```

Options:

| Option | Meaning |
| --- | --- |
| `-Exe <path>` | Use a different `Stohs.exe`. Defaults to `Stohs\bin\Release\win-x64\Stohs.exe`. |
| `-OutDir <path>` | Write artifacts somewhere else. Defaults to `artifacts\tests\region-capture-smoke`. |
| `-ExistingProcessId <pid>` | Use a specific running Stohs process. It must be `Stohs.exe`. |
| `-KeepRunning` | Do not send `-ExitStohs` at the end. |
| `-FailOnStaleProcess` | Fail if a reused process started before the current `Stohs.exe` was written. |

If a Stohs process is already running, the script reuses it instead of starting a
second instance. The summary says which mode was used and warns when the running
process may be older than the current build. To test a fresh build, close the old
Stohs instance first (or use `-FailOnStaleProcess` to make the stale case fail).

## What it does

1. Starts `Stohs.exe -portable -NoHotkeys`, or reuses a running Stohs process.
2. Finds the main window through UI Automation, dismisses the first-run start
   screen or a hotkey warning if present, saves a window screenshot, and records
   the window render scaling.
3. Resolves the first left-nav button structurally: it finds the leftmost
   `ScrollViewer` Pane and takes its Buttons (`ClassName = Button`), then filters
   by the left-column geometry (below the title bar, left of the window
   midpoint). If the pane is not exposed, it falls back to the same geometry over
   all Buttons. This is the language-independent path. If the UI happens to expose
   a `Capture` name, that lookup is used first as a bonus. The script also
   resolves a second nav/control target for the hover-animation check. The chosen
   rectangles and click points are printed and written to the summary.
4. Runs `Stohs.exe -portable -NoHotkeys -RectangleRegion` (single-instance
   forwarding) and waits for the region capture window. The window is identified
   by its full-monitor bounds and `Avalonia-*` native class, not by the English
   title. `Region capture` and the known localized title are only fallbacks.
5. Moves the DPI-aware mouse cursor over the first nav button and captures the
   overlay for evidence.
5c. Captures two overlay frames about 190 ms apart and compares a narrow band of
   pixels around the UIA target rectangle perimeter. At least 20 samples across
   at least 2 edges must change, which proves the white 5/5 dash is moving. If the
   UIA band is quiet, the script detects the actual black/white border line within
   40 px of the UIA rectangle and retries. This is a hard PASS/FAIL check; a
   missing UIA rectangle or a failed screen capture is a WARN instead.
5d. Moves from the first nav button to the second nav/control target and captures
   five frames at roughly 0, 40, 80, 120 and 160 ms, plus a settled frame. It
   detects the outlined rectangle in each frame and checks that at least two
   edges are between the old and new rectangles in at least one intermediate
   frame (thin adjacent controls can hide the other edges behind the area label
   or the magnifier). This is **WARN-only** because compositor/frame timing can
   miss the 200 ms window.
5e. Moves the cursor between two points 200 px apart and captures a frame at each.
   It detects the magnifier (white outer ring + black inner ring, circle or
   square) and checks that its center moved by roughly the same delta. If ring
   detection is unreliable it falls back to frame-difference blobs. This is
   **WARN-only**.
6. Clicks the first nav button, waits for the capture task, then checks the newest
   PNG under the portable `Stohs\Screenshots` folder. The PNG must be control-sized
   (width < 400, height < 100, and at least 40x15). A whole-window or full-screen
   image fails this step.
7. Opens region capture again, drags a 300x200 region in an empty area away from
   the capture toolbar and taskbar, and checks that the newest PNG is about
   300x200 (within 5 pixels).
8. Opens region capture a third time, presses Escape, and checks that no new PNG
   appears.
9. Sends `-ExitStohs` and waits for a graceful exit. It force-stops Stohs only if
   the graceful exit does not finish within 15 seconds.

## Pass/fail and WARN semantics

The overall result is **PASS** only when every step passes:

- The main window and region capture overlay are found.
- A single click over the first nav button saves a control-sized PNG. This is the
  regression check for the UIA control detection change.
- The hover border visibly changes between two frames (marching ants).
- A 300x200 drag saves a roughly 300x200 PNG.
- Escape cancels without creating a file.
- Stohs exits gracefully.

Step 5c is a hard visual check: if the border band does not change, the run fails.
Steps 5d and 5e are **WARN-only**. A missed intermediate frame, a compositor
hiccup, a magnifier that cannot be detected, or a different magnifier shape does
not fail the run; the summary records the evidence and the reason. Other warnings
(for example, a stale reused process or a failed optional overlay screenshot) also
do not fail the run, but they are listed in the summary.

## Artifacts

Everything is written to `artifacts\tests\region-capture-smoke\` by default:

- `summary.txt` - human-readable result with every step, window titles, target
  rectangles, render scaling, magnifier configuration and all visual-check
  evidence paths.
- `summary.json` - the same information as JSON, including `AnimationTarget` and
  `VisualChecks`.
- `01-main-window.png` - the main window before the test.
- `02-region-overlay.png` - `PrintWindow` capture of the region capture overlay.
- `03-region-hover.png` - DPI-aware screen crop with the cursor over the first nav
  button.
- `05c-ant-frame-1.png`, `05c-ant-frame-2.png` - the two marching-ants frames.
- `05c-ant-border-1.png`, `05c-ant-border-2.png` - 3x crops around the hover
  border.
- `05d-hover-frame-1.png` ... `05d-hover-frame-5.png` - the 200 ms hover-animation
  frames.
- `05d-hover-settled.png` - the settled frame after the animation.
- `05e-magnifier-1.png`, `05e-magnifier-2.png` - the two magnifier frames.
- `05e-magnifier-crop-1.png`, `05e-magnifier-crop-2.png` - 2x crops around the
  expected magnifier panels.
- `04-region-drag.png` - screen crop taken during the 300x200 drag.
- `05-region-before-escape.png` - the overlay just before Escape.

Nothing is uploaded. Captures stay in the artifact folder and the portable
`Stohs\Screenshots` folder. Screen captures can contain personal desktop content;
keep them out of commits.

## Implementation notes and limitations

- The image analysis lives in `tests\RegionCaptureVisualChecks.cs`. The PowerShell
  script compiles it with `Add-Type -ReferencedAssemblies System.Drawing`; keep the
  file next to the script.
- The `.ps1` stays ASCII-only for Windows PowerShell 5.1. The Vietnamese region
  capture title is built from code points; it is only a fallback because the
  full-monitor bounds check is the primary identifier.
- The first left-nav button is geometry-based. Localized builds often expose the
  Button itself as `Avalonia.Controls.Grid` and put the label in a child
  TextBlock, so an English name lookup is not reliable.
- Step 5c assumes the hover border is drawn as a black solid line with a white
  5/5 dash. The band comparison itself is color-agnostic; the fallback border
  detector looks for black/white line pixels and 5/5 transitions.
- Step 5d assumes the hover frame animates for 200 ms. It targets frames at
  0-160 ms and accepts a captured frame up to 240 ms to allow for screen-capture
  overhead. If the desktop compositor or the capture rate misses the intermediate
  frames, the step warns rather than failing.
- Step 5e assumes the default magnifier is visible. The script reads
  `ShowMagnifier`, `MagnifierSize`, `UseSquareMagnifier` and `ShowInfo` from
  `ApplicationConfig.json`; if `ShowMagnifier` is false it warns and skips. It
  does not change Stohs settings.
- The script moves the real mouse and briefly takes over the desktop. Do not use
  the mouse or keyboard while it runs.
- It does not modify ShareX, hotkeys, or the Stohs configuration.
- The test and its `RegionCaptureVisualChecks.cs` helper are committed under
  `tests/`; run the script from the repository root or pass absolute paths.
