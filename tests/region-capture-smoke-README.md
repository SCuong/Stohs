# Region capture smoke test

`region-capture-smoke.ps1` is a Windows PowerShell 5.1 end-to-end check for the
region capture control detection change (clicking a UI Automation control inside
the region capture overlay should capture that control, not the whole window).

It uses only Stohs command-line commands, never global hotkeys, so ShareX can stay
running and is not modified.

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

## Run

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\region-capture-smoke.ps1
```

Options:

| Option | Meaning |
| --- | --- |
| `-Exe <path>` | Use a different `Stohs.exe`. Defaults to `Stohs\bin\Release\win-x64\Stohs.exe`. |
| `-OutDir <path>` | Write artifacts somewhere else. Defaults to `artifacts\region-capture-smoke`. |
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
   screen or a hotkey warning if present, and saves a window screenshot.
3. Resolves the `Capture` navigation item. It prefers the exact `Capture` UIA
   element rectangle; if that is not exposed, it picks the first UIA Button in the
   left navigation column, then falls back to `main window left + 60, top + 80`.
   The chosen rectangle and click point are printed and written to the summary.
4. Runs `Stohs.exe -portable -NoHotkeys -RectangleRegion` (single-instance
   forwarding) and waits for the `Region capture` window.
5. Moves the DPI-aware mouse cursor over the `Capture` nav item and captures the
   overlay for evidence.
6. Clicks once, waits for the capture task, then checks the newest PNG under the
   portable `Stohs\Screenshots` folder. The PNG must be control-sized
   (width < 400, height < 100, and at least 40x15). A whole-window or full-screen
   image fails this step.
7. Opens region capture again, drags a 300x200 region in an empty area away from
   the capture toolbar and taskbar, and checks that the newest PNG is about
   300x200 (within 5 pixels).
8. Opens region capture a third time, presses Escape, and checks that no new PNG
   appears.
9. Sends `-ExitStohs` and waits for a graceful exit. It force-stops Stohs only if
   the graceful exit does not finish within 15 seconds.

## Pass/fail

The overall result is **PASS** only when every step passes:

- The main window and `Region capture` overlay are found.
- A single click over the `Capture` nav item saves a control-sized PNG. This is
  the regression check for the UIA control detection change.
- A 300x200 drag saves a roughly 300x200 PNG.
- Escape cancels without creating a file.
- Stohs exits gracefully.

Warnings (for example, a stale reused process or a failed optional overlay
screenshot) do not fail the run, but they are listed in the summary.

## Artifacts

Everything is written to `artifacts\region-capture-smoke\` by default:

- `summary.txt` - human-readable result with every step, window titles, the
  chosen nav target, screenshot paths and dimensions.
- `summary.json` - the same information as JSON.
- `01-main-window.png` - the main window before the test.
- `02-region-overlay.png` - `PrintWindow` capture of the region capture overlay.
- `03-region-hover.png` - DPI-aware screen crop with the cursor over `Capture`.
- `04-region-drag.png` - screen crop taken during the 300x200 drag.
- `05-region-before-escape.png` - the overlay just before Escape.

Nothing is uploaded. Captures stay in the artifact folder and the portable
`Stohs\Screenshots` folder.

## Notes

- The script moves the real mouse and briefly takes over the desktop. Do not use
  the mouse or keyboard while it runs.
- It assumes the English UI for the window title `Region capture` and the nav item
  `Capture`.
- The `width < 400`, `height < 100` control-sized thresholds assume a display
  scale of 200% or less. At 125% the nav button is about 249x39 physical pixels.
- It does not modify ShareX, hotkeys, or the Stohs configuration.
- The test is not committed; run it from the repository root or pass absolute
  paths.
