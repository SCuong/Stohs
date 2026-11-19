# Stohs UI verification harness

These scripts exercise the built `Stohs.exe` through Windows UI Automation and
`PrintWindow`. They are intentionally dependency-free (Windows PowerShell 5.1).

## Prerequisites

- Build the app first:
  ```powershell
  dotnet build Stohs.sln -c Release -p:Platform=x64
  ```
- Run in an interactive desktop session, at the same integrity level as Stohs.
- Use a disposable copy of the Release output with `-Exe` for tests that
  change portable settings. Close any running Stohs instance before launching
  the harness. Capture tests may move the mouse and replace the clipboard.
- If another app owns the default hotkeys (for example the released ShareX),
  close it or expect the hotkey registration warning. The smoke script dismisses
  the warning automatically.

## Quick start

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\ui-smoke.ps1
```

The script launches `-portable`, captures the main window, Application settings,
Task settings and About, runs a fullscreen capture through the CLI, checks the
newest log for new exceptions, and exits the app. Artifacts are written to
`artifacts\tests\ui-smoke\`.

## Individual tools

### List windows

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\capture-window.ps1 -List
```

### Capture a specific window

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\capture-window.ps1 `
  -TitleLike 'Stohs 22.*' -OutputPath artifacts\tests\main.png
```

### Open a navigation item and capture its window

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\invoke-and-capture.ps1 `
  -InvokeText 'Application settings...' `
  -WindowTitleLike 'Stohs - Application settings' `
  -OutputPath artifacts\tests\settings.png -CloseWindow
```

### Drive the recorder

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\invoke-recorder-button.ps1 `
  -AutomationId StartButton
```

### Simplified UI smoke test

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\simplified-ui-smoke.ps1
```

This UIA-only test verifies the simplified main navigation, home capture
buttons, Capture menu, Task Settings navigation and Application Settings
navigation. It avoids mouse P/Invoke so it can run even when antivirus blocks
mouse-automation scripts. Capture/save/clipboard is covered by
`region-capture-smoke.ps1`; editor annotation/crop was verified manually and is
recorded in [the simplified UI report](../docs/regression/simplified-ui.md).

### After-capture copy/save regression

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\after-capture-copy-regression.ps1
```

This is the regression harness for the after-capture checkboxes. It backs up
and restores the portable config, then verifies Copy/Save/Annotate combinations,
the AfterCaptureWindow choice, editor `AutoCopyImageToClipboard`, hotkey
inherit/override resolution, UI `TogglePattern`/mouse toggles and restart
persistence. It uses a sentinel clipboard image plus sequence number, dimensions
and pixel hash so an old clipboard image cannot be mistaken for a new capture.
See `tests/after-capture-copy-regression-README.md` and
[the after-capture report](../docs/regression/after-capture-copy-regression.md).

### Region capture hover/click smoke test

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\region-capture-smoke.ps1
```

This drives the real region capture overlay: it hovers/clicks the first left-nav
button (localized UI is supported), checks that the saved PNG is control-sized
(not the whole window), drags a 300×200 region, checks that manual drag still
works, and verifies Escape cancels without creating a file. It also samples the
overlay border to confirm the black/white marching ants move, checks the 200 ms
hover morph and confirms the magnifier follows the cursor. Those three visual
checks are WARN-only when frame timing is unreliable. See
[`region-capture-smoke-README.md`](region-capture-smoke-README.md).

### Region capture window reuse smoke test

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\region-capture-reuse-smoke.ps1
```

Checks annotation reset, cancellation, capture at a second position, and the
60-second idle trim. Results go to `artifacts\tests\region-capture-reuse-smoke\`.

### Removed capture entry-points test

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\removed-capture-features.ps1
```

This verifies that fullscreen, active-window, transparent-region and
last-region capture are absent from the Capture menu, the hotkey-tips panel, the
Hotkey settings task menu, the saved `HotkeysConfig.json` /
`ApplicationConfig.json`, and the registration log. It also confirms that
`Ctrl + Print Screen` region capture is still registered. The test moves the real
mouse to open the two menus and exits Stohs afterward.

### Local custom-uploader endpoint

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\local-upload-server.ps1
```

The server listens on `http://127.0.0.1:8099/`, saves the raw request body to
`artifacts\tests\http-upload\request-body.bin`, writes request metadata, and returns
`{"url":"http://127.0.0.1:8099/files/uploaded.bin"}`.

The [release verification report](../docs/releases/v22.2.0/verification.md)
records the custom uploader request and response used with this endpoint.

## Notes

- `PrintWindow` captures Avalonia windows even when they are occluded, which
  makes the harness reliable while the developer is using other apps.
- The start screen and message boxes are normal Avalonia windows and can be
  closed with `WindowPattern.Close` or their buttons.
- Full-screen/region captures can contain personal desktop content. Keep those
  files out of commits; the verification report only commits UI screenshots that
  do not contain personal content.
