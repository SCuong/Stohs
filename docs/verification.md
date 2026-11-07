# Stohs verification report

## Environment

| Item | Value |
| --- | --- |
| OS | Windows 11 (build 10.0.26300), 64-bit |
| .NET SDK | 10.0.401 |
| .NET runtime | 10.0.12 / WindowsDesktop 10.0.12 |
| Display | 1920 x 1200, 125% scaling |
| Build | `Release`, `Platform=x64`, `RuntimeIdentifier=win-x64` |
| Test date | 2026-11-07 |

The machine also had the released ShareX 22.2 installed and running during the
first tests. That is useful for comparison, but it also owns the default global
hotkeys. Hotkey tests were repeated after closing ShareX and all five default
Stohs hotkeys registered successfully.

## Build result

```text
dotnet build Stohs.sln -c Release -p:Platform=x64
Build succeeded.
    0 Warning(s)
    0 Error(s)
```

The main executable is `Stohs\bin\Release\win-x64\Stohs.exe`. The native
messaging host, setup tool, Steam launcher and all libraries are produced by the
same solution.

## Functional tests performed

Screenshots are in [`verification/`](verification/). Personal content from the
developer desktop (browser tabs, chat pages and full-screen captures) was not
committed.

| ID | Test | Result | Evidence |
| --- | --- | --- | --- |
| BLD-01 | Release x64 solution build | **Pass** | 0 warnings, 0 errors |
| APP-01 | Launch in portable mode | **Pass** | Window `Stohs 22.2 Portable`; personal path `<exe>\Stohs`; log `Startup time: 1138 ms` |
| APP-02 | First-run start screen | **Pass** | `verification/stohs-start-screen.png`; language/theme/accent/startup controls; closing it persisted `ShowStartScreen=false` |
| APP-03 | Main window and navigation | **Pass** | `verification/stohs-main-hotkeys-ok.png`; Capture/Upload/Workflows/Tools/After capture/After upload/Destinations/settings/history/tools menus |
| APP-04 | New Stohs icon and branding | **Pass** | New icon in title bar, About window and tray; all projects/namespaces renamed |
| APP-05 | English localisation | **Pass** | UI rendered in English after `Language=English`; Vietnamese UI also verified earlier |
| LOC-01 | Translation catalogue validation | **Pass** | `Scripts/ValidateTranslations.ps1`: 10 projects, 5,377 English entries, 150,556 localized entries, 28 cultures, 0 errors |
| APP-06 | Portable personal folder isolation | **Pass** | `ApplicationConfig.json`, `UploadersConfig.json`, `HotkeysConfig.json`, `History.db`, `Screenshots`, `Logs` created beside the executable |
| APP-07 | Graceful exit via CLI | **Pass** | `-ExitStohs` forwarded to the running instance; log `Stohs closed.` |
| HOT-01 | Default hotkey registration | **Pass** | After the removal: only the three remaining defaults are registered (Ctrl+PrintScreen, Shift+PrintScreen, Ctrl+Shift+PrintScreen); PrintScreen/Alt+PrintScreen are no longer registered |
| HOT-02 | Region-capture hotkey end-to-end | **Pass** | `Ctrl+PrintScreen` opened `Region capture`; selection completed; log `Task completed`; image saved |
| CAP-01 | Fullscreen capture | **Core/CLI only** | `-PrintScreen`; PNG 1920x1200; copied to clipboard and saved. UI/menu/hotkey entry points removed |
| CAP-02 | Active-window capture | **Core/CLI only** | `-ActiveWindow`; PNG 1127x880; task completed. UI/menu/hotkey entry points removed |
| CAP-03 | Active-monitor capture | **Pass** | `-ActiveMonitor`; PNG 1920x1200; task completed |
| CAP-04 | Custom-region capture | **Pass** | Configured region `200,200,400,300`; `-CustomRegion`; output exactly 400x300 |
| CAP-05 | Interactive region capture | **Pass** | Region selection + editor; output 501x301 for a 500x300 drag; saved after Enter/Continue |
| CAP-06 | Native MP4 recording | **Pass** | 600x400, H.264 30 fps, AAC 48 kHz stereo, 77.6 s, 98,117,667 bytes; 2328 frames, 0 dropped, 0 audio discontinuities |
| CAP-07 | Adaptive GIF recording | **Pass** | 63 frames, 15 fps, 117,763 bytes, `Stohs adaptive GIF encoder`; re-verified after the notification fix with a 61-frame recording |
| ACT-01 | After-capture window | **Pass** | `verification/after-capture.png`; tabs After capture/Destinations/After upload; Continue saved the image |
| ACT-02 | After-upload window | **Pass** | `verification/after-upload.png`; upload URL, clipboard formats, preview and Close action |
| ACT-03 | OCR | **Pass** | `-OCR <png>` opened `Stohs - Optical character recognition`; recognised the Stohs menu text in `verification/ocr.png` |
| ACT-04 | QR generation | **Pass** | `-QRCode` generated a QR for `https://github.com/SCuong/Stohs` (`verification/qr-code.png`) |
| ACT-05 | QR decode from image | **Pass** | `-QRCode <qr png>` decoded the same URL (`verification/qr-code-decoded.png`) |
| UPL-01 | Shared-folder upload | **Pass** | Logo copied to `artifacts/upload-test`; URL `file:///.../Stohs_Logo.png`; task completed |
| UPL-02 | Custom uploader import | **Pass** | `.sxcu` imported; confirmation dialog accepted; destinations switched to `CustomImageUploader` / `CustomFileUploader` / `CustomTextUploader` |
| UPL-03 | Custom uploader HTTP multipart | **Pass** | Local server received `POST /upload`, `multipart/form-data`, 9,944 bytes; response `{json:url}` parsed to `http://127.0.0.1:8099/files/uploaded.bin`; request metadata: [`verification/custom-uploader-request-meta.json`](verification/custom-uploader-request-meta.json) |
| UPL-04 | History persistence | **Pass** | `verification/history-with-items.png`; 13 items with capture/recording/upload URLs; preview loads |
| UPL-05 | Image history and stats windows | **Pass** | `verification/image-history.png`, `verification/stats.png` |
| SET-01 | Application settings | **Pass** | `verification/settings-application.png`; General/Theme/Integration/Paths/Settings/Main window/Clipboard formats/Upload/History/Print/Proxy/Advanced |
| SET-02 | Task settings | **Pass** | `verification/task-settings.png`; General/Image/Capture/Upload/Tools/Actions/Watch folders/Advanced |
| SET-03 | Destination settings | **Pass** | `verification/destination-settings.png`; image/text/file uploader pages and account panels |
| SET-04 | Custom uploader settings | **Pass** | `verification/custom-uploader-settings.png` |
| SET-05 | Hotkey settings | **Pass** | `verification/hotkey-settings.png`; add/remove/edit/duplicate/move/reset and registration state |
| SET-06 | About window | **Pass** | `verification/about.png`; Stohs logo, links, team credits, version |
| EDT-01 | Image Editor launch | **Pass** | `verification/image-editor.png`; full annotation toolbar and Start Screen |
| EDT-02 | Photo Editor launch | **Pass** | `verification/photo-editor.png`; menus, tools, layers, channels, paths, history, properties |
| EDT-03 | Image Effects editor | **Pass** | `verification/image-effects.png`; preset/effects/canvas preview with the Stohs logo |
| TLS-01 | Hash Checker | **Pass** | `verification/hash-checker.png`; file drop/browse, SHA-256 and compare fields |
| TLS-02 | Tools menu | **Pass** | Menu exposes Color picker, Screen color picker, Images, Video, Data, System and the full tool list |
| CLI-01 | `-portable` | **Pass** | Personal path and config isolation verified |
| CLI-02 | `-ExitStohs` | **Pass** | Running instance shut down and flushed settings |
| CLI-03 | `-PrintScreen`, `-ActiveWindow`, `-ActiveMonitor`, `-CustomRegion`, `-RectangleRegion` | **Pass** | Each job executed and produced the expected output |
| CLI-04 | `-ScreenRecorder`, `-ScreenRecorderGIF` | **Pass** | MP4 and GIF produced |
| CLI-05 | `-OCR`, `-QRCode`, `-FileUpload`, `-CustomUploader` | **Pass** | See rows above |
| INT-01 | Single-instance routing | **Pass** | CLI arguments forwarded to the running portable instance |
| INT-02 | Native messaging host build | **Pass** | `Stohs_NativeMessagingHost.exe` produced; manifests point to it |
| LOG-01 | Startup log clean | **Pass after fix** | Initial run logged a null-path image load; `SkiaImageHelpers.LoadImage` now guards null/empty and ignores unsupported image data |
| LOG-02 | Recording completion log | **Pass after fix** | Re-recorded a 61-frame adaptive GIF after the fix; log contains no `InvalidDataException`; the notification path now uses a shell video thumbnail for video/GIF files |

## Translation validation

`Scripts/ValidateTranslations.ps1` passes with 0 errors after updating the
English-source hashes in `Scripts/TranslationEnglishAllowlist.txt` and removing
the no-longer-used Dutch `AboutWindow_Copyright` approval:

```text
Translation entry counts

Project                English Translations Cultures Total Status
Stohs                     1034 1034 each          28 29986 Complete
Stohs.Avalonia              18 18 each            28   522 Complete
Stohs.HelpersLib           442 442 each           28 12818 Complete
Stohs.HistoryLib           189 189 each           28  5481 Complete
Stohs.ImageEditor          484 484 each           28 14036 Complete
Stohs.ImageEffectsLib      347 347 each           28 10063 Complete
Stohs.PhotoEditor         1444 1444 each          28 41876 Complete
Stohs.ScreenCaptureLib     167 167 each           28  4843 Complete
Stohs.Tools                765 765 each           28 22185 Complete
Stohs.UploadersLib         487 487 each           28 14123 Complete

Translation validation succeeded for 10 projects: 5377 English entries and
150556 localized entries across 28 cultures.
```

Note: the validation script's formatter rewrites 116 resx files into its
canonical ordering on each run. The working tree was restored byte-for-byte
after validation, so the repository keeps its existing resx ordering. This is a
pre-existing upstream tooling behaviour, not a Stohs regression.

## Verified against ShareX behaviour

The installed ShareX 22.2 was used for side-by-side checks:

- Same Avalonia window structure and navigation categories.
- Same default hotkey set and job names.
- Same capture output dimensions for full screen, active monitor and custom region.
- Same destination/settings page structure.
- Same `.sxcu` custom uploader syntax and response functions.
- Same `History.db` item model and history window layout.
- Same two-stage region capture (selection then annotation editor).

## Not yet verified (requires additional environment/accounts)

These are present in the source and exposed in the UI, but were not exercised
because they need credentials, external services or hardware:

- Third-party uploaders (Imgur, Dropbox, Google Drive, OneDrive, S3, FTP/SFTP,
  MEGA, Box, Azure, GCS, B2, MediaFire, etc.).
- OAuth authorisation flows.
- URL shorteners and sharing services.
- Browser extension native-messaging round trip (the host and manifests are
  built, but the browser extension itself is outside this repository).
- Watch folders, HDR capture and camera overlay.
- Individual annotation tool interactions beyond the rectangle/undo/redo path
  (all tools are present in the toolbar; the editor and region editor were
  exercised).
- Photo Editor operations beyond opening, the Layers panel and the Crop tool.
- Installer, MSIX/Store package, Steam launcher and WinGet packaging.
- ARM64 build.
- Every non-English translation after the product-name replacement (all 28
  catalogues pass validation; the English and Vietnamese UIs were exercised and
  the additional UI tests were run in English).

## Audit follow-up and additional UI verification

An independent audit ([`rebrand-audit.md`](rebrand-audit.md)) found six real
misses, all fixed:

- FFmpeg download restored to `ShareX/FFmpeg`.
- Dev-build channel now uses `SCuong/Stohs` prereleases instead of the
  non-existent `Stohs/DevBuilds`.
- AppVeyor checker restored to the upstream `ShareX` account (the method is
  currently unused).
- RecorderDevices link restored to `ShareX/RecorderDevices`.
- `pt-PT` and `zh-CN` Firefox add-on text changed from "Sharex" to "Stohs".
- Shared `.sxcu`/`.sxie`/native-messaging keys are now removed only when they
  point at Stohs, so uninstalling Stohs does not break ShareX.

The same pass also fixed portable/CI license notices, the five missing installer
locales, OS-minimum metadata and stale build directories. A second UI
verification pass ([`verification-additional.md`](verification-additional.md))
exercised ten more features: quick task menu, actions toolbar, clipboard upload
to a local SharedFolder, URL upload UI, transparent region selection, window
picker, auto-capture start/stop, scrolling-capture UI, image-editor
rectangle/undo/redo/exit confirmation, and Photo Editor layers/crop tool.

## Region Capture v21 behavior restoration

The Region Capture hover/selection path was restored to the ShareX v21 model:
hover auto-detects the native window/control, outlines it, and a click selects
that component; manual drag still overrides it. The modern Avalonia toolbar,
annotation tools and all other features are unchanged. UI Automation supplies
control-level detection for Avalonia/WPF/WinUI controls that are not native
HWNDs, while native child HWNDs keep the v21 fast path.

Dedicated verification: [`region-capture-verification.md`](region-capture-verification.md),
[`region-capture-v21-analysis.md`](region-capture-v21-analysis.md),
[`region-capture-v21-rendering.md`](region-capture-v21-rendering.md),
[`tests/region-capture-smoke.ps1`](../tests/region-capture-smoke.ps1), and
[`verification/region-capture-v21/`](verification/region-capture-v21/). The
end-to-end smoke test covers hover/click on a control-sized nav button, a
300×200 drag, Escape cancel, marching-ants animation, the 200 ms hover morph and
the cursor-following magnifier.

## Removed capture entry points

Fullscreen capture (`Print Screen`), active-window capture
(`Alt + Print Screen`), transparent-region capture (`Region (Transparent)...`)
and last-region capture (`Last region`) were removed from Stohs UI, menus, task
pickers and hotkeys. Their core capture implementations and CLI commands remain,
but the jobs are no longer selectable or registered. Old `HotkeysConfig.json`
and `ApplicationConfig.json` entries are sanitized on load, and the reduced
default hotkey list keeps `Ctrl + Print Screen` region capture plus the two
region recording hotkeys.

Verification: [`removed-capture-features.md`](removed-capture-features.md),
[`tests/removed-capture-features.ps1`](../tests/removed-capture-features.ps1),
and [`verification/removed-capture-features/`](verification/removed-capture-features/).
The focused test passes all 8 checks; `ui-smoke.ps1` and
`region-capture-smoke.ps1` still pass.

## Simplified screenshot UI

The main window and tray menu were reduced to Capture, After capture, Tools,
History, Screenshots folder, Application/Task/Hotkey settings and About. The
main screen has a compact capture header with Region/Window/Monitor/Screen
recording/GIF actions, followed by recent thumbnails and a compact hotkey panel.
Upload, destinations, upload workflows, stats, debug, social links and unrelated
tools were removed from navigation and settings. Upload hotkeys/actions/tray
actions and saved upload flags are filtered on load. Image Editor/Photo Editor
upload actions, Actions toolbar drop upload, after-capture upload tabs, quick
task upload flags, History upload/URL actions and watch-folder startup were also
removed.

Verification: [`simplified-ui.md`](simplified-ui.md),
[`tests/simplified-ui-smoke.ps1`](../tests/simplified-ui-smoke.ps1),
[`tests/region-capture-smoke.ps1`](../tests/region-capture-smoke.ps1), and
[`tests/ui-smoke.ps1`](../tests/ui-smoke.ps1). The capture flow saved a 300×200
PNG and put a 300×200 image on the clipboard; the Image Editor crop/annotation
flow saved a 150×100 crop and a 300×200 annotated PNG.

## After-capture copy/save regression

The after-capture checkbox model is now driven by `MenuItem.IsChecked` (mouse,
keyboard and UI Automation `TogglePattern`), not only by Click. Main-navigation
toggles persist immediately, inherited hotkey tasks resolve the current default,
and the AfterCaptureWindow records an explicit override when its inherited flags
are changed. In task mode the Image Editor's `AutoCopyImageToClipboard` option
cannot override the after-capture Copy flag; standalone editor auto-copy still
works.

Verification: [`after-capture-copy-regression.md`](after-capture-copy-regression.md),
[`tests/after-capture-copy-regression.ps1`](../tests/after-capture-copy-regression.ps1)
and [`verification/after-capture-copy/`](verification/after-capture-copy/).
The final run passed 192/192 checks with 0 warnings, including Copy/Save/Annotate
combinations, UI `TogglePattern` and mouse toggles, restart persistence,
AfterCaptureWindow, editor auto-copy and hotkey inherit/override. The clipboard
assertions use a sentinel image plus sequence number, dimensions and pixel hash
so an old clipboard image cannot be mistaken for a new capture.

## Performance optimization

Startup, idle, capture and editor memory/CPU were measured before and after
lazy-loading and lifecycle fixes. Startup improved from 1214 ms to 1099 ms;
fresh idle WS dropped from 208.6 MB to 157.9 MB at 60 s, managed assemblies from
97 to 85 and timers from 4 to 2. Idle CPU remains noise-level (0.013–0.043% of
12 cores). Capture/editor working set improved, but heavy stress retention is
not proven improved: after 10 captures + 3 editor cycles the app stabilizes
around 382 MB WS / 464 MB private with only ~16.7 MB live managed heap, so most
retained memory is native/allocator high-water. No retention target is claimed.

Verification: [`perf-audit.md`](perf-audit.md), [`perf-baseline.md`](perf-baseline.md),
[`perf-optimization.md`](perf-optimization.md) and `artifacts/perf/`.
Regression: after-capture copy 192/192 PASS, simplified UI PASS, region capture
10/10 PASS, UI smoke PASS, removed-capture features 8/8 PASS.

## Release artifact

The first portable release was built from this tree:

| Item | Value |
| --- | --- |
| Release | https://github.com/SCuong/Stohs/releases/tag/v22.2.0 |
| Asset | `Stohs-22.2.0-portable-x64.zip` |
| Size | 50,847,574 bytes |
| SHA-256 | `d414bb637ffcdd5dc09d95ddbca662b0820d4d2e25cc1ef0759187cca20776dc` |

The archive was rebuilt after the rebrand audit. It now contains `LICENSE.txt`,
`NOTICE.md`, `PRIVACY.md`, `Licenses/` and `Languages/` (28 cultures), excludes
the portable runtime-data folder, and includes the audit fixes. It was extracted
to a clean folder and launched without arguments. The included `Portable` marker
kept settings beside the executable, the start screen appeared, the main window
reported `Stohs 22.2 Portable`, and `-ExitStohs` closed the app cleanly. See
[`verification/release-asset.txt`](verification/release-asset.txt).

## Known limitations and follow-up work

1. **Update check** currently returns `Update check failed` because the
   `SCuong/Stohs` GitHub repository is **private**, so the app's unauthenticated
   GitHub API request receives HTTP 404. The `v22.2.0` release and portable asset
   exist. Making the repository public (or pointing the checker at a public
   release repository) enables the update check without code changes.
2. **Hotkey conflicts** with an installed ShareX are expected; Stohs uses a new
   mutex, settings folder and installer identity, so both can coexist, but they
   cannot own the same global hotkeys at the same time.
3. **OAuth callback** intentionally remains on the upstream ShareX domain because
   the built-in OAuth applications are registered there. A Stohs-specific OAuth
   app registration is required before changing it.
4. **Browser extension host IDs** intentionally remain `com.getsharex.sharex` and
   `firefox@getsharex.com` so the existing ShareX browser extension keeps
   working. The executable, descriptions and branding are Stohs.
5. **Store/Steam identities** are rebranded in source, but publishing requires
   new Store/Steam ownership and signing; those packages were not published.
