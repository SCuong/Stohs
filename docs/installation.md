# Install Stohs

Download Stohs from the [official GitHub Releases page](https://github.com/SCuong/Stohs/releases/latest).
The downloads are built for x64 Windows.

| Download | How to use it |
| --- | --- |
| `Stohs-<version>-setup-x64.exe` | Run the installer and open Stohs from the Start menu. The default install location is `%LOCALAPPDATA%\Programs\Stohs`. |
| `Stohs-<version>-portable-x64.zip` | Extract the whole ZIP to a folder you can write to. Open `Stohs.exe` from that folder. Keep the `Portable` marker next to it. |
| `Stohs-<version>-corresponding-source.zip` | Build the release with its locked and vendored dependencies. See `SOURCE.txt` in the app package and `build-identity.json` on the release page. |

Compare the SHA-256 hash of the downloaded file with `SHA256SUMS.txt` from the same release.

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\Stohs-0.1.0-setup-x64.exe'
```

The installer and `Stohs.exe` are unsigned. Windows may flag them as coming
from an unknown publisher. Use the official GitHub release and verify its
SHA-256 before opening the download.

## Update or remove Stohs

- **Installed** · Exit Stohs from its notification area icon, then run the newer
  installer. To remove it, use **Settings → Apps → Installed apps → Stohs → Uninstall**.
  Your screenshots and profile remain in their existing data folders.
- **Portable** · Exit Stohs and back up `Stohs-Rust` beside the executable. Extract
  the newer ZIP into the same folder. Keep `Stohs-Rust` and any capture output folders.

## Import an older profile

The Rust build uses `Documents\Stohs-Rust` by default and leaves the older
`Documents\Stohs` profile in place. Close both versions before importing. The
import requires an unused `Stohs-Rust` destination. From the directory containing
the new executable, run the import before opening the app for the first time.

```powershell
Start-Process -FilePath '.\Stohs.exe' -ArgumentList '-ImportLegacyProfile' -Wait
```

Your output folder can be changed in **Application settings → Paths**.
