# Upstream architecture (ShareX 22.2.0 baseline)

Stohs was imported from ShareX develop at upstream commit
`6800f9cae2e070d412fc44cae09c9e1858fed008` (version 22.2.0). This document maps
the inherited architecture so future changes do not accidentally remove features.

## Solutions and projects

| Project | Output | Target | Purpose |
| --- | --- | --- | --- |
| `Stohs` | WinExe | `net10.0-windows10.0.22621.0` | Main app, startup, capture orchestration, task engine, settings, integrations |
| `Stohs.Avalonia` | Library | `net10.0` | Shared Avalonia bootstrapper, theme, styles, dialogs, desktop services, colour picker |
| `Stohs.HelpersLib` | Library | `net10.0-windows` | Win32/clipboard/file/URL/registry helpers, settings base, update checker, tray, native messaging |
| `Stohs.HistoryLib` | Library | `net10.0-windows` | SQLite history, image history and stats |
| `Stohs.ImageEditor` | Library | `net10.0` | Annotation/screenshot editor and its image-effect catalogue |
| `Stohs.ImageEditor.App` | WinExe | `net10.0` | Standalone editor development harness |
| `Stohs.PhotoEditor` | Library | `net10.0-windows10.0.22621.0` | Layer-based photo editor |
| `Stohs.ImageEffectsLib` | Library | `net10.0-windows` | Legacy image-effect presets and `.sxie` packaging |
| `Stohs.ScreenCaptureLib` | Library | `net10.0-windows` | Screen capture, region editor, scrolling capture, FFmpeg recorder UI |
| `Stohs.ScreenRecordingLib` | Library | `net10.0-windows10.0.22621.0` | Windows Graphics Capture / Media Foundation native recorder |
| `Stohs.Tools` | Library | `net10.0-windows10.0.22621.0` | 30 standalone tools and their windows |
| `Stohs.UploadersLib` | Library | `net10.0-windows` | Upload destinations, OAuth, shorteners, sharing, custom uploaders |
| `Stohs.NativeMessagingHost` | WinExe | `net10.0-windows` | Browser extension stdio bridge |
| `Stohs.Setup` | Exe | `net10.0-windows` | Inno Setup, portable/debug ZIP, Store packaging, checksums |
| `Stohs.Steam` | WinExe | `net48` | Steam launcher/updater/uninstaller |
| `Stohs.Icons` | Library | `net10.0` | Vector icon catalogue |

`Stohs.sln` contains all projects. `Stohs.ImageEditor.sln` contains the editor,
editor app, Avalonia foundation and icons.

## Startup and lifecycle

1. `Stohs/Program.cs` initialises diagnostics, command line, system policy
   (`HKLM/HKCU\SOFTWARE\Stohs`), personal path and logging.
2. `PersonalPathManager` resolves the personal folder in this order: `-sandbox`,
   `-portable`, `Portable` marker, registry `PersonalPath`, `PersonalPath.cfg`,
   default `Documents\Stohs`.
3. `SingleInstanceManager` uses a Stohs mutex and named pipe. A second instance
   forwards its arguments to the first.
4. `AvaloniaBootstrapper` starts the Avalonia lifetime with
   `ShutdownMode.OnExplicitShutdown`.
5. `SettingManager.LoadInitialSettings` loads `ApplicationConfig.json`,
   `UploadersConfig.json` (DPAPI-capable) and `HotkeysConfig.json`, then
   connects the SQLite history.
6. `MainForm` owns the Win32 hotkey host and tray icon. `MainWindowIntegration`
   builds the main window and tray menu.
7. `ApplicationLifecycle` handles graceful close, restart, restart-as-admin and
   task shutdown.

## Capture pipeline

- `CaptureBase` applies delay, hides the main window/desktop icons, plays the
  capture sound, then passes the image to `UploadManager`.
- Capture classes in `Stohs/CaptureHelpers`: fullscreen, active window, window,
  monitor, active monitor, region, transparent region, custom region, custom
  window, last region.
- `Stohs.ScreenCaptureLib` contains GDI capture, HDR/DXGI capture, the Avalonia
  region window, magnifier, toolbar, multi-region support and scrolling capture.
- Region capture embeds `Stohs.ImageEditor` for annotation. The default workflow
  is selection → annotation editor → copy/save/upload.
- Recording has two engines: native Windows Graphics Capture + Media Foundation
  (H.264/AAC MP4 or adaptive GIF) and FFmpeg (any codec/container, GIF, two-pass).
  `ScreenRecordManager` orchestrates the setup bar, recording overlay, pause,
  restart, abort, audio, camera and after-record tasks.

## Task engine

`TaskManager` runs `WorkerTask` instances on STA threads. A task passes through:

1. after-capture jobs (beautify, effects, annotate, photo editor, copy, pin,
   print, save, thumbnail, actions, clipboard file/path, Explorer, analyse, QR,
   OCR, before-upload, upload, delete);
2. file jobs (external actions, copy, show, analyse, QR);
3. upload (retry, large-file warning, progress, early URL copy);
4. after-upload jobs (after-upload window, shorten, share, copy URL, open URL,
   QR, delete).

`TaskSettings` contains the workflow, destinations, image/capture/upload/tools/
advanced settings, external programs and watch folders. `GetSafeTaskSettings`
merges default settings into workflow-specific overrides.

## Upload system

- `UploadersLib` has image, text, file, URL-shortener and URL-sharing services.
  `UploaderFactory` discovers services by reflection.
- `CustomUploaderItem` implements `.sxcu` uploaders, with request methods, bodies
  (multipart, form, JSON, XML, binary), headers, arguments and response parsing
  functions (`{json:...}`, `{regex:...}`, `{responseurl}`, etc.).
- OAuth support covers Dropbox, OneDrive, Google Drive, Box, Flickr, Imgur,
  GitHub Gist, Bitly and others. Built-in OAuth apps use the upstream callback.
- Remote storage providers: Amazon S3, FTP/FTPS and SFTP.
- The native messaging host reads length-prefixed JSON from stdin, writes a temp
  file and launches `Stohs.exe -NativeMessagingInput`.

## Editors

- `Stohs.ImageEditor`: annotation tools, background/beautify panel, ~235 image
  effects, crop/resize/rotate/flip, insert image/emoji, toolbar customisation,
  undo/redo, zoom/pan, task callbacks for copy/save/upload/print/pin.
- `Stohs.PhotoEditor`: layered document model, raster/shape/text/smart-object/
  fill/frame/group/adjustment layers, blend modes, masks, clipping, layer styles,
  brushes, selections, paths, text, filters, adjustments, panels, dialogs,
  project serialisation and export.
- `Stohs.ImageEffectsLib`: legacy preset system used by the after-capture
  "Add image effects" task and the standalone Image Effects tool.

## Tools

`Stohs.Tools` exposes 30 tools: colour picker, screen colour picker, ruler,
mouse highlighter, pin to screen, image editor, photo editor, beautifier, image
effects, image viewer, background remover, image comparer, icon converter, image
combiner, splitter, resizer, converter, watermark, thumbnailer, video converter,
trimmer, thumbnailer, GIF maker/trimmer, video player, analyse image, OCR, QR,
hash checker, metadata viewer/stripper, directory indexer, clipboard viewer,
borderless window, inspect window, network monitor, monitor test and remote
storage browser.

## Settings, UI and localisation

- Main window navigation: Capture, Upload, Workflows, Tools, After capture,
  After upload, Destinations, Application settings, Task settings, Hotkey
  settings, Destination settings, Custom uploader settings, Screenshots folder,
  History, Image history, Stats, Debug, Donate, Follow, Discord, About.
- Application settings pages: General, Theme, Integration, Paths, Settings, Main
  window, Clipboard formats, Upload, History, Print, Proxy, Advanced.
- Task settings pages: General/Notifications, Image/Effects/Thumbnail, Capture/
  Region capture/Screen recorder/OCR, Upload/File naming/Clipboard upload/
  Uploader filters, Tools/Image editor/Mouse highlighter, Actions, Watch folders,
  Advanced.
- Destination settings are generated per uploader with account editors.
- 29 languages per localised project, with translation validation scripts.
- Themes: dark/light, system theme/accent, modern/legacy icon packs.

## Tests and packaging

- The upstream tree has **no automated test projects**. Stohs adds a PowerShell
  UI smoke harness under `tests/`.
- Packaging: Inno Setup installer, portable/debug ZIPs, Steam launcher, MSIX/
  AppX and WinGet manifests. These identities were rebranded but not published.

## Highest-risk areas for future changes

1. Identity constants (mutex, installer AppId, personal folder, registry keys).
2. Assembly/resource URIs (`avares://Stohs.*`, `ResourceManager` base names,
   embedded logical names).
3. Settings serialisation and enum names.
4. Native messaging host IDs and browser extension compatibility.
5. OAuth callback and API registrations.
6. The two capture-recording engines and the two image-effect systems.
7. `TaskHelpers.cs` and the region capture window, which are large monoliths.
8. The absence of upstream tests: every change needs UI verification.
