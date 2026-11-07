# After-capture copy regression

## Symptom

Unchecking **Copy image to clipboard** in the after-capture task list could leave
a newly captured image on the clipboard. The persisted config evidence showed
the checkbox had been saved as unchecked once, but the next application exit
saved `CopyImageToClipboard` back into `DefaultTaskSettings.AfterCaptureJob`.

## Root causes

1. **The checkbox visual state was not the source of truth.**
   The main navigation after-capture menu and the Task Settings after-capture
   menu only updated `AfterCaptureJob` from `MenuItem.Click`. Avalonia's UI
   Automation `TogglePattern.Toggle()` (and some accessibility/keyboard paths)
   flips `MenuItem.IsChecked` without raising `Click`. The checkbox could
   therefore look unchecked while the model still contained
   `CopyImageToClipboard`, and the next save wrote the stale model back.

2. **Task-mode editor auto-copy bypassed the after-capture flag.**
   `ImageEditorOptions.AutoCopyImageToClipboard` copied the image on editor
   load and on every history change, independently of
   `AfterCaptureTasks.CopyImageToClipboard`. With the editor opened by
   `AnnotateImage`/`BeautifyImage`, this could write to the clipboard even when
   the after-capture Copy checkbox was off.

3. **Inherited hotkey tasks could keep stale flags.**
   `HotkeysConfig.json` stored `UseDefaultAfterCaptureJob: true` together with
   an old `AfterCaptureJob: CopyImageToClipboard, SaveImageToFile`. Normal
   execution resolved the current default, but raw readers, the settings UI and
   older configs could still observe the stale value.

4. **The after-capture window did not record an explicit override.**
   Changing inherited flags in `AfterCaptureWindow` wrote the new flags but left
   `UseDefaultAfterCaptureJob` true, so a later default-resolution pass could
   discard the user's choice.

## Fixes

- **Checkbox model binding:** `MainMenuEntry` now has a `SetChecked` callback.
  `MainWindow` subscribes to `MenuItem.IsCheckedProperty` and applies the
  desired state with `Add`/`Remove` (not blind XOR). The Click handler does not
  toggle a second time for checkable entries. `TaskFlagsMenu` uses the same
  `IsCheckedProperty` pattern.
- **Immediate persistence:** main-navigation after-capture toggles call
  `SettingManager.SaveApplicationConfigAsync()` immediately.
- **Effective flags:** `TaskSettings.GetEffectiveAfterCaptureJob()` resolves
  inherited tasks against the current default. `GetSafeTaskSettings`,
  `TaskSettings.Cleanup` and hotkey-config load repair also sync inherited
  flags, so stale persisted values cannot leak into execution.
- **After-capture window:** resolves the effective flags, sets
  `UseDefaultAfterCaptureJob = false` before writing a changed inherited
  selection, and guards against mutating the default task settings object by
  reference.
- **Editor auto-copy:** task-mode editor sessions receive
  `SuppressAutoCopyImageToClipboard` when the after-capture Copy flag is off.
  Standalone editor sessions keep the option, and the explicit Copy button /
  Ctrl+C still works in every mode.
- **WorkerTask:** the two image-copy sites remain strictly gated by
  `AfterCaptureTasks.CopyImageToClipboard`; only comments were clarified.

## Test matrix

`tests/after-capture-copy-regression.ps1` backs up and restores
`ApplicationConfig.json`, `HotkeysConfig.json`, `UploadersConfig.json` and the
`Backup` folder, then runs:

| Case | Scenario | Expected |
|---|---|---|
| 1 | Copy OFF + Save ON | PNG saved, clipboard sentinel unchanged |
| 7b | Restart after case 1 | persisted flags and behavior survive restart |
| 7c | UI toggle via UIA `TogglePattern` | visual, config and next capture match |
| 7d | UI toggle via Invoke/mouse | visual, config and next capture match |
| 2 | Copy ON + Save OFF | new clipboard image, no PNG |
| 3 | Copy OFF + Save OFF | no PNG, clipboard sentinel unchanged |
| 4 | Copy ON + Save ON | PNG and new clipboard image match |
| 10 | AfterCaptureWindow, uncheck Copy | window choice is used, no copy |
| 5 | Annotate ON + Copy OFF, editor auto-copy OFF | editor opens, no copy |
| 6a | Annotate ON + Copy OFF, editor auto-copy ON | task-mode auto-copy suppressed |
| 6b | Annotate ON + Copy OFF, editor auto-copy OFF | editor opens, no copy |
| 8 | Hotkey inherits default Copy OFF, stale Copy\|Save stored | stale flags ignored |
| 9 | Hotkey overrides default with Copy OFF | override honored |

The clipboard check uses a known 64x48 sentinel image plus the Windows
clipboard sequence number, image dimensions and a pixel hash. A new image must
change the sequence and hash and differ from the sentinel; an unchanged
clipboard must keep the sentinel sequence/hash.

## Result

Final run: **192 PASS, 0 FAIL, 0 WARN**.

- Build: `Stohs.sln -c Release -p:Platform=x64` — 0 warnings, 0 errors.
- `tests/after-capture-copy-regression.ps1` — 192/192 PASS.
- `tests/simplified-ui-smoke.ps1` — PASS (run with a clean Copy+Save config).
- `tests/region-capture-smoke.ps1` — PASS 10/10.
- `tests/ui-smoke.ps1` — PASS.
- `tests/removed-capture-features.ps1` — PASS 8/8.

Standalone editor auto-copy was also checked manually: with
`ImageEditorOptions.AutoCopyImageToClipboard=true` and the editor opened outside
a capture task, the 64x48 sentinel was replaced by the 1143x810 editor image.
Task-mode auto-copy is suppressed only when after-capture Copy is off.

Evidence: [`verification/after-capture-copy/summary.txt`](verification/after-capture-copy/summary.txt),
[`clipboard-evidence.txt`](verification/after-capture-copy/clipboard-evidence.txt),
[`after-capture-window.png`](verification/after-capture-copy/after-capture-window.png),
[`editor-annotate-copy-off.png`](verification/after-capture-copy/editor-annotate-copy-off.png),
[`editor-auto-copy-on-suppressed.png`](verification/after-capture-copy/editor-auto-copy-on-suppressed.png),
[`clipboard-sentinel-unchanged.png`](verification/after-capture-copy/clipboard-sentinel-unchanged.png),
[`clipboard-new-image-copy-on.png`](verification/after-capture-copy/clipboard-new-image-copy-on.png).

## Notes

- Explicit copy actions remain intentional: the editor Copy button/Ctrl+C,
  AfterCaptureWindow Copy button, notification Copy image, history copy and
  pinned-image copy are not suppressed.
- Quick-task presets that explicitly contain `CopyImageToClipboard` still copy;
  the default menu does not select one automatically.
- The regression script forces English labels but also carries Vietnamese
  aliases; it restores the user's configuration and removes its test screenshot
  folder in `finally`.
