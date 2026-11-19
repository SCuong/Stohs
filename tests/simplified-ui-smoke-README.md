# Simplified Stohs UI smoke test

`simplified-ui-smoke.ps1` verifies the simplified screenshot-app UI through
Windows UI Automation (UIA), a real 300x200 region-capture drag, and the
clipboard. It is written for Windows PowerShell 5.1.

The script is UTF-8 with BOM because it contains English and Vietnamese labels.
It uses only a small amount of P/Invoke for mouse input, keyboard input, window
focus, and clipboard sequence checks; the UI inspection and screenshots use UIA
and `System.Drawing`.

## Prerequisites

- Build the app first:

  ```powershell
  dotnet build Stohs.sln -c Release -p:Platform=x64
  ```

- Run in an interactive, unlocked desktop session at the same integrity level
  as Stohs. UIA cannot inspect an elevated Stohs process from a non-elevated
  PowerShell process.
- Close any other app that owns the same global hotkeys, or expect the usual
  hotkey warning. The script starts Stohs with `-NoHotkeys`.
- The primary screen must be large enough for a 300x200 region (about 360x260
  logical pixels or larger).
- The default after-capture job must include both `SaveImageToFile` and
  `CopyImageToClipboard`. The script reads `ApplicationConfig.json` and reports
  the configured job, but it never changes settings.

## Usage

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\simplified-ui-smoke.ps1
```

Reuse an already running instance:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\simplified-ui-smoke.ps1 -ReuseExisting
```

Keep Stohs running after the test:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\simplified-ui-smoke.ps1 -KeepRunning
```

Optional parameters:

- `-Exe <path>`: path to `Stohs.exe`. Default:
  `..\Stohs\bin\Release\win-x64\Stohs.exe`.
- `-OutDir <path>`: artifact folder. Default:
  `..\artifacts\tests\simplified-ui-smoke`.
- `-ReuseExisting`: use an already running Stohs process instead of starting a
  new one.
- `-KeepRunning`: do not send `-ExitStohs` when the test finishes.
- `-NoReuseFallback`: if the newly started process exits immediately, fail
  instead of reusing an existing Stohs process. This is useful when testing the
  harness itself.

Exit code is `0` when every check passes and `1` when any check fails.

## Checks performed

1. **Main navigation contains** Capture, Tools, History, Screenshots folder,
   Application settings, Task settings, Hotkey settings, and About.
2. **Main navigation does not contain** Upload, Workflows, After upload,
   Destinations, Destination settings, Custom uploader, Stats, Debug, Donate,
   Follow, or Discord.
3. **Quick capture buttons** exist for Region, Window, Monitor, Screen
   recording, and GIF. The Region button is clicked, the region capture window
   must open, Escape is pressed, and no new PNG may be created.
4. **Capture menu** (opened by clicking the first navigation item) contains
   Region, Window, Monitor, Screen recording, and GIF. It must not contain
   AutoCapture, Upload, Transparent region, or Last region.
5. **Task Settings navigation** contains Image, Capture, Region capture,
   Screen recorder, and Image editor. It must not contain Upload, OCR, Watch
   folders, Actions, or Mouse highlighter.
6. **Application Settings navigation** contains General, Theme, Paths, Main
   window, History, and Advanced. It must not contain Upload, Proxy, or Print.
7. **Capture save/copy flow**: runs `Stohs.exe -portable -NoHotkeys
   -RectangleRegion`, drags a 300x200 region, waits for the capture to finish,
   and asserts:
   - a new PNG under `<exe>\Stohs\Screenshots` is about 300x200 (tolerance
     8 px);
   - the clipboard contains an image (Win32 CF_BITMAP/CF_DIB/CF_DIBV5, with
     `Get-Clipboard -Format Image` as a fallback);
   - the clipboard sequence number changed, so a pre-existing image cannot
     produce a false pass.
8. **After-capture/editor handling**: if an after-capture or editor window
   appears, the script invokes Continue/OK or sends Enter. If the window still
   does not close, it sends Escape and records a WARN. The normal quick-capture
   path should save and copy immediately without such a window.
9. **Exit**: sends `-portable -ExitStohs` and waits for the process to exit.
   If the app does not exit within 10 seconds, the result is a WARN; the script
   does not force-kill the process.

## Artifacts

The default artifact folder is `artifacts\tests\simplified-ui-smoke`:

- `01-main.png` - main window.
- `02-capture-menu.png` - main window with the Capture menu open.
- `03-task-settings.png` - Task Settings window.
- `04-application-settings.png` - Application Settings window.
- `summary.txt` - per-check PASS/FAIL/WARN details, notes, assumptions, and
  artifact paths. It is written as UTF-8 with BOM.
- The captured PNG path is also listed in the summary.

## Language handling

The script contains English labels and Vietnamese labels from the current
`Strings.vi-VN.resx` resources. Labels are normalized before comparison:

- trailing `...` and Unicode ellipsis are ignored;
- trailing `.` and `:` are ignored;
- whitespace is collapsed;
- comparisons are case-insensitive.

Both English and Vietnamese variants are accepted for every checked item.
Other UI languages are not supported; a missing label is reported as a failure
with the available labels in the summary.

## Implementation notes

- The main navigation and quick capture buttons are expected to be Avalonia
  `Button` controls whose visible label is a child `TextBlock`. The script also
  falls back to `AutomationProperties.Name` when a button has no text child.
- Settings navigation is expected to be the `SettingsNavigation` TreeView. The
  script expands every `TreeItem` and reads its text child.
- The Capture menu is an Avalonia `ContextMenu`; its items are searched as
  `MenuItem` controls.
- The region capture window is identified by UIA class
  `RegionCaptureWindow`, or by a screen-covering window whose title matches
  Region capture / Chup theo vung.
- The script moves the real mouse to click the Capture navigation item and to
  drag the region. It saves and restores the previous cursor position around
  those actions. The Region quick-capture button is invoked through UIA first;
  a mouse click is only a fallback.
- Screenshots use `CopyFromScreen` after focusing the target window, so the
  test needs an unlocked desktop.
- `-ReuseExisting` assumes the running instance was started with `-portable`;
  the screenshot folder is always resolved as `<exe>\Stohs\Screenshots`.
- If `ApplicationConfig.json` uses a custom screenshots path, the script notes
  it but still performs the primary assertion against the portable
  `Stohs\Screenshots` folder, as required by the smoke test.
- The capture flow overwrites the clipboard with the captured image. Do not run
  the test while clipboard contents must be preserved.
- Pressing Continue in an after-capture window can change the in-memory
  after-capture selection for that task. The script does not save settings; the
  normal quick-capture path is expected to avoid the window entirely.

## Troubleshooting

- **Main window not found**: make sure Stohs is not running elevated when
  PowerShell is not elevated. Try starting Stohs manually and rerun with
  `-ReuseExisting`.
- **Region capture did not open**: another instance may be starting or shutting
  down, or the single-instance command router may still be initializing. Wait a
  few seconds and rerun. Do not run multiple test instances at once.
- **No new PNG**: check `ApplicationConfig.json` -> `DefaultTaskSettings` ->
  `AfterCaptureJob` includes `SaveImageToFile`, and that the screenshots folder
  is writable. A custom screenshots path is reported in the summary.
- **Clipboard image missing**: check `AfterCaptureJob` includes
  `CopyImageToClipboard`. If the sequence number did not change, a clipboard
  manager may have intercepted the copy; the check is reported as FAIL because
  the image may be stale.
- **Task/Application Settings labels missing**: the settings navigation may
  have been redesigned again. The summary lists every available navigation
  label so the label table can be updated.
- **Antivirus/AMSI blocks the script**: the script intentionally keeps P/Invoke
  small and uses UIA plus managed screen capture. Verify the checked-in file is
  intact and run it from an allowed path. The script does not download or
  execute remote content.
