# After-capture copy regression test

`after-capture-copy-regression.ps1` is a Windows PowerShell 5.1 end-to-end
regression harness for the after-capture checkboxes, with special focus on
`CopyImageToClipboard`.

The regression guards the previously reported bug: unchecking **Copy image to
clipboard** could leave a newly captured image on the clipboard. The harness
proves the checkbox state, the config value, and the actual clipboard/PNG
behavior for the default task, for inheriting hotkey tasks, for per-task
overrides, and across a restart.

The script does **not** build Stohs. The parent session runs it after the product
fix is integrated.

## Prerequisites

- Windows PowerShell 5.1 in an STA host.
- An already-built portable Stohs at
  `Stohs\bin\Release\win-x64\Stohs.exe`, with its data folder at
  `Stohs\bin\Release\win-x64\Stohs`.
- An interactive, unlocked desktop at the same integrity level as Stohs. The
  test moves the real mouse and briefly takes over the desktop. Do not use the
  mouse or keyboard while it runs.
- No other window should cover the Stohs main window. The test fails with an
  actionable message if the main window is not foreground.
- Close or let the test gracefully close an existing Stohs instance. The test
  sends `-ExitStohs` first; pass `-KeepExisting` to fail instead.
- No clipboard manager that rewrites the clipboard during a capture. Windows
  Clipboard History is normally fine, but a manager that changes the clipboard
  sequence after the sentinel is set can cause a false failure.

## Run

```powershell
powershell.exe -NoProfile -Sta -ExecutionPolicy Bypass -File tests\after-capture-copy-regression.ps1
```

Options:

| Option | Meaning |
| --- | --- |
| `-Exe <path>` | Use a different `Stohs.exe`. Defaults to `Stohs\bin\Release\win-x64\Stohs.exe`. |
| `-OutDir <path>` | Artifact directory. Defaults to `artifacts\tests\after-capture-copy-regression`. |
| `-SkipUiChecks` | Skip UI Automation checkbox checks. Behavior and config checks still run. |
| `-KeepExisting` | Fail instead of gracefully exiting an already-running Stohs instance. |
| `-RelaxClipboardHash` | Downgrade a clipboard-image hash mismatch (against the saved PNG or the pre-capture reference crop) to WARN. Dimensions and sentinel-difference checks remain hard. |
| `-TimeoutSeconds <n>` | Per-capture PNG/editor/clipboard timeout. Defaults to 20. |

## Test matrix

Each numbered scenario writes explicit TaskSettings values, starts a fresh Stohs
process, triggers a region capture, and checks the clipboard and PNG outcome.

| Case | Setup | Expected |
| --- | --- | --- |
| 1 | Default task: Copy OFF + Save ON | New PNG; clipboard remains the sentinel; no copy. |
| 2 | Default task: Copy ON + Save OFF | No PNG; clipboard contains the new capture (sequence changed, 320x180, hash differs from sentinel). |
| 3 | Default task: Copy OFF + Save OFF | No PNG; clipboard remains the sentinel. |
| 4 | Default task: Copy ON + Save ON | New PNG; clipboard contains the new capture. |
| 5 | Annotate ON + Copy OFF; editor auto-copy OFF | Editor opens; close/Continue; clipboard remains the sentinel; no PNG. |
| 6a | Editor `AutoCopyImageToClipboard` ON + after-capture Copy OFF | **Suppressed**: editor opens, but task-mode auto-copy must not run while after-capture Copy is OFF. Clipboard remains the sentinel while open and after close. |
| 6b | Editor `AutoCopyImageToClipboard` OFF + after-capture Copy OFF | Editor opens; clipboard remains the sentinel while open and after close. |
| 7b | Restart after case 1, without rewriting config | Config still has Copy OFF + Save ON; UI checkboxes still show the same state; new PNG; clipboard remains the sentinel. |
| 7c | UI toggle Copy ON via `TogglePattern` | Visual menu state becomes On; config file contains Copy ON; next capture produces a new clipboard image and a PNG; after restart the state/config still show On and a second capture again produces a new clipboard image and a PNG. |
| 7d | UI toggle Copy ON via `InvokePattern` or mouse | Same checks as 7c, using `InvokePattern` when available and a real mouse click otherwise. |
| 8 | Default Copy OFF + hotkey `UseDefaultAfterCaptureJob=true` with stale own `AfterCaptureJob=CopyImageToClipboard, SaveImageToFile` | The stale hotkey flags are ignored; default Copy OFF wins. New PNG; clipboard remains the sentinel. |
| 9 | Default Copy ON + hotkey override `UseDefaultAfterCaptureJob=false`, `AfterCaptureJob=SaveImageToFile` | Per-task override wins: Copy OFF. New PNG; clipboard remains the sentinel. |
| 10 | `ShowAfterCaptureWindow` ON, initial Copy ON + Save ON; uncheck Copy in the window and press Continue | The window's choice is used, not discarded: new PNG; clipboard remains the sentinel. |

Case 6a is intentionally different from the earlier assumption. Product rule:
when the after-capture `CopyImageToClipboard` flag is OFF, task-mode Image Editor
auto-copy is suppressed even if `ImageEditorOptions.AutoCopyImageToClipboard` is
true. When the after-capture Copy flag is ON, auto-copy may run. Standalone
editor auto-copy (opening the editor outside a capture task) is a separate path
and is not exercised by this harness.

When after-capture Copy is ON and Annotate is also ON, the core pipeline copies
the capture **before** opening the editor (so the user can paste without
waiting). That pre-copy makes the editor's own auto-copy hard to isolate; that is
why the gated-ON editor auto-copy behavior is documented rather than asserted as
a separate case.

## Config manipulation strategy

The test never relies on the user's current settings. For every scenario it
writes explicit values:

- `DefaultTaskSettings.UseDefaultAfterCaptureJob = true`
- `DefaultTaskSettings.AfterCaptureJob` is set to exactly the flags under test:
  `None`, `SaveImageToFile`, `CopyImageToClipboard`,
  `CopyImageToClipboard, SaveImageToFile`, `AnnotateImage`, or
  `CopyImageToClipboard, SaveImageToFile, ShowAfterCaptureWindow`.
- `BeautifyImage`, `AddImageEffects`, `OpenInPhotoEditor`, `PinToScreen`,
  `SendImageToPrinter`, `SaveImageToFileWithDialog`,
  `SaveThumbnailImageToFile`, `PerformActions`, `CopyFileToClipboard`,
  `CopyFilePathToClipboard`, `CopyFolderPathToClipboard`, `ShowInExplorer`,
  `AnalyzeImage`, `ScanQRCode`, `DoOCR`, `ShowBeforeUploadWindow`,
  `UploadImageToHost`, `DeleteFile`, `ShowQuickTaskMenu`, and (except case 10)
  `ShowAfterCaptureWindow` are all left out of `AfterCaptureJob`.
- Region capture uses `QuickCapture=true`, no control/window detection, no
  magnifier/info overlay, no center crosshair, and no background dimming.
- Capture cursor is disabled, screenshot delay is zero, PNG is forced, auto-JPEG
  is disabled, and `FileExistAction=UniqueName`.
- Sounds, toast notifications, image-effects windows, and editor notifications
  are disabled so no extra window can block the test.
- `ImageEditorOptions.AutoCopyImageToClipboard`, `AutoCloseEditorOnTask`,
  `ShowExitConfirmation`, `ShowInsertImageDialog`, `ShowNotifications`,
  `RememberWindowState`, `IsWindowMaximized`, `QuickCrop`, and
  `ZoomToFitOnOpen` are written explicitly for the editor cases.
- Screenshots are redirected to a unique subfolder:
  `Stohs\Screenshots\after-capture-copy-regression-<runid>`.
- The UI language is forced to `English` for deterministic UI Automation.
- `DisableHotkeys=true` is set in addition to launching with `-NoHotkeys`.
  `-NoHotkeys` only suppresses the hotkey-failure warning; the config value
  prevents global hotkey registration during the test.
- `AutoClearClipboard=false`, `UseAlternativeClipboardCopyImage=false`,
  `DefaultClipboardCopyImageFillBackground=true`, and
  `UseAlternativeClipboardGetImage=false` keep clipboard behavior deterministic.
- `AutoCleanupBackupFiles=false`, `AutoCleanupLogFiles=false`,
  `HistorySaveTasks=false`, and `RecentTasksSave=false` avoid modifying user
  history/backup state during the run.
- `ShowStartScreen=false` avoids the first-run screen. The script still dismisses
  a start screen or message box through UI Automation if one appears.

For hotkey cases, the existing `RectangleRegion` hotkey task is modified:

- Case 8: `UseDefaultAfterCaptureJob=true` and a deliberately stale
  `AfterCaptureJob=CopyImageToClipboard, SaveImageToFile`. Execution must still
  use the current default (Copy OFF + Save ON).
- Case 9: `UseDefaultAfterCaptureJob=false` and
  `AfterCaptureJob=SaveImageToFile`, while the default has Copy ON + Save ON.
  The per-task override must win.

The `-workflow <description>` CLI command is used for hotkey-task cases because
it goes through the same `TaskHelpers.ExecuteJob(hotkeySetting.TaskSettings)`
path as a real hotkey, without registering global hotkeys.

## Clipboard difference method

For every capture the test:

1. Sets the clipboard to a known 64x48 sentinel image with a distinctive
   four-quadrant pattern and diagonal line.
2. Reads the sentinel back, records the clipboard sequence number, dimensions,
   and a SHA-256 hash of the 24-bpp RGB pixels (composited over white).
3. Takes two reference screen crops of the target region: one at the exact drag
   size (320x180) and one at the inclusive-coordinate size (321x181). Depending
   on the build, the captured PNG is one or the other; after capture the test
   selects the reference whose dimensions match the actual clipboard image
   before comparing pixels.
4. Triggers the capture and drags the deterministic region.
5. Records the resulting clipboard sequence number, image dimensions, and RGB
   hash, and saves the clipboard image to the artifact folder.

A "new capture" passes only when **all** of the following are true:

- the clipboard sequence number changed from the sentinel baseline;
- the clipboard contains an image;
- the image dimensions match the capture region (within 2 pixels);
- the image hash differs from the sentinel hash.

When a PNG was saved, the clipboard image hash must also match the saved PNG
hash. When no PNG was saved, the clipboard hash is compared with the pre-capture
reference crop of the same region. If the reference and clipboard dimensions
differ (for example by one pixel from inclusive-coordinate rounding), the exact
hash comparison is a WARN rather than a FAIL; the dimension and
sentinel-difference checks still apply. If the dimensions are identical but the pixels differ, it is a FAIL
unless `-RelaxClipboardHash` is used. The sequence, dimension, and
sentinel-difference checks always stay hard. This keeps an old or unrelated
320x180 image from passing a Copy ON case just because it has the right size.

An unchanged sentinel image is never treated as a pass for a Copy ON case, and
a changed clipboard is never treated as a pass for a Copy OFF case.

## UI checkbox verification

The test attempts UI Automation checks in addition to config/behavior checks.
When the custom Avalonia controls expose the expected patterns, it verifies:

- the default after-capture menu's `CopyImageToClipboard`,
  `SaveImageToFile`, and `AnnotateImage` toggle states;
- the Task Settings `ImageEditorOptions.AutoCopyImageToClipboard` checkbox;
- the AfterCaptureWindow's `CopyImageToClipboard` and `SaveImageToFile`
  checkboxes, and the window's Continue button.

Labels are compared after normalization: diacritics, spaces, punctuation and
case are removed, so the enum name `CopyImageToClipboard` matches the localized
label `Copy image to clipboard`. Matching is **exact** on the normalized label,
not a substring match, so `Save image to file as...`
(`saveimagetofileas`) cannot overwrite `Save image to file`
(`saveimagetofile`). The English label for `AnnotateImage` is
`Open in image editor`, so its alias set includes `openinimageeditor` as well
as `annotateimage`. The normalized label map also includes Vietnamese aliases
for the three task labels (`Sao chép ...`, `Lưu ...`, `Mở trong trình chỉnh sửa
ảnh` / `Chú thích ...`) and their common short forms, so the same checks work if
the English language override is not honored. The same exact normalized
matching is used for menu items and AfterCaptureWindow checkboxes.

The main window's navigation and after-capture menu are custom Avalonia
controls. `InvokePattern` on the navigation button does not open the custom
context menu on all builds, so the test focuses the main window and clicks the
navigation button rectangle with the real mouse (cursor + `mouse_event`), then
waits for visible `MenuItem` elements. `InvokePattern` remains only as a
fallback. Task Settings is opened the same way. When closing the menu, the test
clicks a neutral title-bar point rather than sending Escape. The title bar is
not covered by the tall after-capture menu; the click is paced so two closes
cannot become a title-bar double-click (which would maximize/restore the
window). If the menu is still present, it sends a single Escape only to the
menu popup (a Stohs window that is not the main window); if the main window is
foreground, it uses a second neutral click instead. This avoids the main
window's Escape-to-close behavior and prevents later "nav button not found"
warnings.

For the UI toggle tests, the fix must support both paths:

- **7c**: `TogglePattern.Toggle()` on the `CopyImageToClipboard` menu item.
- **7d**: `InvokePattern.Invoke()` when available, otherwise a real mouse click.

Each path verifies the visual menu state, the persisted config file, the next
capture behavior, and the state after a restart. If the menu or item is not
exposed at all, the check is a WARN (UIA limitation); if the item is found but
the requested pattern fails or the state does not change, it is a FAIL.

## Artifacts

Everything is written under `artifacts\tests\after-capture-copy-regression\`:

- `summary.txt` - human-readable results, expected vs actual clipboard
  sequence/dimensions/hash, PNG paths, and cleanup status.
- `summary.json` - the same data as JSON.
- `clipboard-evidence.txt` - focused clipboard evidence per case.
- `clipboard-sentinel.png` - the sentinel image.
- `<case>-reference.png` - pre-capture reference crop at the inclusive size (normally 321x181).
- `<case>-reference-base.png` - pre-capture reference crop at the exact drag size (320x180).
- `<case>-capture.png` - copy of the saved PNG, when one was saved.
- `<case>-clipboard-final.png` - clipboard image after the case.
- `<case>-editor.png` - editor window screenshot, when applicable.
- `<case>-after-capture-window.png` - AfterCaptureWindow screenshot, when applicable.
- `ui-after-capture-menu.png` - screenshot taken while the after-capture menu is open.
- `backup\` - byte-identical copies of `ApplicationConfig.json`,
  `HotkeysConfig.json`, `UploadersConfig.json`, and the `Backup` folder taken
  before the test.
- `test-screenshots\` - preserved copies of any remaining test-generated PNGs.

The unique `Stohs\Screenshots\after-capture-copy-regression-<runid>` folder is
deleted at the end. Only that prefix is deleted; user screenshots are never
deleted. PNGs that appear outside the test folder are reported as unexpected and
left in place.

## Safety and restore

Before changing anything, the script backs up:

- `ApplicationConfig.json`
- `HotkeysConfig.json`
- `UploadersConfig.json` (extra safety; the app may rewrite it on exit)
- the entire `Stohs\Backup` folder, if present

The backups are stored both in the artifact folder and in a unique temporary
folder. The test restores the exact bytes/folder contents in `finally`, even if a
case fails or the harness throws. The `Backup` folder is restored to its exact
pre-test file manifest, so app-created weekly backups from the test run are
removed. If restore verification fails, the summary reports the temp backup path
and the test exits non-zero.

An already-running Stohs instance is gracefully exited with `-ExitStohs` before
the test config is applied, then the config is backed up again so the restore
baseline includes anything the app saved during that exit. Pass `-KeepExisting`
to fail instead of closing it.

The test always exits Stohs gracefully with `-ExitStohs` after each scenario. If
the test instance does not exit within 20 seconds, it is force-stopped and the
failure is reported.

## Assumptions and limitations

- The test assumes a single interactive desktop session and a primary monitor
  large enough for a 320x180 region inside the Stohs main window.
- The region capture target is chosen inside the main window, away from the
  title bar and navigation pane. A hover effect is avoided by parking the cursor
  on the title bar before the reference crop.
- The clipboard hash is computed on 24-bpp RGB pixels composited over white.
  This matches the default opaque DIB path; a custom clipboard pipeline could
  require `-RelaxClipboardHash`.
- The test uses a sentinel image, not just "clipboard contains an image". An old
  image, a cleared clipboard, or an unrelated image cannot pass a Copy ON case.
- Windows Clipboard History or third-party clipboard managers can change the
  clipboard sequence number. The sentinel baseline is taken after a short
  settle delay; a manager that keeps rewriting the clipboard can still cause a
  false failure.
- The UI language is forced to English for automation. The user's original
  language value is restored at the end.
- `-NoHotkeys` only suppresses the hotkey warning. The test config additionally
  sets `DisableHotkeys=true`; `-workflow` still reads the hotkey task directly.
- Task-mode editor auto-copy is gated by the after-capture Copy flag. Standalone
  editor auto-copy is a separate path and is not covered here.
- The AfterCaptureWindow list must expose its CheckBoxes and Continue button
  through UI Automation. If the custom control tree does not, the case fails
  with a clear message.
- The main window finder returns a wrapper `{ Element, Rect, Title, ClassName }`.
  The test unwraps `.Element` before passing it to navigation/menu helpers; the
  UI Automation tree must be queried on the real `AutomationElement`.
- The main window's after-capture menu is a custom Avalonia ContextMenu.
  `InvokePattern` on the nav button does not open it on all builds, so the test
  uses a real mouse click. If UIA still does not expose the menu items, that is
  reported as WARN for visual checks, while the behavior/config checks still run.
- The test clicks a neutral title-bar point to close the custom menu; the click
  is paced to avoid a title-bar double-click. If the menu remains, it sends at
  most one Escape, and only to the menu popup rather than the main window; if
  the main window is foreground it clicks a second neutral point instead.
  Sending Escape to the main window when the menu is already gone can close
  Stohs.
- The hotkey-task override UI (Hotkey Settings -> Task Settings -> "Override
  after capture tasks") is not automated. The override is verified through
  explicit `HotkeysConfig.json` values and the actual `-workflow` execution path.
  That multi-window editor is the most likely UI Automation pain point.
- The editor's Continue button is localized in some builds; the test looks for a
  button containing `Continue` and falls back to the Enter key. The editor
  options are set to suppress exit-confirmation and insert-image dialogs.
- The AfterCaptureWindow checkbox is toggled with `TogglePattern`, with a mouse
  fallback, because the window uses standard Avalonia CheckBoxes.

## Pass/fail semantics

The overall result is **PASS** only when there are no FAIL results. WARN results
do not fail the run but are listed in the summary. SKIP results are used only
when `-SkipUiChecks` is specified.

Typical hard failures:

- Copy OFF still changes the clipboard sequence or clipboard image.
- Copy ON leaves the old sentinel image in place.
- Copy ON produces the wrong dimensions or an image whose hash equals the
  sentinel.
- Copy ON produces a same-sized image whose pixels do not match the saved PNG or
  the pre-capture reference crop (unless `-RelaxClipboardHash` is used).
- Save ON produces no PNG, or a PNG with the wrong dimensions.
- Save OFF produces a PNG.
- A hotkey task's stale own flags override the default when
  `UseDefaultAfterCaptureJob=true`.
- A per-task override is ignored.
- The AfterCaptureWindow's unchecked Copy choice is discarded.
- The UI toggle does not change the visual state, the config file, or the next
  capture behavior.
- Config or Backup folder restore fails.

The script exits 0 when the overall result is PASS or PASS (with warnings), and 1
when any FAIL was recorded.
