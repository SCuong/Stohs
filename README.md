# Stohs

Stohs is a Windows screen capture, screen recording, file sharing and productivity
application. It is a fork of [ShareX](https://github.com/ShareX/ShareX), rebuilt and
rebranded with the goal of preserving the complete ShareX feature set before any
redesign or simplification work is considered.

> **Project status:** feature-parity fork. The application is built from the ShareX
> 22.2.0 source tree (upstream commit `6800f9cae2e070d412fc44cae09c9e1858fed008`) and
> is being systematically rebranded, built and verified on Windows. The first
> portable release is [v22.2.0](https://github.com/SCuong/Stohs/releases/tag/v22.2.0).
> See [`docs/feature-parity.md`](docs/feature-parity.md) for the verification matrix
> and [`docs/verification.md`](docs/verification.md) for the test evidence.

## What Stohs includes

Stohs inherits the full ShareX feature surface, including:

- Fullscreen, active window, active monitor, region, last region, custom region,
  transparent region, window, monitor and scrolling captures.
- Screen recording, GIF recording, camera overlay and FFmpeg device support.
- The region capture editor with every annotation tool, image effects, OCR, QR
  scanning and the colour picker.
- The image editor and the layer-based photo editor.
- The complete task/workflow engine: after-capture and after-upload tasks, actions,
  watch folders, hotkeys, quick task menu, actions toolbar, history and recent tasks.
- The uploader library: file, image and text uploaders, URL shorteners, sharing
  services, custom uploaders, S3/FTP/SFTP remote storage and the native messaging
  host used by the browser extension.
- Application, task and hotkey settings, themes, localisation, portable mode,
  Windows shell integration, file associations and update checking.

No feature has been intentionally removed. Items that cannot be exercised in the
current environment are tracked as unverified rather than marked as complete.

## Requirements

- Windows 10 22H2 or later (the main application targets
  `net10.0-windows10.0.22621.0`).
- [.NET 10 SDK](https://dotnet.microsoft.com/download) for building.
- FFmpeg is only needed for the FFmpeg-based recording paths; the bundled recording
  library uses Windows Graphics Capture where available.

## Build

```powershell
dotnet build Stohs.sln -c Release -p:Platform=x64
```

The main executable is written to `Stohs\bin\Release\win-x64\Stohs.exe`.

For a portable run, create a file named `Portable` next to `Stohs.exe`; settings are
then stored in a `Stohs` folder beside the executable instead of
`Documents\Stohs`.

## Repository layout

| Path | Purpose |
| --- | --- |
| `Stohs` | Main application, capture orchestration, workflows and Avalonia UI |
| `Stohs.Avalonia` | Shared Avalonia controls, theming and desktop integration |
| `Stohs.HelpersLib` | Helpers, settings primitives, update checker, single instance |
| `Stohs.HistoryLib` | Upload/capture history database |
| `Stohs.Icons` | Vector icon system |
| `Stohs.ImageEditor` | Screenshot annotation editor |
| `Stohs.PhotoEditor` | Layer-based photo editor |
| `Stohs.ImageEffectsLib` | Image effect pipeline and editor |
| `Stohs.ScreenCaptureLib` | Screen capture, region editor and recording UI |
| `Stohs.ScreenRecordingLib` | Windows Graphics Capture / Media Foundation recording |
| `Stohs.Tools` | Standalone tools exposed by the application |
| `Stohs.UploadersLib` | Upload destinations, OAuth, URL shorteners, remote storage |
| `Stohs.NativeMessagingHost` | Browser extension native messaging host |
| `Stohs.Setup` | Installer, portable and Microsoft Store packaging |
| `Stohs.Steam` | Steam launcher wrapper |

## Licensing and attribution

Stohs is free software licensed under the **GNU General Public License v3.0**. See
[`LICENSE.txt`](LICENSE.txt) and [`NOTICE.md`](NOTICE.md).

Stohs is derived from ShareX. The original ShareX copyright notices and the GPL
licence are preserved in the source tree. The ShareX name, logo and upstream
community links remain the property of the ShareX Team and are used only for
attribution and compatibility references.

## Compatibility notes

- The custom uploader (`.sxcu`) and image effect (`.sxie`) file formats keep their
  upstream extensions so existing ShareX configuration files remain usable.
- The browser native-messaging host keeps the upstream host identifiers
  (`com.getsharex.sharex` and `firefox@getsharex.com`) so the existing ShareX
  browser extension continues to work. The executable and descriptions are Stohs
  branded.
- Built-in OAuth uploaders keep the upstream callback endpoint because those OAuth
  applications are registered against it. Replacing the endpoint requires
  registering Stohs-specific OAuth applications first.
- Stohs uses its own settings folder (`Documents\Stohs`), registry key
  (`HKCU\SOFTWARE\Stohs`), mutex and installer identity, so it does not overwrite an
  existing ShareX installation or its data.
