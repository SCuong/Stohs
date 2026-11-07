# Removed capture entry points

## Scope

The two capture jobs below are no longer reachable from Stohs UI, menus or
hotkeys:

- **Fullscreen capture** (`HotkeyType.PrintScreen`, default `Print Screen`).
- **Active-window capture** (`HotkeyType.ActiveWindow`, default
  `Alt + Print Screen`).

The capture implementations (`CaptureFullscreen`, `CaptureActiveWindow`) and the
CLI commands (`-PrintScreen`, `-ActiveWindow`) remain in the codebase. Only the
UI, menu, task-picker and hotkey access is removed, as requested. Region capture
(`Ctrl + Print Screen` / `HotkeyType.RectangleRegion`) and every other feature
are unchanged.

## What was removed

### Menus and pickers

- The **Fullscreen** item is removed from the Capture menu (main window nav page
  and tray menu). The remaining items reflow without a gap.
- `HotkeyType.PrintScreen` and `HotkeyType.ActiveWindow` are filtered from:
  - the Hotkey settings task dropdown,
  - the Task settings task dropdown,
  - the Actions toolbar editor,
  - the Application settings tray click-action dropdowns.
- The Workflows menu and the main-window hotkey-tips panel skip saved entries
  with either job.
- The Actions toolbar no longer renders a saved Print Screen action.

### Hotkeys

- The default hotkey list now contains only:
  - `Ctrl + Print Screen` — region capture,
  - `Shift + Print Screen` — region screen recording,
  - `Ctrl + Shift + Print Screen` — region GIF recording.
- `HotkeyManager.UpdateHotkeys`, `RegisterAllHotkeys` and `RegisterHotkey`
  reject the two removed jobs even if an old caller supplies them.
- `HotkeyManager.ResetHotkeys` uses the reduced default list.

### Saved configuration

On load, Stohs sanitizes old configuration before any hotkey is registered:

- `HotkeysConfig.json`: entries whose `TaskSettings.Job` is `PrintScreen` or
  `ActiveWindow` are removed and the cleaned file is saved.
- `ApplicationConfig.json`: `ActionsToolbarList` entries and tray click actions
  with either job are removed/reset and the cleaned file is saved.
- `DefaultTaskSettings.Job` is reset to `None` if it contains a removed job.

The first launch after the change rewrites the old portable configuration; the
registration log then contains no Print Screen or Alt + Print Screen entry.

## Implementation

| File | Change |
| --- | --- |
| `Stohs/HotkeyTypeHelper.cs` | New central filter: `IsRemoved`, `GetSelectableHotkeyTypes`, `RemoveUnsupportedHotkeys`, `RemoveUnsupportedActions` |
| `Stohs/HotkeyManager.cs` | Reduced defaults; filters before registration; saves cleaned config |
| `Stohs/SettingManager.cs` | Sanitizes loaded HotkeysConfig/ApplicationConfig |
| `Stohs/ApplicationConfig.cs` | Removes Print Screen from the default Actions toolbar list |
| `Stohs/Presentation/MainWindow/MainMenuBuilder.cs` | Removes the Fullscreen menu item; filters Workflows |
| `Stohs/Presentation/MainWindow/MainWindow.axaml.cs` | Filters the hotkey-tips panel |
| `Stohs/Presentation/HotkeySettings/HotkeySettingsAvaloniaService.cs` | Filters the hotkey task dropdown |
| `Stohs/Presentation/TaskSettings/TaskSettingsPageBuilder.cs` | Filters the Task settings task dropdown |
| `Stohs/Presentation/ActionsToolbar/ActionsToolbarEditorWindow.axaml.cs` | Filters the action picker and cleans the saved list |
| `Stohs/Presentation/ActionsToolbar/ActionsToolbarWindow.axaml.cs` | Cleans the saved toolbar list before rendering |
| `Stohs/Presentation/ApplicationSettings/ApplicationSettingsViewModel.cs` | Filters the tray click-action options |

## Verification

Environment: Windows 11, 1920×1200 at 125%, .NET 10, Release x64, Vietnamese UI.

| Test | Result | Evidence |
| --- | --- | --- |
| Build `Stohs.sln` Release x64 | **Pass** — 0 warnings, 0 errors | build log |
| `tests/removed-capture-features.ps1` | **Pass** — 8/8 checks | `verification/removed-capture-features/summary.txt` |
| Hotkey tips hide removed gestures | **Pass** — no `Print Screen` or `Alt + Print Screen`; `Ctrl + Print Screen` still shown | `verification/removed-capture-features/01-main-window.png` |
| Capture menu hides Fullscreen | **Pass** — no `Toàn màn hình` / `Fullscreen` item | `verification/removed-capture-features/02-capture-menu.png` |
| Hotkey task menu hides removed jobs | **Pass** — no fullscreen/active-window job | `verification/removed-capture-features/03-hotkey-settings.png` |
| Old `HotkeysConfig.json` cleaned | **Pass** — only RectangleRegion, ScreenRecorder, ScreenRecorderGIF remain | smoke summary |
| Old `ApplicationConfig.json` cleaned | **Pass** — no PrintScreen/ActiveWindow actions or tray actions | smoke summary |
| Removed hotkeys not registered | **Pass** — log contains no `Job: PrintScreen` / `Job: ActiveWindow` | smoke summary |
| Region hotkey still registered | **Pass** — `Ctrl + Print Screen` / `RectangleRegion` registered | smoke summary |
| `tests/ui-smoke.ps1` | **Pass** | `artifacts/ui-smoke/` |
| `tests/region-capture-smoke.ps1` | **Pass** — 10/10, region capture unchanged | `artifacts/region-capture-smoke/summary.txt` |

The focused test is:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tests\removed-capture-features.ps1
```

It launches the portable build, reads the current configuration, checks the main
hotkey tips, opens the Capture menu and the Hotkey settings task menu through UI
Automation, verifies the removed entries are absent, checks the current log for
registration lines, and exits gracefully. It does not modify the configuration.
