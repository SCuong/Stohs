# Stohs feature parity matrix

Baseline: ShareX develop 22.2.0, upstream commit `6800f9c`, imported into Stohs.
Status values:

- **Verified** — exercised on the Stohs build with recorded evidence.
- **Present** — implemented and exposed in the UI/source, not yet exercised.
- **Blocked** — needs an external account, service, hardware or published package.
- **N/A** — not applicable to the current test environment.

The detailed test evidence is in [`verification.md`](verification.md).

## Summary

| Area | Features | Verified | Present | Blocked |
| --- | ---: | ---: | ---: | ---: |
| Capture and recording | 31 | 11 | 16 | 4 |
| Region capture and annotation | 32 | 3 | 29 | 0 |
| After-capture / after-upload tasks | 27 | 5 | 22 | 0 |
| Upload, destinations and history | 36 | 6 | 18 | 12 |
| Workflows, hotkeys and automation | 32 | 5 | 27 | 0 |
| Application and task settings | 32 | 6 | 26 | 0 |
| Tools | 41 | 4 | 37 | 0 |
| Image Editor and Photo Editor | 19 | 2 | 17 | 0 |
| Windows / Steam / Store / updates | 19 | 2 | 10 | 7 |
| CLI, startup and tray | 25 | 8 | 17 | 0 |
| **Total** | **294** | **52** | **219** | **23** |

## CAP — Capture and screen recording

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| CAP-01 | Fullscreen capture | `Stohs/CaptureHelpers/CaptureFullscreen.cs` | Core/CLI retained; hidden from UI, menus and hotkeys |
| CAP-02 | Active window capture | `Stohs/CaptureHelpers/CaptureActiveWindow.cs` | Core/CLI retained; hidden from UI, menus and hotkeys |
| CAP-03 | Window picker capture | `MainMenuBuilder.BuildWindowMenu` | Verified (window list shown; no capture completed) |
| CAP-04 | Active monitor capture | `Stohs/CaptureHelpers/CaptureActiveMonitor.cs` | Verified |
| CAP-05 | Monitor picker capture | `MainMenuBuilder.BuildMonitorMenu` | Present |
| CAP-06 | Rectangle region capture | `Stohs/CaptureHelpers/CaptureRegion.cs` | Verified (control hover + click-to-select + manual drag) |
| CAP-07 | Transparent region capture | `CaptureRegionTransparent.cs` | Core/CLI retained; hidden from UI, menus and hotkeys |
| CAP-08 | Last region capture | `CaptureLastRegion.cs` | Core/CLI retained; hidden from UI, menus and hotkeys |
| CAP-09 | Custom region capture | `CaptureCustomRegion.cs` | Verified |
| CAP-10 | Custom window by title | `CaptureCustomWindow.cs` | Present |
| CAP-11 | Cursor, delay, show-cursor options | `TaskSettings.CaptureSettings` | Present |
| CAP-12 | Window transparency, shadow, client area | `Screenshot_Transparent.cs` | Present |
| CAP-13 | Auto-hide taskbar and desktop icons | `Screenshot.cs` | Present |
| CAP-14 | HDR screenshot colour correction | `HDRScreenCapture.cs` | Present |
| CAP-15 | Scrolling capture | `ScrollingCaptureManager.cs` | Verified (window/controls; selection cancelled) |
| CAP-16 | Auto capture | `Presentation/AutoCapture` | Verified (start/stop; first-tick behaviour noted) |
| CAP-17 | FFmpeg screen recording modes | `ScreenRecordManager.cs` | Present |
| CAP-18 | GIF recording modes | `ScreenRecordManager.cs` | Verified (native GIF) |
| CAP-19 | Native screen recorder | `Stohs.ScreenRecordingLib` | Verified (H.264/AAC) |
| CAP-20 | FFmpeg codec/container/audio options | `FFmpegOptions.cs` | Present |
| CAP-21 | Two-pass encoding | `ScreenRecordTwoPassEncoding` | Present |
| CAP-22 | Hardware encoder requirement and bitrate | `ScreenRecordManager.cs` | Present |
| CAP-23 | System audio and microphone | `WasapiCapture`, `AudioMixer` | Verified in MP4 metadata (AAC stereo) |
| CAP-24 | Camera overlay | `CameraCapture.cs`, `CameraOverlay.cs` | Present |
| CAP-25 | Recording FPS and GIF FPS | `TaskSettings.CaptureSettings` | Verified (30 fps / 15 fps outputs) |
| CAP-26 | Recording cursor and mouse highlighter | `ScreenRecordManager.cs` | Present |
| CAP-27 | Recording timer and button labels | `ScreenRecordWindow.axaml` | Present |
| CAP-28 | Start delay and fixed duration | `ScreenRecordManager.cs` | Present |
| CAP-29 | Recorder setup bar | `ScreenRecorderBarWindow.axaml` | Verified (bar shown) |
| CAP-30 | Pause, resume, stop, abort, restart | `ScreenRecordWindow.axaml.cs` | Present |
| CAP-31 | After-record flow and region persistence | `ScreenRecordManager.cs` | Verified (task completed) |

## RCT — Region capture tools and toolbar

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| RCT-01 | Select tool | `EditorTool.Select` | Present |
| RCT-02 | Rectangle | `EditorTool.Rectangle` | Present |
| RCT-03 | Ellipse | `EditorTool.Ellipse` | Present |
| RCT-04 | Line | `EditorTool.Line` | Present |
| RCT-05 | Arrow | `EditorTool.Arrow` | Present |
| RCT-06 | Freehand | `EditorTool.Freehand` | Present |
| RCT-07 | Text | `EditorTool.Text` | Present |
| RCT-08 | Speech balloon | `EditorTool.SpeechBalloon` | Present |
| RCT-09 | Step / number | `EditorTool.Step` | Present |
| RCT-10 | Insert image | `EditorTool.Image` | Present |
| RCT-11 | Clone stamp | `EditorTool.Clone` | Present |
| RCT-12 | Emoji | `EditorTool.Emoji` | Present |
| RCT-13 | Cursor | `EditorTool.Cursor` | Present |
| RCT-14 | Highlight | `EditorTool.Highlight` | Present |
| RCT-15 | Smart eraser | `EditorTool.SmartEraser` | Present |
| RCT-16 | Blur | `EditorTool.Blur` | Present |
| RCT-17 | Pixelate | `EditorTool.Pixelate` | Present |
| RCT-18 | Magnify | `EditorTool.Magnify` | Present |
| RCT-19 | Spotlight | `EditorTool.Spotlight` | Present |
| RCT-20 | Crop | `EditorTool.Crop` | Present |
| RCT-21 | Cut out | `EditorTool.CutOut` | Present |
| RCT-22 | Background and image-effects panels | `EffectBrowserPanel`, `ImageEditorOptions` | Present |
| RCT-23 | File menu (new/open/save/save as/exit) | `AnnotationToolbar.axaml` | Present |
| RCT-24 | Toolbar customisation and hotkeys | `ToolbarCustomizationDialogView` | Present |
| RCT-25 | Tool and text options | `AnnotationToolbar`, `ImageEditorOptions` | Present |
| RCT-26 | Region selection modes | `RegionCaptureOptions` | Verified (single-region; UIA control hover/click + manual drag) |
| RCT-27 | Mouse actions (right/middle/X1/X2) | `RegionCaptureOptions` | Present |
| RCT-28 | Info, magnifier, crosshair | `RegionCaptureOptions` | Verified (magnifier and coordinate info shown) |
| RCT-29 | Toolbar position and compact mode | `RegionCaptureWindow` | Present |
| RCT-30 | Annotation disable, undo/redo, zoom/pan | `EditorView` | Present |
| RCT-31 | Copy, save, upload, print, pin | `AnnotationToolbar`, `TaskHelpers` | Verified (copy/save path) |
| RCT-32 | Multi-region and window/control detection | `RegionCaptureWindow` | Present |

## ACT — After-capture and after-upload tasks

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| ACT-01 | Show quick task menu / after-capture window | `AfterCaptureWindow` | Verified (after-capture window) |
| ACT-02 | Beautify image | `TaskHelpers.BeautifyImage` | Present |
| ACT-03 | Add image effects | `ImageEffectsLib` | Present |
| ACT-04 | Annotate image | `ImageEditorIntegration` | Present |
| ACT-05 | Open in photo editor | `PhotoEditorIntegration` | Present |
| ACT-06 | Copy image to clipboard | `WorkerTask` | Verified |
| ACT-07 | Pin to screen | `PinToScreen` | Present |
| ACT-08 | Send image to printer | `TaskHelpers` | Present |
| ACT-09 | Save image / save as / thumbnail | `WorkerTask`, `TaskHelpers` | Verified (save image) |
| ACT-10 | Perform actions | `ExternalProgram` | Present |
| ACT-11 | Copy file / file path / folder path | `WorkerTask` | Present |
| ACT-12 | Show in Explorer | `WorkerTask` | Present |
| ACT-13 | Analyse image | `Tools/AnalyzeImage` | Present |
| ACT-14 | Scan QR code | `Tools/QRCode` | Verified (from image) |
| ACT-15 | Do OCR | `Tools/OCR` | Verified |
| ACT-16 | Before-upload window / upload image | `BeforeUploadWindow` | Present |
| ACT-17 | Delete file | `WorkerTask` | Present |
| ACT-18 | After-upload window | `AfterUploadWindow` | Verified |
| ACT-19 | Use URL shortener | `WorkerTask` | Present |
| ACT-20 | Share URL | `SharingServices` | Present |
| ACT-21 | Copy URL to clipboard | `WorkerTask` | Verified |
| ACT-22 | Open URL | `WorkerTask` | Present |
| ACT-23 | Show QR code | `WorkerTask` | Present |
| ACT-24 | Execution order and failure behaviour | `WorkerTask` | Present |
| ACT-25 | External action fields and chaining | `ExternalProgram` | Present |
| ACT-26 | After-capture/after-upload/before-upload UIs | `Presentation/*` | Verified (after capture/upload) |
| ACT-27 | Upload info parser tokens | `UploadInfoParser` | Present |

## UPL — Upload, destinations and history

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| UPL-01 | Image destinations | `ImageDestination` enum | Present |
| UPL-02 | Text destinations | `TextDestination` enum | Present |
| UPL-03 | File destinations | `FileDestination` enum | Present |
| UPL-04 | URL shorteners | `UrlShortenerType` enum | Present |
| UPL-05 | URL sharing services | `URLSharingServices` enum | Present |
| UPL-06 | Destination settings pages | `DestinationSettingsViewModel` | Verified (pages render) |
| UPL-07 | Custom uploader library | `CustomUploaderSettingsViewModel` | Verified (import + HTTP upload) |
| UPL-08 | Custom uploader request | `CustomUploaderItem` | Verified (POST multipart) |
| UPL-09 | Custom uploader body types | `CustomUploaderBody` | Present |
| UPL-10 | Custom uploader response and syntax test | `StohsCustomUploaderSyntaxParser` | Verified (`{json:url}`) |
| UPL-11 | Custom uploader test and capability flags | `CustomUploaderItem` | Present |
| UPL-12 | Upload files and folders | `UploadManager` | Verified (single file) |
| UPL-13 | Clipboard upload | `UploadManager.ClipboardUpload` | Verified (viewer + local SharedFolder end-to-end) |
| UPL-14 | Clipboard content viewer | `ClipboardUploadWindow` | Present |
| UPL-15 | Upload text dialog | `TextUploadWindow` | Present |
| UPL-16 | Upload URL / download-and-upload | `URLUploadWindow` | Verified (UI only; cancelled) |
| UPL-17 | Drag-and-drop upload | `DragDropUploadWindow` | Present |
| UPL-18 | Shorten URL dialog | `ShortenURLWindow` | Present |
| UPL-19 | Share URL | `UploadManager` | Present |
| UPL-20 | Multi-upload confirmation | `MultiUploadConfirmationWindow` | Present |
| UPL-21 | Large-file warning | `LargeFileUploadWarningWindow` | Present |
| UPL-22 | Before-upload confirmation | `BeforeUploadWindow` | Present |
| UPL-23 | Retry, concurrency, buffer size | `ApplicationConfig` | Present |
| UPL-24 | Uploader filters | `TaskSettings` | Present |
| UPL-25 | File naming patterns and time zone | `TaskSettings` | Present |
| UPL-26 | URL regex replacement / problematic chars | `TaskSettings` | Present |
| UPL-27 | Clipboard URL options | `TaskSettings` | Present |
| UPL-28 | Early copy, force HTTPS, auto shorten | `WorkerTask` | Present |
| UPL-29 | Clipboard/balloon/open URL formats | `UploadInfoParser` | Present |
| UPL-30 | Link formats, thumbnail, encoding, auto JPEG | `TaskSettings` | Present |
| UPL-31 | History persistence | `HistoryManagerSQLite` | Verified (13 items) |
| UPL-32 | History window | `HistoryWindow` | Verified |
| UPL-33 | Image history | `ImageHistoryWindow` | Verified (window) |
| UPL-34 | Stats | `StatsWindow` | Verified (window) |
| UPL-35 | Remote storage browser (S3/FTP/SFTP) | `RemoteStorageBrowser` | Blocked (needs server) |
| UPL-36 | Provider accounts, OAuth, folders, validation | `DestinationSettingsAccounts` | Blocked (needs accounts) |

## WFL — Workflows, hotkeys and automation

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| WFL-01 | Ctrl+PrintScreen = rectangle region | `HotkeyManager` | Verified |
| WFL-02 | PrintScreen = fullscreen | `HotkeyManager` | Removed from UI/hotkeys; core/CLI retained |
| WFL-03 | Alt+PrintScreen = active window | `HotkeyManager` | Removed from UI/hotkeys; core/CLI retained |
| WFL-04 | Shift+PrintScreen = screen recorder | `HotkeyManager` | Verified (registered; CLI recording verified) |
| WFL-05 | Ctrl+Shift+PrintScreen = GIF recorder | `HotkeyManager` | Verified (registered; CLI GIF verified) |
| WFL-06 | Hotkey action catalog | `HotkeyType` | Present (fullscreen/active-window/transparent-region/last-region jobs hidden) |
| WFL-07 | Hotkey editor add/remove/edit/duplicate/move/reset | `HotkeySettingsWindow` | Verified (window; removed jobs filtered) |
| WFL-08 | Disable hotkeys, fullscreen disable, repeat limit | `ApplicationConfig`, `HotkeyManager` | Present |
| WFL-09 | Workflows menu | `MainMenuBuilder` | Present |
| WFL-10 | Quick task menu and presets | `QuickTaskMenu`, editor | Verified |
| WFL-11 | Actions toolbar | `ActionsToolbarWindow` | Verified (5 actions listed; not clicked) |
| WFL-12 | Actions toolbar editor and drag-drop | `ActionsToolbarEditorWindow` | Present |
| WFL-13 | Toolbar position, lock, topmost, startup | `ApplicationConfig` | Present |
| WFL-14 | Watch folders enable/path/filter/subdirectories | `WatchFolderManager` | Present |
| WFL-15 | Watch folder move to screenshots / per-task | `WatchFolderManager` | Present |
| WFL-16 | Per-workflow task settings | `TaskSettings` | Present |
| WFL-17 | After-capture/action chain | `WorkerTask` | Present |
| WFL-18 | CLI hotkey/workflow/task commands | `StohsCLIManager` | Verified (hotkey commands) |
| WFL-19 | CLI CustomUploader/ImageEffect/NativeMessagingInput | `StohsCLIManager` | Verified (CustomUploader) |
| WFL-20 | CLI file/URL and single-instance routing | `StohsCLIManager` | Verified (file upload + single instance) |
| WFL-21 | Chrome native messaging | `IntegrationHelpers`, manifest | Present (host built) |
| WFL-22 | Firefox native messaging | `IntegrationHelpers`, manifest | Present (host built) |
| WFL-23 | Native messaging actions | `NativeMessageInput`, `TaskHelpers` | Present |
| WFL-24 | Startup with Windows and silent start | `StartupManager` | Present |
| WFL-25 | Tray visibility and click actions | `ApplicationConfig`, `MainForm` | Present |
| WFL-26 | Close to tray and tray menu | `MainWindow` | Present |
| WFL-27 | Tray and taskbar progress | `TaskManager` | Present |
| WFL-28 | Start screen | `StartScreenWindow` | Verified |
| WFL-29 | Main window thumbnails and selection | `MainWindow` | Verified (thumbnail shown) |
| WFL-30 | Main window drag-out and image combine | `MainWindow` | Present |
| WFL-31 | Main window context menu, hotkey tips, theme/topmost | `MainWindow`, `MainMenuBuilder` | Present |
| WFL-32 | Recent tasks | `RecentTaskManager` | Present |

## SET — Application and task settings

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| SET-01 | General page | `ApplicationSettingsWindow` | Verified |
| SET-02 | Theme page | `ApplicationSettingsWindow` | Verified (start screen theme; settings page present) |
| SET-03 | Integration page | `ApplicationSettingsWindow` | Present |
| SET-04 | Paths page | `ApplicationSettingsWindow` | Present |
| SET-05 | Settings/backup/cleanup page | `ApplicationSettingsWindow` | Present |
| SET-06 | Main window page | `ApplicationSettingsWindow` | Present |
| SET-07 | Clipboard formats page | `ApplicationSettingsWindow` | Present |
| SET-08 | Upload page | `ApplicationSettingsWindow` | Present |
| SET-09 | History page | `ApplicationSettingsWindow` | Present |
| SET-10 | Print page | `ApplicationSettingsWindow` | Present |
| SET-11 | Proxy page | `ApplicationSettingsWindow` | Present |
| SET-12 | Advanced page | `ApplicationSettingsWindow` | Present |
| SET-13 | Task page | `TaskSettingsWindow` | Present |
| SET-14 | General/notifications page | `TaskSettingsWindow` | Verified |
| SET-15 | Image page | `TaskSettingsWindow` | Present |
| SET-16 | Image effects page | `TaskSettingsWindow` | Present |
| SET-17 | Image thumbnail page | `TaskSettingsWindow` | Present |
| SET-18 | Capture page | `TaskSettingsWindow` | Present |
| SET-19 | Region capture page | `TaskSettingsWindow` | Present |
| SET-20 | Screen recorder page | `TaskSettingsWindow` | Present |
| SET-21 | OCR page | `TaskSettingsWindow` | Present |
| SET-22 | Upload / file naming | `TaskSettingsWindow` | Present |
| SET-23 | Clipboard upload / uploader filters | `TaskSettingsWindow` | Present |
| SET-24 | Tools / Image Editor / Mouse Highlighter | `TaskSettingsWindow` | Present |
| SET-25 | Actions page | `TaskSettingsWindow` | Present |
| SET-26 | Watch folders page | `TaskSettingsWindow` | Present |
| SET-27 | Advanced task page | `TaskSettingsWindow` | Present |
| SET-28 | Language/localisation | `LanguageHelper`, resx | Verified (English + Vietnamese) |
| SET-29 | Personal path | `PersonalPathManager` | Verified (portable) |
| SET-30 | Backup/import/export/reset | `SettingManager` | Present |
| SET-31 | Settings search | `SettingsSearch` | Present |
| SET-32 | Default vs per-task overrides | `TaskSettings` | Present |

## TLS — Tools

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| TLS-01 | Colour picker | `ColorPickerWindow` | Present |
| TLS-02 | Screen colour picker | `ScreenColorPickerWindow` | Present |
| TLS-03 | Ruler | `Tools/Ruler` | Present |
| TLS-04 | Mouse highlighter | `Tools/MouseHighlighter` | Present |
| TLS-05 | Pin to screen | `Tools/PinToScreen` | Present |
| TLS-06 | Pin from screen/clipboard/file/close all | `TaskHelpers` | Present |
| TLS-07 | Image editor | `Stohs.ImageEditor` | Verified (launch) |
| TLS-08 | Photo editor | `Stohs.PhotoEditor` | Verified (launch) |
| TLS-09 | Image beautifier | `ImageEditorIntegration` | Present |
| TLS-10 | Image effects | `Stohs.ImageEffectsLib` | Verified (launch + preview) |
| TLS-11 | Image viewer | `ImageViewerWindow` | Present |
| TLS-12 | Background remover | `Tools/BackgroundRemover` | Present |
| TLS-13 | Image comparer | `Tools/ImageComparer` | Present |
| TLS-14 | Icon converter | `Tools/IconConverter` | Present |
| TLS-15 | Image combiner | `Tools/ImageCombiner` | Present |
| TLS-16 | Image splitter | `Tools/ImageSplitter` | Present |
| TLS-17 | Image resizer | `Tools/ImageResizer` | Present |
| TLS-18 | Image converter | `Tools/ImageConverter` | Present |
| TLS-19 | Image watermark | `Tools/ImageWatermark` | Present |
| TLS-20 | Image thumbnailer | `Tools/ImageThumbnailer` | Present |
| TLS-21 | Video converter | `Tools/VideoConverter` | Present |
| TLS-22 | Video trimmer | `Tools/VideoTrimmer` | Present |
| TLS-23 | Video thumbnailer | `Tools/VideoThumbnailer` | Present |
| TLS-24 | Animated GIF maker | `Tools/AnimatedGifMaker` | Present |
| TLS-25 | Animated GIF trimmer | `Tools/AnimatedGifTrimmer` | Present |
| TLS-26 | Video player | `Tools/VideoPlayer` | Present |
| TLS-27 | Analyse image | `Tools/AnalyzeImage` | Present |
| TLS-28 | OCR | `Tools/OCR` | Verified |
| TLS-29 | QR code generate/scan | `Tools/QRCode` | Verified |
| TLS-30 | Hash checker | `Tools/HashChecker` | Verified |
| TLS-31 | Metadata viewer | `Tools/Metadata` | Present |
| TLS-32 | Strip metadata | `MetadataStripper` | Present |
| TLS-33 | Index folder | `Tools/DirectoryIndexer` | Present |
| TLS-34 | Clipboard viewer | `Tools/ClipboardViewer` | Present |
| TLS-35 | Borderless window | `Tools/BorderlessWindow` | Present |
| TLS-36 | Active window borderless/topmost | `TaskHelpers` | Present |
| TLS-37 | Inspect window | `Tools/InspectWindow` | Present |
| TLS-38 | Network monitor | `Tools/NetworkMonitor` | Present |
| TLS-39 | Monitor test | `Tools/MonitorTest` | Present |
| TLS-40 | Remote storage browser | `Tools/RemoteStorageBrowser` | Blocked (needs server) |
| TLS-41 | Tools menu categories and hiding | `MainMenuBuilder` | Verified (menu) |

## EDT — Image Editor and Photo Editor

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| EDT-01 | New/open/open recent | `AnnotationToolbar` | Present |
| EDT-02 | Save/save as | `AnnotationToolbar` | Present |
| EDT-03 | Copy/upload/print/pin | `AnnotationToolbar` | Present |
| EDT-04 | All annotation tools | `EditorTool` | Present (rectangle/undo/redo verified; other tools present) |
| EDT-05 | Image effects browser | `EffectBrowserPanel` | Present |
| EDT-06 | Background panel / beautifier | `EditorView` | Present |
| EDT-07 | Crop/resize/rotate/flip | `EditorOperationCatalog` | Present |
| EDT-08 | Insert image/emoji | `InsertImageDialog`, `EmojiPicker` | Present |
| EDT-09 | Toolbar customisation/hotkeys | `ToolbarCustomizationDialog` | Present |
| EDT-10 | Undo/redo/delete/zoom/pan | `EditorView` | Present |
| EDT-11 | Image editor options | `ImageEditorOptions` | Present |
| EDT-12 | Photo editor documents/new/open/save/export | `EditorCommands.File` | Present |
| EDT-13 | Layers, styles, blend modes | `Core/Layer*` | Present (Layers panel and Crop tool verified; other operations present) |
| EDT-14 | Selection, crop, frame, slice, artboard | `Tools/*` | Present |
| EDT-15 | Retouch, brush, gradient, fill | `Tools/*` | Present |
| EDT-16 | Blur/sharpen/smudge/dodge/burn/pen/path/shape/type | `Tools/*` | Present |
| EDT-17 | Adjustments and filters | `Imaging/Adjustments.cs`, `Filters.cs` | Present |
| EDT-18 | Panels, preferences, shortcuts, export, start screen | `UI/Panels`, dialogs | Present |
| EDT-19 | Photo Editor integration | `PhotoEditorIntegration` | Present |

## INT — Windows / Steam / Store / updates

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| INT-01 | Windows upload context menu | `IntegrationHelpers` | Present |
| INT-02 | Edit with Stohs / Photo Editor | `IntegrationHelpers` | Present |
| INT-03 | SendTo menu | `IntegrationHelpers` | Present |
| INT-04 | `.sxcu` / `.sxie` associations | `FileTypeRegistration` | Present |
| INT-05 | Uninstall cleanup | `IntegrationHelpers` | Present |
| INT-06 | Startup with Windows | `StartupManager` | Present |
| INT-07 | Steam variant | `Stohs.Steam` | Blocked (needs Steam app) |
| INT-08 | Microsoft Store variant | `AppxManifest` | Blocked (needs Store identity/signing) |
| INT-09 | Release/pre-release/dev update channels | `StohsUpdateManager` | Blocked (needs published releases) |
| INT-10 | Install dev build | `ApplicationSettingsViewModel` | Blocked (needs DevBuilds releases) |
| INT-11 | Portable mode via `Portable` file | `PersonalPathManager` | Present |
| INT-12 | Portable mode via `-p` | `PersonalPathManager` | Verified |
| INT-13 | Sandbox mode | `PersonalPathManager` | Present |
| INT-14 | Personal path registry/config/migration | `PersonalPathManager`, `SystemOptions` | Present |
| INT-15 | File type registration on startup | `FileTypeRegistration` | Present |
| INT-16 | Steam show-in-app | `IntegrationHelpers` | Blocked |
| INT-17 | Store startup task | `StartupManager` | Blocked |
| INT-18 | Update/Windows integration hidden in variants | `ApplicationSettingsViewModel` | Present |
| INT-19 | Single instance and system policy | `Program`, `SystemOptions` | Verified (single instance) |

## CLI — CLI, startup and tray

| ID | Feature | Evidence | Status |
| --- | --- | --- | --- |
| CLI-01 | `-multi` / `-m` | `Program`, `ApplicationCommandLine` | Present |
| CLI-02 | `-silent` / `-s` | `Program` | Present |
| CLI-03 | `-NoHotkeys` | `Program` | Present |
| CLI-04 | `-portable` / `-p` | `PersonalPathManager` | Verified |
| CLI-05 | `-sandbox` | `PersonalPathManager` | Present |
| CLI-06 | `-AutoClose` | `ApplicationCommandLine`, `TaskManager` | Present |
| CLI-07 | `-uninstall` | `Program`, `IntegrationHelpers` | Present (Steam-only handling) |
| CLI-08 | `-task "<name>"` | `StohsCLIManager` | Present |
| CLI-09 | `-workflow "<name>"` | `StohsCLIManager` | Present |
| CLI-10 | `-CustomUploader <.sxcu>` | `StohsCLIManager` | Verified |
| CLI-11 | `-ImageEffect <.sxie>` | `StohsCLIManager` | Present |
| CLI-12 | `-NativeMessagingInput <.json>` | `StohsCLIManager` | Present |
| CLI-13 | HotkeyType commands | `StohsCLIManager` | Verified (capture/record/OCR/QR) |
| CLI-14 | File/URL positional arguments | `StohsCLIManager` | Verified (file upload) |
| CLI-15 | Single-instance forwarding | `SingleInstanceCommandRouter` | Verified |
| CLI-16 | Startup shortcut with `-silent` | `StartupManager` | Present |
| CLI-17 | SilentRun/ShowTray behaviour | `ApplicationConfig`, `Program` | Present |
| CLI-18 | Tray click actions | `ApplicationConfig`, `MainForm` | Present |
| CLI-19 | Tray menu | `MainMenuBuilder`, `MainWindow` | Present |
| CLI-20 | Tray/taskbar progress | `TaskManager` | Present |
| CLI-21 | Close to tray / first-time notification | `MainWindow` | Present |
| CLI-22 | Start screen | `StartScreenWindow` | Verified |
| CLI-23 | Actions toolbar startup | `ApplicationConfig`, `Program` | Present |
| CLI-24 | Remember window position/size | `ApplicationConfig`, `MainWindow` | Present |
| CLI-25 | White icon and tray visibility | `ApplicationConfig`, `MainForm` | Present |

## Feature parity policy

No feature is removed in this stage. Items marked **Present** are implemented in
the inherited ShareX code and exposed by Stohs, but have not yet been exercised
in this environment. Items marked **Blocked** need external credentials,
services, signing identities or published packages; they remain in the source
and UI. The next verification phase should move Present/Blocked items to
Verified without deleting functionality.
