# Stohs

Stohs is a Windows screenshot app for capturing regions, windows and monitors,
annotating images, saving or copying captures, and recording the screen as video
or GIF. It is derived from [ShareX](https://github.com/ShareX/ShareX).

The November 2026 [v22.2.0 portable release](https://github.com/SCuong/Stohs/releases/tag/v22.2.0)
was built before the screenshot-focused development changes now on `main`.
See the [release documentation](docs/releases/v22.2.0/README.md) for the
checksum, feature parity matrix and evidence from the tagged build.

## Requirements

- Windows 11 22H2 or later (the main application targets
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
| `Stohs.ImageEditor` / `Stohs.ImageEditor.App` | Screenshot annotation editor and standalone host |
| `Stohs.PhotoEditor` | Layer-based photo editor |
| `Stohs.ImageEffectsLib` | Image effect pipeline and editor |
| `Stohs.ScreenCaptureLib` | Screen capture, region editor and recording UI |
| `Stohs.ScreenRecordingLib` | Windows Graphics Capture / Media Foundation recording |
| `Stohs.Tools` | Standalone tools exposed by the application |
| `Stohs.UploadersLib` | Upload destinations, OAuth, URL shorteners, remote storage |
| `Stohs.NativeMessagingHost` | Browser extension native messaging host |
| `Stohs.Setup` | Installer, portable and Microsoft Store packaging |
| `Stohs.Steam` | Steam launcher wrapper |
| [`docs/`](docs/README.md) | Architecture, release history, regression evidence and performance data |
| [`tests/`](tests/README.md) | Windows smoke and regression harnesses |
| `Scripts/` | Translation and license maintenance |
| `artifacts/` | Ignored output. `release/` holds the verified portable ZIP and checksum locally, `tests/` holds test results, and `ci/` holds CI staging. |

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
