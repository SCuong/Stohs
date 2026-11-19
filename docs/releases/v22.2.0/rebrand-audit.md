# Stohs rebrand audit

Date: 2026-11-07
Scope: read-only audit of the rebranded Stohs tree. No source/config changes and no app launch.

Method:
- Case-insensitive search for `ShareX` / `Sharex` / `getsharex` in the requested file types, excluding `bin`/`obj` and standard license headers.
- Compared suspicious `Stohs` upstream references with ShareX 22.2.0 upstream files.
- Checked GitHub availability of the referenced repositories.
- Inspected `Stohs/bin/Release/win-x64`, the published portable zip, installer scripts, Store/WinGet/Steam files, native-messaging manifests and assembly resource names.

## 1. Summary counts

| Category | Count | Notes |
| --- | ---: | --- |
| (a) Required GPL/upstream attribution | 57 | Copyright/licence notices, README/NOTICE/PRIVACY, docs, release notes, test README. |
| (b) Deliberate compatibility/internal identifier | 29 | Browser host ids, OAuth callback, upstream links/docs, `.sxcu`/`.sxie`, Sul client, internal cache/temp/save ids. |
| (c) Real miss | 2 | Two stale localized Firefox add-on strings. |
| **Total non-license `ShareX`/`Sharex` occurrences** | **88** | Case-insensitive; excludes the standard `ShareX - A program...` / `Copyright ... ShareX Team` headers. |
| Additional real misses (over-renamed `Stohs` upstream refs) | 4 | `Stohs/FFmpeg`, `Stohs/DevBuilds`, AppVeyor account `Stohs`, `Stohs/RecorderDevices`. |
| **Net real misses** | **6** | 4 broken upstream references + 2 stale translations. |

The claim in `docs/rebrand-inventory.md` that `rg "ShareX"` only finds headers, attribution and compatibility identifiers is slightly optimistic; the six items below are not covered by that claim.

## 2. Real misses

| # | File:line | Why it matters | Recommended fix |
| ---: | --- | --- | --- |
| 1 | `Stohs.HelpersLib/Media/FFmpegGitHubDownloader.cs:37` | `FFmpegUpdateChecker("Stohs", "FFmpeg")` points at a non-existent repository (`github.com/Stohs` returns 404). FFmpeg download/install fails, which breaks recording and FFmpeg-backed tools. | Use `("ShareX", "FFmpeg")` as upstream 22.2.0 does, or a real fork-owned mirror. |
| 2 | `Stohs/TaskHelpers.cs:2664` | `GitHubUpdateChecker("Stohs", "DevBuilds")` points at a non-existent repository. "Download dev build" fails. | Use `("ShareX", "DevBuilds")` or a real fork-owned dev-build repository. |
| 3 | `Stohs.HelpersLib/UpdateChecker/AppVeyorUpdateChecker.cs:42` | `AccountName = "Stohs"` is not the upstream AppVeyor account (upstream uses `ShareX`); the AppVeyor dev-build download fails unless a `Stohs` project exists. `ProjectSlug = "sharex"` on line 43 is correct and should stay. | Restore `AccountName = "ShareX"` or point at a real fork AppVeyor project. |
| 4 | `Stohs.ScreenCaptureLib/Presentation/FFmpegOptions/FFmpegOptionsWindow.axaml.cs:42` | `https://github.com/Stohs/RecorderDevices/...` returns 404; the "Download recorder devices" link is broken. | Use `https://github.com/ShareX/RecorderDevices/releases/tag/v0.12.10`. |
| 5 | `Stohs/Localization/Strings.pt-PT.resx:509` | User-visible text still says "Instalar a extensão Sharex do Firefox" while the English string says "Stohs". Old branding leaks into the UI. | Change "Sharex" to "Stohs" or use neutral "extensão Firefox". |
| 6 | `Stohs/Localization/Strings.zh-CN.resx:509` | Same: "安装 Sharex 的 Firefox 扩展支持..." is user-visible old branding. | Change "Sharex" to "Stohs" or use neutral "Firefox 扩展支持". |

Minor branding/UX notes (not counted as real misses):
- `Stohs/Presentation/MainWindow/MainMenuBuilder.cs:78` uses `Strings.MainMenuBuilder_FollowStohs` ("Follow Stohs..."), but `Links.XFollow` (`Stohs.HelpersLib/Links.cs:58`) opens `x.com/ShareX`. Keep the upstream URL if desired, but relabel it "Follow ShareX..." or point it at a Stohs account.
- `Strings.resx:510` says "Install Stohs Firefox addon..." but `ApplicationSettingsViewModel.cs:753` opens the ShareX add-on. Consider "Install Firefox add-on (ShareX compatible)".
- `Stohs.Setup/InnoSetup/Stohs-setup.iss:57` comment says "Stohs 18 installed languages" but the list contains 23; stale comment.
- Internal identifiers (not user-facing): `Stohs/EasterEggs/StohsClicker/StohsClickerGame.cs:44,48,50` (`sharex-bot`, `sharex-datacenter`, `sharex-satellite` are persisted dictionary keys; display names are Stohs), `Stohs.ImageEditor/Integration/LinuxDesktopWallpaperService.cs:50` (`sharex-imageeditor-wallpaper-cache`), `Stohs.Tools/Tools/AnimatedGifTrimmer/AnimatedGifTrimmerService.cs:158` and `Stohs.Tools/Tools/VideoTrimmer/VideoTrimmerService.cs:77` (`.sharex-*` temp prefixes). Leave them or migrate with care; renaming the clicker ids resets progress for those buildings.

## 3. Deliberate compatibility/attribution items

| Item | Location | Type | Why it must stay |
| --- | --- | --- | --- |
| Copyright/licence notices | `Directory.build.props:5`, `Stohs/Localization/Strings.*.resx:68`, `Stohs.Setup/InnoSetup/Stohs-setup.iss:23`, `Stohs.Setup/WinGet/Stohs.Stohs.locale.en-US.yaml:16`, `Scripts/LicenseNotice.txt:5`, `NOTICE.md`, `LICENSE.txt`, `Licenses/ShareX_license.txt` | Attribution | GPL requires preserving upstream copyright and licence notices. |
| Upstream project/docs references | `README.md`, `NOTICE.md`, `PRIVACY.md`, `docs/*`, `artifacts/release/release-notes.md`, `tests/README.md` | Attribution | Describes the fork lineage, verification and upstream behaviour. |
| Chrome host id `com.getsharex.sharex` | `Stohs/host-manifest-chrome.json:2`, `Stohs/IntegrationHelpers.cs:82`, `Stohs.Setup/InnoSetup/Stohs-setup.iss:160` | Compatibility | The existing ShareX Chrome extension connects to this host name. Keep, but see the shared-key risk below. |
| Firefox host id `ShareX` / `firefox@getsharex.com` | `Stohs/host-manifest-firefox.json:2,7`, `Stohs/IntegrationHelpers.cs:83`, `Stohs.Setup/InnoSetup/Stohs-setup.iss:161` | Compatibility | The existing ShareX Firefox add-on connects to this host. Keep, but see the shared-key risk below. |
| OAuth callback `https://getsharex.com/callback/` | `Stohs.HelpersLib/Links.cs:34` | Compatibility | Built-in OAuth applications are registered on the upstream endpoint; changing it breaks OAuth uploaders until Stohs has its own apps. |
| Upstream docs/community/store links | `Stohs.HelpersLib/Links.cs:36,41-43,56-61`, `Stohs.Tools/Tools/BackgroundRemover/BackgroundRemoverViewModel.cs:38`, `Stohs/Presentation/ApplicationSettings/ApplicationSettingsViewModel.cs:752-753` | Attribution/working docs | Donate, docs, image-effects, actions, Discord, X, Reddit, Steam and the Store listing are upstream resources kept as attribution and because inherited docs are still maintained there. |
| Steam app id `400040` | `Stohs.Steam/steam_appid.txt:1`, `Stohs.HelpersLib/Links.cs:60` | Compatibility | The Steam package cannot be republished under a new app id without new Steam ownership; keep until a Stohs app id exists. |
| Microsoft Store publisher placeholder | `Stohs.Setup/MicrosoftStore/AppxManifest.xml:3` | Compatibility/placeholder | `CN=Stohs` and `Stohs.Stohs` are placeholders until a Partner Center identity/signing certificate is assigned. Keep for local builds; replace before Store submission. |
| `.sxcu` / `.sxie` formats and associations | `Stohs/IntegrationHelpers.cs:64-80`, `Stohs.Setup/InnoSetup/Stohs-setup.iss:154-157`, `Stohs.Setup/MicrosoftStore/AppxManifest.xml:39-52` | Compatibility | Existing ShareX custom uploaders and image effects must keep working. Keep, but see the shared-key risk below. |
| Sul API client `sharex-native` | `Stohs.UploadersLib/FileUploaders/Sul.cs:62` | Compatibility | The Sul server expects this client string. |
| AppVeyor project slug `sharex` | `Stohs.HelpersLib/UpdateChecker/AppVeyorUpdateChecker.cs:43` | Compatibility | Correct upstream project slug; only the account name on line 42 is wrong. |
| Internal save/cache/temp ids | `Stohs/EasterEggs/StohsClicker/StohsClickerGame.cs:44,48,50`, `Stohs.ImageEditor/Integration/LinuxDesktopWallpaperService.cs:50`, `Stohs.Tools/Tools/AnimatedGifTrimmer/AnimatedGifTrimmerService.cs:158`, `Stohs.Tools/Tools/VideoTrimmer/VideoTrimmerService.cs:77` | Internal | Not user-facing; persisted ids/cache/temp names. Keep or migrate with care. |

## 4. Identity consistency

### Verified consistent

| Area | Evidence |
| --- | --- |
| Installer identity | `Stohs.Setup/InnoSetup/Stohs-setup.iss` uses `Stohs`, `Stohs.exe`, publisher `Stohs contributors`, URL `https://github.com/SCuong/Stohs`, AppId/AppMutex `4F2C8A7E-9B3D-4E61-A5C2-7D8E1F0B6A93`. This matches `ApplicationInfo.MutexName` and `Stohs.Steam/Launcher.cs`. |
| Executables/folders | `Stohs.exe`, `Stohs_NativeMessagingHost.exe`, `Stohs_Launcher.exe`; personal folder `Documents\Stohs`; portable `<exe>\Stohs`; Steam content folder `Stohs`. |
| Settings identity | Registry policy key `SOFTWARE\Stohs`; pipe `{MachineName}-{UserName}-Stohs`; startup shortcut `Stohs.lnk`; `StartupApproved\StartupFolder\Stohs.lnk`; log `Stohs-Log-YYYY-MM.txt`; user agent `Stohs/<version>`. |
| Shell/file associations | Shell verbs `Stohs`, `StohsImageEditor`, `StohsPhotoEditor`; ProgIDs `Stohs.sxcu`, `Stohs.sxie`; installer and `IntegrationHelpers` agree. |
| Main update repository | `StohsUpdateManager` uses `SCuong/Stohs`; README/WinGet/installer URLs agree. |
| Native-messaging names | Chrome `com.getsharex.sharex` and Firefox `ShareX` match the manifests, `IntegrationHelpers` registry keys and installer keys. The manifest `path` `Stohs_NativeMessagingHost.exe` exists in the build output. |
| Resources/assemblies | All `avares://` URIs use `Stohs`/`Stohs.*`; `ResourceManager` base names match the embedded manifest resources (`Stohs.Localization.Strings`, `Stohs.AvaloniaUI.Localization.Strings`, `Stohs.HelpersLib.Localization.Strings`, etc.); `InternalsVisibleTo` is `Stohs.PhotoEditor`; `RootNamespace` is `Stohs.AvaloniaUI` for the `Stohs.Avalonia` assembly; `LogicalName` entries for `Stohs.Icons.Legacy.*` and `Stohs.Tools.DirectoryIndexer.IndexerDefault.css` match their loaders. |
| Icons/logo | `Stohs_Icon.ico`, `Stohs_File_Icon.ico`, `Stohs_Icon_White.ico`, `Stohs_Logo.png`, Steam icon and Store tiles are distinct from the upstream ShareX assets and use the new Stohs "S" mark. |

### Mismatches/risks

| Area | Issue |
| --- | --- |
| Shared native-messaging keys | `com.getsharex.sharex` and `ShareX` are shared with ShareX. The installer (`Stohs-setup.iss:160-161`) and the app (`IntegrationHelpers.cs:366,410`) overwrite them; uninstall (`IntegrationHelpers.cs:371,415` and installer `uninsdeletekey`) removes them unconditionally. Installing/uninstalling Stohs can break ShareX's browser integration. |
| Shared `.sxcu`/`.sxie` keys | The extension keys are shared. `IntegrationHelpers.cs:275,326` removes `.sxcu`/`.sxie` unconditionally; the installer (`Stohs-setup.iss:154-157`) marks them `uninsdeletekey`. Toggling Stohs integration off or uninstalling Stohs can delete ShareX's file association. The Stohs-specific ProgIDs (`Stohs.sxcu`, `Stohs.sxie`) themselves are safe. |
| Store identity | `AppxManifest.xml:3` uses `Identity Name="Stohs.Stohs"` and `Publisher="CN=Stohs"`. These are placeholders, not a Partner Center-reserved identity; Store submission will fail until replaced, and local sideload needs a matching self-signed certificate. |
| Steam identity | `steam_appid.txt` is `400040` (upstream ShareX app id). This is deliberate until a new Steam app id exists, but Stohs cannot be published as a separate Steam app with this id. |
| WinGet identity | `PackageIdentifier: Stohs.Stohs` must be reserved/submitted in winget-pkgs before publishing; that cannot be verified from this repo. `MinimumOSVersion: 6.1.7601.0` (Windows 7) and `Scope: machine` conflict with the .NET 10 app and the installer's per-user fallback. |
| OS minimums | Project says `10.0.22621.0` (`Stohs.csproj:8`), Inno says `10.0.14393` (`Stohs-setup.iss:37`), Store says `10.0.18362.0` (`AppxManifest.xml:18`), WinGet says `6.1.7601.0` (`Stohs.Stohs.installer.yaml:6`). The WinGet value is definitely too low for .NET 10; align all four to the actual tested minimum. |
| Installer locales | Inno `[Files]` (`Stohs-setup.iss:111-133`) and `[InstallDelete]` (`:58-103`) cover 23 languages, but the build output has 28. Missing: `cs`, `da`, `hi`, `sv`, `th`. Users of those languages get English in the installer build; old root resource dirs for those five are also not cleaned. |
| Portable/CI artifacts | Raw `Stohs/bin/Release/win-x64` has no `Languages/` or `Licenses/`; locale dirs are at the root. The published `artifacts/release/Stohs-22.2.0-portable-x64.zip` has the same layout and no `Licenses/`, `LICENSE.txt` or `NOTICE.md`. The CI workflow uploads the raw build output (`.github/workflows/build.yml:27`). |
| Build-output hygiene | `Stohs/bin/Release/win-x64/Stohs` is a runtime data folder from a portable run (`History.db`, `ApplicationConfig.json`, `UploadersConfig.json`, `HotkeysConfig.json`, `Logs`, `Screenshots`). It must not be zipped/published. It also contains a stale `ShareX_hP7N1DAOnx.gif` screenshot from an earlier run. |
| Old build directories | The repo root still contains `ShareX.Avalonia`, `ShareX.HelpersLib`, ... `ShareX.UploadersLib` directories with stale `bin/obj` output (including old `ShareX.*.dll` assemblies). They are not referenced by `Stohs.sln`, but they are confusing audit/packaging noise. Delete as cleanup. |

## 5. Build-output sanity

`Stohs/bin/Release/win-x64` top level:

| Check | Result | Notes |
| --- | --- | --- |
| `Stohs.exe` | Present | Main executable. |
| `Stohs_NativeMessagingHost.exe` | Present | Native host referenced by both manifests. |
| `host-manifest-chrome.json` | Present | `name` = `com.getsharex.sharex`, `path` = `Stohs_NativeMessagingHost.exe`. |
| `host-manifest-firefox.json` | Present | `name` = `ShareX`, `path` = `Stohs_NativeMessagingHost.exe`. |
| `Stohs_File_Icon.ico` | Present | Used by shell associations. |
| `Languages/` | Missing | 28 locale dirs are present at the root instead (`ar-YE` ... `zh-TW`, including `cs`, `da`, `hi`, `sv`, `th`). The Setup packaging step creates `Languages/`; the raw build does not. |
| `Licenses/` | Missing | `Licenses/` exists in the repo root and is added by Setup packaging; the raw build and published portable zip do not contain it. |
| `ShareX*` files | None at top level | One stale `ShareX_...gif` screenshot exists inside the `Stohs/` user-data folder. |
| `Stohs/` runtime data | Present | Contains `History.db`, configs, `Logs`, `Screenshots`; exclude from artifacts. |
| Old `ShareX.*` dirs | Present at repo root | Stale `bin/obj` only; not in the solution. |

Published `artifacts/release/Stohs-22.2.0-portable-x64.zip`:

| Check | Result | Notes |
| --- | --- | --- |
| `Stohs.exe` / native host / manifests / icon | Present | |
| `Portable` marker | Present | Portable mode works. |
| `Languages/` | Missing | 28 locale dirs are at the archive root instead. |
| `Licenses/` | Missing | No `LICENSE.txt` or `NOTICE.md` either. This is a GPL/third-party notice gap for the published portable artifact. |
| `ShareX`-named entries | None | |
| Locale coverage | 28/28 at root | `cs`, `da`, `hi`, `sv`, `th` are included. |

Installer packaging:

| Check | Result | Notes |
| --- | --- | --- |
| `[Files]` locale coverage | 23/28 | Missing `cs`, `da`, `hi`, `sv`, `th`. |
| `[InstallDelete]` locale coverage | 23/28 | Same five missing; stale root resources for them are not removed. |
| `Licenses/` | Included | `[Files]` copies `Licenses\*.txt`; `LICENSE.txt` is shown as the installer licence page. `NOTICE.md` is not installed. |
| Native messaging | Included | Both manifests are copied by `*.json`; registry keys are written. |

Native messaging:

| Check | Result | Notes |
| --- | --- | --- |
| Manifest `path` exists | Yes | `Stohs_NativeMessagingHost.exe` is in the build output. |
| Chrome key/name | Match | Registry `com.getsharex.sharex` == manifest `name`. |
| Firefox key/name | Match | Registry `ShareX` == manifest `name`. |
| Allowed extension/add-on ids | Match upstream | Chrome `nlkoigbdolhchiicbonbihbphgamnaoc`; Firefox `firefox@getsharex.com`. |
| Relative `path` | Caveat | Both manifests use `Stohs_NativeMessagingHost.exe` (relative). Chrome on Windows resolves this against the manifest directory; Firefox documentation/examples prefer an absolute path. Upstream ShareX uses the same relative form, so this is inherited, but if Firefox native messaging fails, write the absolute `{app}` path during install. |

Resource/assembly consistency:

- `avares://` URIs: all use `Stohs` / `Stohs.*`; no `avares://ShareX...` remains.
- `ResourceManager` base names: verified against the actual manifest resource names in the built assemblies:
  - `Stohs.Localization.Strings`
  - `Stohs.AvaloniaUI.Localization.Strings` (assembly `Stohs.Avalonia`)
  - `Stohs.HelpersLib.Localization.Strings`
  - `Stohs.Tools.Localization.Strings`
  - `Stohs.UploadersLib.Localization.Strings`
  - `Stohs.ImageEditor.Localization.Strings`
- `InternalsVisibleTo`: only `Stohs.PhotoEditor` (in `Stohs.ImageEditor.csproj`).
- `RootNamespace`: `Stohs.AvaloniaUI` for the `Stohs.Avalonia` assembly; all other project/namespace names are Stohs-based.
- `LogicalName`: `Stohs.Icons.Legacy.*` and `Stohs.Tools.DirectoryIndexer.IndexerDefault.css` match their loaders.
- Icons/logo: new Stohs assets, not upstream ShareX artwork.

## 6. Top 10 risks (prioritized)

| # | Risk | Evidence | Fix |
| ---: | --- | --- | --- |
| 1 | FFmpeg download is broken | `FFmpegGitHubDownloader.cs:37` -> `Stohs/FFmpeg` (404); upstream uses `ShareX/FFmpeg` (200). | Restore the `ShareX` owner or a real fork mirror. |
| 2 | Dev-build and AppVeyor downloads are broken | `TaskHelpers.cs:2664` -> `Stohs/DevBuilds` (404); `AppVeyorUpdateChecker.cs:42` uses account `Stohs` instead of upstream `ShareX`. | Restore `ShareX` owner/account or point at fork-owned repos/projects. |
| 3 | RecorderDevices link is broken | `FFmpegOptionsWindow.axaml.cs:42` -> `Stohs/RecorderDevices` (404); upstream uses `ShareX/RecorderDevices` (200). | Restore the upstream URL. |
| 4 | Shared browser/file-association keys can break ShareX | Unconditional overwrite/delete of `com.getsharex.sharex`, `ShareX`, `.sxcu`, `.sxie` in `IntegrationHelpers.cs` and `Stohs-setup.iss`. | Only remove a shared key if its current value still points to Stohs; restore/leave ShareX's value otherwise; document the conflict. |
| 5 | Portable/CI artifacts lack GPL/third-party notices | Published zip has no `Licenses/`, `LICENSE.txt` or `NOTICE.md`; CI uploads raw build output. | Build the portable artifact through `Stohs.Setup` (`CreatePortable`) or copy `Licenses/`, `LICENSE.txt`, `NOTICE.md`; update CI. |
| 6 | Installer ships 23/28 locales and does not clean five old locale dirs | Inno `[Files]`/`[InstallDelete]` omit `cs`, `da`, `hi`, `sv`, `th`. | Add the five languages to both lists (or generate the lists from the build output). |
| 7 | OS minimum metadata is inconsistent | Project 10.0.22621.0, Inno 10.0.14393, Store 10.0.18362.0, WinGet 6.1.7601.0. | Pick the real tested minimum (at least Windows 10; .NET 10 does not support Windows 7) and align all four; at minimum fix WinGet's Windows 7 value. |
| 8 | Store/Steam/WinGet publishing identities are placeholders | `CN=Stohs` / `Stohs.Stohs`; Steam app id 400040; WinGet `Stohs.Stohs` not reserved. | Obtain Partner Center, Steam and WinGet identities before publishing; keep placeholders only for local builds. |
| 9 | Raw build output/portable layout mismatch and user data | No `Languages/`/`Licenses/`; locale dirs at root; `Stohs/` runtime data folder with `History.db`, configs, logs, screenshots. | Clean the build output before packaging; use the Setup layout; never zip the `Stohs/` data folder. |
| 10 | Update check fails and minor branding leftovers remain | `SCuong/Stohs` is private (API 404); pt-PT/zh-CN still say "Sharex"; "Follow Stohs..." opens `x.com/ShareX`. | Make the release repo public (or point the checker at a public repo); fix the two translations; relabel the follow link. |

## 7. Recommended fix order

1. Fix the four broken upstream references (`FFmpeg`, `DevBuilds`, AppVeyor account, `RecorderDevices`).
2. Fix the two localized "Sharex" strings.
3. Guard shared registry keys so Stohs cannot delete/overwrite ShareX's browser and `.sxcu`/`.sxie` integrations; update `docs/rebrand-inventory.md` to document the shared-key limitation.
4. Add `Licenses/`, `LICENSE.txt` and `NOTICE.md` to the portable/CI artifacts; build portable output via `Stohs.Setup`.
5. Add `cs`, `da`, `hi`, `sv`, `th` to the Inno `[Files]` and `[InstallDelete]` lists.
6. Align OS minimum metadata across project, Inno, Store and WinGet.
7. Replace Store/Steam/WinGet placeholders before any public release; make `SCuong/Stohs` public or repoint the update checker.
8. Clean `Stohs/bin/Release/win-x64/Stohs` and the stale top-level `ShareX.*` build directories before packaging.
9. Relabel "Follow Stohs..." / "Install Stohs Firefox addon..." to avoid implying a Stohs-owned upstream account/add-on.
