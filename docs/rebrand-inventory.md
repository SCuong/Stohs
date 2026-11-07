# Rebrand inventory and policy

This document records how ShareX was turned into Stohs and which upstream
identities were deliberately kept for compatibility.

## Completed rename

| Category | Change |
| --- | --- |
| Project directories | `ShareX.*` → `Stohs.*`; main project `ShareX` → `Stohs` |
| Solution files | `ShareX.sln` → `Stohs.sln`; `ShareX.ImageEditor.sln` → `Stohs.ImageEditor.sln` |
| Assemblies / namespaces | `ShareX.*` → `Stohs.*`; `ShareX.AvaloniaUI` → `Stohs.AvaloniaUI` |
| C# source | `using ShareX...`, `namespace ShareX...`, type names, `avares://ShareX...`, `x:Class`, `xmlns` |
| Resource keys | `ShareX_Icon`, `ShareX_Logo`, `ShareX_Icon_White` → `Stohs_*`; theme keys `ShareX.Brush.*` → `Stohs.Brush.*` |
| UI strings | Product name, window titles, messages, About, installer, Store manifest |
| Executables | `Stohs.exe`, `Stohs_NativeMessagingHost.exe`, `Stohs_Launcher.exe` |
| Icons | New Stohs icon, white icon, logo, Steam icon and Store tiles |
| Personal folder | `Documents\Stohs`; portable `<exe>\Stohs` |
| Registry | `HKCU\SOFTWARE\Stohs`; shell verbs `Stohs`, `StohsImageEditor`, `StohsPhotoEditor` |
| Startup | `Stohs.lnk`; `StartupApproved\StartupFolder\Stohs.lnk` |
| IPC | New mutex `4F2C8A7E-9B3D-4E61-A5C2-7D8E1F0B6A93`; pipe includes `Stohs` |
| Installer | New AppId/AppMutex, publisher `Stohs contributors`, Stohs file names |
| Update checker | GitHub owner `SCuong`, repo `Stohs` |
| Logs | `Stohs-Log-YYYY-MM.txt` |
| User agent | `Stohs/<version>` |
| Copyright | Upstream `ShareX Team` notices preserved; `Stohs contributors` added |

## Deliberately preserved for compatibility

| Item | Reason |
| --- | --- |
| `.sxcu` custom uploader extension and syntax | Existing ShareX custom uploaders must keep working |
| `.sxie` image effect extension and format | Existing effect packages must keep working |
| Chrome host id `com.getsharex.sharex` | The existing ShareX Chrome extension connects to this host name |
| Firefox host id `ShareX` and `firefox@getsharex.com` | The existing ShareX Firefox add-on connects to this host |
| OAuth callback `https://getsharex.com/callback/` | Built-in OAuth apps are registered on that endpoint |
| Steam app id `400040` | The Steam package cannot be republished without a new app id |
| Microsoft Store publisher identity placeholder | Publishing needs a new signing identity |
| Upstream ShareX community/store links | Attribution and upstream community access |
| `ShareX Team` copyright notices | GPL attribution requirement |

## Intentional separation from ShareX

Stohs uses a different mutex, personal folder, registry key and installer
identity, so it can be installed alongside ShareX without overwriting its data.
The trade-off is that Stohs does not automatically import a ShareX profile. The
Settings page already has import/export; a future migration command can copy a
ShareX profile explicitly.

## Files that matter most

- `Stohs/Infrastructure/ApplicationInfo.cs` — name, mutex, pipe.
- `Stohs/Infrastructure/AppPaths.cs` — personal folder, logs, screenshots.
- `Stohs/IntegrationHelpers.cs` — shell menus, file associations, browser hosts.
- `Stohs/SystemOptions.cs` — policy registry key.
- `Stohs/StartupManager.cs` — startup shortcut.
- `Stohs/StohsUpdateManager.cs` — GitHub update repository.
- `Stohs.HelpersLib/Links.cs` — project, docs, community links.
- `Stohs.HelpersLib/StohsResources.cs` — user agent, logo, icon.
- `Stohs.Setup/InnoSetup/Stohs-setup.iss` — installer identity.
- `Stohs.Setup/MicrosoftStore/AppxManifest.xml` — Store identity.
- `Stohs.Setup/WinGet/*.yaml` — WinGet identity.
- `Stohs/host-manifest-chrome.json`, `host-manifest-firefox.json` — browser host.
- `Stohs.Steam/Launcher.cs` — mutex, content folder, executable names.

## Verification of the rename

- `rg "ShareX"` now only finds license/copyright headers, upstream attribution,
  the compatibility identifiers above and the upstream docs links.
- The Release x64 build completes with 0 warnings and 0 errors.
- The app launches, renders the Stohs start screen and main window, and the
  About window shows the Stohs logo and links.
- The installed ShareX and Stohs can run at the same time (different mutex and
  settings), though they cannot share the same global hotkeys.

## Audit follow-up (2026-11-07)

An independent audit (`docs/rebrand-audit.md`) found six real misses and several
packaging risks. The following were fixed:

| Issue | Fix |
| --- | --- |
| FFmpeg download pointed at `Stohs/FFmpeg` | Restored upstream `ShareX/FFmpeg` |
| Dev-build download pointed at `Stohs/DevBuilds` | Uses `SCuong/Stohs` prereleases |
| AppVeyor checker used account `Stohs` | Restored upstream `ShareX` account (method is unused) |
| RecorderDevices link pointed at `Stohs/RecorderDevices` | Restored upstream `ShareX/RecorderDevices` |
| `pt-PT`/`zh-CN` Firefox add-on text still said `Sharex` | Changed to `Stohs` |
| Shared `.sxcu`/`.sxie`/native-messaging keys could be deleted on uninstall | App and installer now delete them only when they point at Stohs |
| Portable/CI artifacts lacked `Licenses/`, `LICENSE.txt`, `NOTICE.md` | Setup and CI staging now copy them |
| Installer shipped 23/28 locales | Added `cs`, `da`, `hi`, `sv`, `th` |
| OS minimum metadata disagreed | Aligned project, Inno, Store and WinGet to Windows 11 22621 |
| Old `ShareX.*` build directories at repo root | Removed (ignored build artifacts only) |

The “Follow Stohs” menu action now opens the Stohs GitHub repository instead of
the upstream ShareX X account. The browser-extension host ids and OAuth callback
remain upstream-compatible by design.
