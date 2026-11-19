# Additional Stohs feature verification

Test date: 2026-11-07  
Build: `Stohs\bin\Release\win-x64\Stohs.exe` (Release, x64, Stohs 22.2 Portable)  
Mode: `-portable` only. The released ShareX was left running and was not modified.

## Result summary

| # | Feature | Result | Primary evidence |
| --- | --- | --- | --- |
| 1 | Quick task menu | **Pass** | [01-quick-task-menu.png](verification-additional/01-quick-task-menu.png), [01-quick-task-result.png](verification-additional/01-quick-task-result.png) |
| 2 | Actions toolbar | **Pass** | [02-actions-toolbar.png](verification-additional/02-actions-toolbar.png) |
| 3 | Clipboard upload | **Pass** | [10-clipboard-upload-viewer.png](verification-additional/10-clipboard-upload-viewer.png), [10-clipboard-upload-task.png](verification-additional/10-clipboard-upload-task.png), [10-clipboard-uploaded-file.png](verification-additional/10-clipboard-uploaded-file.png) |
| 4 | URL upload | **Pass** (UI verification, cancelled) | [04-url-upload.png](verification-additional/04-url-upload.png) |
| 5 | Transparent region capture | **Pass** (selection opened, cancelled) | [05-transparent-region-selection.png](verification-additional/05-transparent-region-selection.png) |
| 6 | Window picker capture | **Pass** (window list shown, cancelled) | [03-window-picker.png](verification-additional/03-window-picker.png) |
| 7 | Auto capture | **Pass** (controls + start/stop; side effect noted) | [06-auto-capture-window.png](verification-additional/06-auto-capture-window.png), [06-auto-capture-running.png](verification-additional/06-auto-capture-running.png), [06-auto-capture-stopped.png](verification-additional/06-auto-capture-stopped.png) |
| 8 | Scrolling capture | **Pass** (controls verified, cancelled) | [07-scrolling-capture.png](verification-additional/07-scrolling-capture.png) |
| 9 | Image editor | **Pass** | [08-image-editor-rectangle.png](verification-additional/08-image-editor-rectangle.png), [08-image-editor-undo.png](verification-additional/08-image-editor-undo.png), [08-image-editor-redo.png](verification-additional/08-image-editor-redo.png), [08-image-editor-exit-confirmation.png](verification-additional/08-image-editor-exit-confirmation.png) |
| 10 | Photo editor | **Pass** | [09-photo-editor.png](verification-additional/09-photo-editor.png), [09-photo-editor-crop-tool.png](verification-additional/09-photo-editor-crop-tool.png) |

Supporting files: [evidence-uia.txt](verification-additional/evidence-uia.txt) (UI Automation dumps and exact steps), [log-excerpt.txt](verification-additional/log-excerpt.txt) (application log for the run), [safety-note-imgur-attempt.txt](verification-additional/safety-note-imgur-attempt.txt) (the one failed external attempt, kept for transparency), [manifest.txt](verification-additional/manifest.txt) (dimensions, byte sizes, SHA-256 of every screenshot).

## Environment and method

- Windows 11 build 10.0.26300, 1920 x 1200 at 125% scaling.
- Stohs launched as `Stohs.exe -portable -NoHotkeys` so the running ShareX did not produce a hotkey warning. Hotkeys were not reconfigured.
- Windows UI Automation (PowerShell 5.1) was used for navigation, menus and controls. `PrintWindow` was used for normal windows. Popups and the transparent selection overlay were captured with DPI-aware `CopyFromScreen` crops.
- The portable profile was edited only for the tests that required it. `ApplicationConfig.json`, `UploadersConfig.json` and `HotkeysConfig.json` were restored afterwards. Test-generated history rows and capture files were removed.

## Detailed results

### 1. Quick task menu — Pass

Setting changed for the test: `DefaultTaskSettings.AfterCaptureJob` was extended with `ShowQuickTaskMenu` (the app serialised it as `ShowQuickTaskMenu, CopyImageToClipboard, SaveImageToFile`).

Steps:

1. Launched `Stohs.exe -portable -NoHotkeys`.
2. Positioned the cursor over the Stohs main window and ran `Stohs.exe -portable -NoHotkeys -ActiveWindow`.
3. The quick-task menu appeared as a top-level window titled `Window` (class `Window`, rectangle 616,474,367,409). UI Automation listed: `Continue`, `Save, Upload, Copy URL`, `Save, Copy image`, `Save, Copy image file`, `Annotate, Save, Upload, Copy URL`, `Upload, Copy URL`, `Save`, `Copy image`, `Annotate`, `Edit this menu...`, `Cancel`.
4. Captured the menu with a 400 x 442 screen crop: [01-quick-task-menu.png](verification-additional/01-quick-task-menu.png).
5. Invoked the safe `Continue` action.

Result log:

```text
2026-11-07 09:46:09.877 - Image saved to file: ...\Screenshots\2026-11\Stohs_tRLyEkED8x.png
2026-11-07 09:46:09.918 - Task completed. File name: Stohs_tRLyEkED8x.png, Duration: 135 ms
```

Saved image: 1127 x 880, 99,985 bytes, copied to the clipboard. The result is shown in [01-quick-task-result.png](verification-additional/01-quick-task-result.png). `AfterCaptureJob` was restored to `CopyImageToClipboard, SaveImageToFile` afterwards.

### 2. Actions toolbar — Pass

Command: `Stohs.exe -portable -NoHotkeys -ToggleActionsToolbar`.

Window title: `Stohs - Actions toolbar` (class `ActionsToolbarWindow`), 307 x 49, topmost. Screenshot: [02-actions-toolbar.png](verification-additional/02-actions-toolbar.png).

UI Automation found five action buttons:

| Button help text |
| --- |
| Capture region |
| Capture entire screen |
| Start/Stop screen recording |
| Upload file |
| Upload from clipboard with content viewer |

No toolbar action was clicked, so no capture or upload was triggered from the toolbar.

### 3. Clipboard upload — Pass

Clipboard image: `Stohs.HelpersLib\Resources\Stohs_Logo.png`, 256 x 256, placed on the clipboard with `System.Windows.Forms.Clipboard.SetImage`.

**Content viewer path**

Command: `Stohs.exe -portable -NoHotkeys -ClipboardUploadWithContentViewer`.

Window title: `Stohs - Clipboard upload` (793 x 672). UI Automation reported `Clipboard content: Image, Size: 256 x 256`, an `ImagePreview` image, and `Cancel` / `Upload` buttons. The window was cancelled without uploading. Screenshot: [10-clipboard-upload-viewer.png](verification-additional/10-clipboard-upload-viewer.png).

**Shared-folder end-to-end path**

To avoid an external destination, `UploadersConfig.json` was given a local `LocalhostAccount`:

- Name: `LocalTest`
- Root: `V:\repos\Stohs\artifacts\upload-test`
- Protocol: `file`

`ApplicationConfig.json` used `ImageDestination=FileUploader`, `ImageFileDestination=SharedFolder`, `TextDestination=FileUploader`, `TextFileDestination=SharedFolder`, `FileDestination=SharedFolder`.

Command: `Stohs.exe -portable -NoHotkeys -ClipboardUpload`.

Result log:

```text
2026-11-07 09:49:00.927 - Destinations: image=FileUploader, imageFile=SharedFolder, text=FileUploader, textFile=SharedFolder, file=SharedFolder
2026-11-07 09:49:01.025 - Upload completed. URL: file:///V:/repos/Stohs/artifacts/upload-test/exKcbt7o8I.png, Duration: 3 ms
2026-11-07 09:49:01.071 - Task completed. File name: exKcbt7o8I.png, Duration: 90 ms
```

The uploaded file is 256 x 256, 15,163 bytes: [10-clipboard-uploaded-file.png](verification-additional/10-clipboard-uploaded-file.png). The Stohs main window showed the new thumbnail: [10-clipboard-upload-task.png](verification-additional/10-clipboard-upload-task.png).

**Safety note.** Before the SharedFolder isolation was in place, a plain `-ClipboardUpload` with the default Imgur destination was attempted. Imgur returned HTTP 400 `These actions are forbidden`; no image was uploaded. That attempt is not counted as a pass. The successful end-to-end test above used only the local SharedFolder destination. The exact failed request and response are preserved in [safety-note-imgur-attempt.txt](verification-additional/safety-note-imgur-attempt.txt).

### 4. URL upload — Pass (UI verification, cancelled)

Command: `Stohs.exe -portable -NoHotkeys -UploadURL`.

Window title: `Stohs - URL upload` (793 x 344). UI Automation exposed `URLTextBox`, `Cancel`, and `Upload` (disabled initially). A local URL, `http://127.0.0.1:8099/test.png`, was entered with `ValuePattern`; the `Upload` button became enabled. The dialog was then cancelled without uploading. Screenshot: [04-url-upload.png](verification-additional/04-url-upload.png).

### 5. Transparent region capture — Pass (selection opened, cancelled)

Command: `Stohs.exe -portable -NoHotkeys -RectangleTransparent`.

Window title: `Stohs - Region capture (Transparent)`, 1920 x 1200 at (0,0). The overlay is intentionally fully transparent until a selection is dragged, so `PrintWindow` returned a black image. A DPI-aware screen crop taken during a drag from (500,300) to (900,600) shows the white/black dashed selection border over the Stohs window: [05-transparent-region-selection.png](verification-additional/05-transparent-region-selection.png). Escape closed the overlay; no capture task was created.

### 6. Window picker capture — Pass (window list shown, cancelled)

Steps: opened the `Capture` navigation flyout through UI Automation, then expanded the `Window` submenu with `ExpandCollapsePattern`.

The submenu listed the windows visible at that moment:

- `Stohs - Actions toolbar`
- `Stohs 22.2 Portable`
- `Stohs - Auto capture`
- `SCuong/Stohs - Google Chrome`
- `Stohs ShareX feature parity · OpenCode`
- `V:\repos - File Explorer`

The dynamic list also contained `O43ECdRuDP.png` at the top during this run. A 756 x 456 screen crop of the flyout/submenu is saved as [03-window-picker.png](verification-additional/03-window-picker.png). Escape closed the menu; no window was captured.

### 7. Auto capture — Pass (controls + start/stop; side effect noted)

Command: `Stohs.exe -portable -NoHotkeys -AutoCapture`.

Window title: `Stohs - Auto capture` (593 x 584). Controls verified:

- `Custom region` / `Fullscreen` radio buttons
- Region text (`No region selected` initially)
- `Select region...`
- `Repeat time` spinner, 60.0 seconds
- `Automatically minimize to tray`
- `Wait until tasks complete`
- `Start` (disabled until a region is selected)
- Status bar (`Ready`)

Screenshots: [06-auto-capture-window.png](verification-additional/06-auto-capture-window.png), [06-auto-capture-running.png](verification-additional/06-auto-capture-running.png), [06-auto-capture-stopped.png](verification-additional/06-auto-capture-stopped.png).

Test: turned off `Automatically minimize to tray`, selected `Fullscreen`, invoked `Start`. Status became `Time left: 59.2 s (1%) - Total: 1`; then `Stop` was invoked and status returned to `Ready`.

**Side effect.** The first timer tick is one second and performs an immediate fullscreen capture before switching to the 60-second interval. That created `O43ECdRuDP.png` and copied it to the clipboard. The file and its history row were deleted after the test; it was not uploaded.

### 8. Scrolling capture — Pass (controls verified, cancelled)

Command: `Stohs.exe -portable -NoHotkeys -ScrollingCapture`.

Window title: `Stohs - Scrolling capture` (1143 x 859). Controls verified through UI Automation:

- `Capture...` (`CaptureButton`)
- `Upload / Save` (`UploadButton`)
- `Copy` (`CopyButton`)
- `Options...` (`OptionsButton`)
- Preview scroll viewer and image
- Status text `Select a scrollable window to begin` / `Ready`

Screenshot: [07-scrolling-capture.png](verification-additional/07-scrolling-capture.png).

Opening the window also opened a `Region capture` selection overlay. Escape cancelled the selection, then the scrolling-capture window was closed. No scrolling capture was run.

### 9. Image editor — Pass

Command: `Stohs.exe -portable -NoHotkeys -ImageEditor V:\repos\Stohs\Stohs.HelpersLib\Resources\Stohs_Logo.png`.

Window title: `Stohs - Image Editor - 256x256 - Stohs_Logo.png` (1938 x 1158). The `Rectangle (R)` tool was already selected.

1. Dragged a rectangle inside the 256 x 256 image from physical (860,480) to (1080,700). The red rectangle is visible in [08-image-editor-rectangle.png](verification-additional/08-image-editor-rectangle.png).
2. Pressed Ctrl+Z. The rectangle disappeared: [08-image-editor-undo.png](verification-additional/08-image-editor-undo.png).
3. Pressed Ctrl+Y. The rectangle returned: [08-image-editor-redo.png](verification-additional/08-image-editor-redo.png).
4. Closed the window. The in-window `Exit Confirmation` asked `There are unsaved changes. Would you like to save the changes before closing the image editor?` with `Yes` / `No` / `Cancel`: [08-image-editor-exit-confirmation.png](verification-additional/08-image-editor-exit-confirmation.png).
5. Clicked `No`; the editor closed without saving.

The initial and undo screenshots had the same SHA-256 (`97DEE147...`) and share the [undo evidence file](verification-additional/08-image-editor-undo.png). The redo screenshot differs (`7B8B7D84...`). Full hashes are in [manifest.txt](verification-additional/manifest.txt).

### 10. Photo editor — Pass

Command: `Stohs.exe -portable -NoHotkeys -PhotoEditor V:\repos\Stohs\Stohs.HelpersLib\Resources\Stohs_Logo.png`.

Window title: `Stohs_Logo.png - Photo editor - Stohs` (1893 x 1160). The window opened with the image, the left tool column, the `Layers` panel showing `Layer 0`, and the `History` / `Navigator` / `Info` panels: [09-photo-editor.png](verification-additional/09-photo-editor.png).

The `Crop` tool was activated. The options bar then showed `Ratio`, `W`, `H`, `Clear`, `Rule of Thirds`, `Delete Cropped Pixels`, `Cancel`, `Commit`, and the status bar showed `Drag to define the crop area; drag outside it to rotate. Enter commits, Esc cancels.` Screenshot: [09-photo-editor-crop-tool.png](verification-additional/09-photo-editor-crop-tool.png).

Escape cancelled the crop, and the window was closed without saving. No save prompt appeared.

## Cleanup and safety

- `ApplicationConfig.json` restored to its pre-test state (26,253 bytes): `AfterCaptureJob = "CopyImageToClipboard, SaveImageToFile"`, `ImageDestination=Imgur`, `ImageFileDestination=Dropbox`, `FileDestination=Dropbox`, `AutoCaptureRegion=0, 0, 0, 0`, `AutoCaptureMinimizeToTray=true`, `ActionsToolbarPosition=0, 0`.
- `UploadersConfig.json` restored (`LocalhostAccountList` empty). `HotkeysConfig.json` restored.
- Test history rows 3-5 were removed; `History.db` is back to its two pre-session rows (`8GYUIpECgk.png`, `ShareX_hP7N1DAOnx.gif`).
- Test capture files created in the portable `Screenshots` folder were deleted. The only retained test outputs are the evidence copies under `docs/releases/v22.2.0/verification-additional/`.
- No Stohs process is left running. ShareX was not closed, killed, or reconfigured.

## Notes and limitations

- The quick-task menu, URL upload dialog, auto-capture window and scrolling-capture window are separate Avalonia windows and were captured with `PrintWindow`; the quick-task menu and window-picker flyout are popups and were captured with screen crops because `PrintWindow` does not include them.
- The transparent-region overlay is a live, fully transparent window until a selection is dragged. Its evidence is the dashed selection border captured during a drag, not a `PrintWindow` image.
- URL upload and scrolling capture were deliberately cancelled at the UI stage; no external or local HTTP upload was performed by those tests.
- One unprotected clipboard-upload attempt hit Imgur and failed with HTTP 400 before the SharedFolder configuration was applied. No image was uploaded. The pass above is based on the subsequent SharedFolder run and the content-viewer preview.
