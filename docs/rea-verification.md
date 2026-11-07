# REA assessment for Stohs verification

## Conclusion

REA (`rea-agents` 6.8.0, https://github.com/morluto/rea) is a reverse-engineering
CLI/MCP server. It is **not suitable as the primary UI verification tool for
Stohs on Windows**:

- No Windows UI Automation driver.
- No WinAppDriver/FlaUI integration.
- No native Windows window screenshot operation.
- Native UI observation is macOS-only; desktop capture is Linux/X11-only;
  process capture does not support native Windows.
- .NET analysis is static and does not execute the app.

REA remains useful for:

- Static .NET assembly inspection (`inspect-managed-artifact`,
  `inspect-managed-members`, `compare-managed-members`).
- Static deployment inventory (`inspect-desktop-application`).
- Optional native Frida instrumentation (`instrument-with-frida`).

## Recommended verification stack

Use Windows PowerShell 5.1 + UI Automation + `System.Drawing`/PrintWindow, as
implemented in `tests/`:

- `tests/capture-window.ps1` — enumerate Stohs windows and capture a specific
  window with `PrintWindow` (works even when occluded).
- `tests/invoke-and-capture.ps1` — find a nav/menu text, invoke its parent button,
  wait for a window and capture it.
- `tests/invoke-recorder-button.ps1` — drive the screen-recorder overlay.
- `tests/local-upload-server.ps1` — local HTTP endpoint for custom uploader tests.
- `tests/ui-smoke.ps1` — repeatable smoke run.

Prerequisites:

- Windows interactive desktop session (not Session 0).
- Same integrity level as Stohs (elevated if Stohs is elevated).
- .NET 10 SDK for building.
- Optional `ffprobe` for recording metadata checks.

## Why this is better than REA here

Avalonia 12 exposes a Windows UIA provider. The harness can find the main window,
invoke navigation buttons, wait for child windows, capture them with
`PrintWindow`, and assert process/window state. It does not need Frida, a device,
or a native decompiler. It also exercises the actual packaged `Stohs.exe`, not a
static analysis of the DLL.

## Optional REA static checks

```powershell
npx.cmd -y rea-agents@latest inspect-managed-artifact `
  'V:\repos\Stohs\Stohs\bin\Release\win-x64\Stohs.dll' --json

npx.cmd -y rea-agents@latest inspect-managed-members `
  'V:\repos\Stohs\Stohs\bin\Release\win-x64\Stohs.dll' `
  --type Stohs.MainWindow --json
```

These confirm that the expected types and strings are present in the binary, but
they do not replace the UI smoke tests.

## Note

The REA analysis was performed read-only. No REA installation or configuration
was changed in the Stohs repository.
