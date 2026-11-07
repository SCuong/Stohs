# Simplified screenshot UI

## Goal

Stohs is now a dedicated, minimal screenshot application. Upload, destinations,
upload workflows, unrelated tools, stats and extra navigation entries are no
longer exposed. Region capture keeps the ShareX 21 hover/marching-ants/magnifier
behavior, and editing, annotation, crop, PNG/JPG saving, clipboard copy,
hotkeys, the tray icon and essential settings remain.

## Final navigation

The main window and tray menu use the same reduced structure:

1. **Capture**
2. **After capture** (save/copy/annotate/editor tasks only)
3. **Tools** (Image editor, Photo editor, Image effects, Color picker, Screen color picker)
4. **History**
5. **Screenshots folder**
6. **Application settings**
7. **Task settings**
8. **Hotkey settings**
9. **About**

Removed from the main window and tray menu: Upload, Workflows, After Upload
Tasks, Destinations, Destination Settings, Custom Uploader Settings, Image
History, Stats, Debug, Donate, Follow, Discord, Restart as administrator and the
Actions toolbar shortcut.

## Main screen

The right side of the main window is a `Grid` with a capture header and the
thumbnail area:

- A rounded **Capture** panel with a primary **Region** button and secondary
  **Window**, **Monitor**, **Screen recording** and **GIF** buttons.
- The existing recent-capture thumbnail grid below it.
- When there are no captures, a compact **Stohs hotkeys** panel shows the
  remaining registered hotkeys. The old "capture or upload" hint is gone.
- Upload drag-and-drop is disabled; the drop overlay and its handlers were
  removed. Thumbnail combine drag/drop remains available.

The window defaults to 900×640 with a 560 minimum height. Navigation separators
are explicit sentinel sections rather than hardcoded indices.

## Capture menu

Window, Monitor, Region, Screen recording, Screen recording (GIF), Scrolling
capture, Show cursor, Screenshot delay. AutoCapture was removed. The region
selection code and ShareX 21 interaction are untouched.

## After capture

The navigation menu offers screenshot-relevant tasks such as Beautify image,
Add image effects, Annotate image, Open in photo editor, Copy image to
clipboard, Save image to file, Save image with dialog, Save thumbnail, Copy file
to clipboard and Copy file path. The tray menu offers the save/copy subset.
Upload tasks (`UploadImageToHost`, `ShowBeforeUploadWindow`) are filtered out
everywhere.

## Settings

- **Task Settings** pages: Task, General, Notifications, Image, Effects,
  Thumbnail, Capture, Region capture, Screen recorder, Tools (screen color
  picker), Image editor, Advanced.
  Removed: Upload, File naming, Clipboard upload, Uploader filters, OCR,
  Mouse highlighter, Actions/external programs and Watch folders.
- **Application Settings** pages: General, Theme, Integration, Paths, Settings,
  Main window, History, Advanced.
  Removed: Upload, Proxy, Print and the inert Clipboard formats page.
  Upload limits, retries, destinations, machine-specific uploader config,
  workflow-only settings, Chrome/Firefox upload integration and the upload shell
  context-menu option are no longer shown.

## Upload removal across the app

- Hotkey catalog: upload jobs and the previously removed capture jobs are
  filtered by `HotkeyTypeHelper.IsHidden`. Saved upload hotkeys, actions-toolbar
  entries and tray click actions are removed on load and the cleaned
  configuration is saved.
- Tray middle-click no longer defaults to clipboard upload.
- Notification actions: Upload is not offered or executed.
- Quick task menu/editor: upload after-capture flags and after-upload tasks are
  stripped; save/copy/annotate presets remain.
- Actions toolbar: upload drag-drop overlay removed; upload actions filtered;
  default actions are Region capture, Screen recording and a separator.
- After-capture window: only the After capture section remains; Destinations
  and After Upload tabs were removed.
- History and Image History: Stats and upload/URL actions, URL columns and URL
  filters were removed; local open/copy/edit/delete/favorite actions remain.
- Image Editor: bottom-toolbar Upload button and Ctrl+U action removed.
- Photo Editor: "Upload with Stohs" command removed; the Stohs submenu keeps
  Send to Stohs and Pin to screen.
- Watch folders are no longer started at application startup.
- Core upload code, uploader models and CLI commands remain for backward
  compatibility; they are not reachable from the normal UI.

## Preserved

- ShareX 21-style region hover, black/white marching ants, 200 ms hover morph,
  magnifier and control detection.
- Annotation/editor tools and crop.
- PNG/JPG saving and clipboard copy.
- Hotkeys (region, screen recording, GIF recording), tray icon, history and
  essential application/task/hotkey settings.

## Verification

Environment: Windows 11, 1920×1200 at 125%, .NET 10, Release x64.

| Test | Result | Evidence |
| --- | --- | --- |
| Build `Stohs.sln` Release x64 | **Pass** — 0 warnings, 0 errors | build log |
| `tests/simplified-ui-smoke.ps1` | **Pass** — main nav, home buttons, Capture menu, Task Settings, Application Settings, 300×200 capture save + clipboard | `verification/simplified-ui/summary.txt`, `verification/simplified-ui/main-window.png`, `verification/simplified-ui/capture-menu.png` |
| `tests/region-capture-smoke.ps1` | **Pass** — 10/10; region hover/ants/magnifier, control click, 300×200 drag, Escape | `artifacts/region-capture-smoke/summary.txt`, `verification/region-capture-v21/smoke-summary.txt` |
| `tests/ui-smoke.ps1` | **Pass** — general UI and CLI capture path | `artifacts/ui-smoke/` |
| `tests/removed-capture-features.ps1` | **Pass** — removed capture jobs absent | `artifacts/removed-capture-features/summary.txt` |
| Capture → save | **Pass** — 300×200 PNG saved | `verification/simplified-ui/summary.txt` (7a) |
| Capture → clipboard | **Pass** — clipboard image 300×200 | `verification/simplified-ui/summary.txt` (7b) |
| Annotation → save | **Pass** — rectangle annotation saved into a 300×200 PNG | `verification/simplified-ui/editor-annotation.png` |
| Crop → save | **Pass** — crop tool saved a 150×100 PNG | `verification/simplified-ui/editor-crop-150x100.png` |

## Notes

- The core upload/after-upload code remains because it is shared with task
  settings, history models and CLI. It is hidden/disabled rather than deleted.
- A few unused upload localization strings and dead model fields remain; they
  are not rendered.
- History uses a few English-only labels (`Size`, `Image dimensions`) where no
  existing localized string was available.
