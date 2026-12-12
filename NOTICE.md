# NOTICE

Stohs is a derivative work of ShareX.

- Upstream project: [ShareX](https://github.com/ShareX/ShareX)
- Upstream version: 22.2.0
- Upstream source: [ShareX commit `6800f9c`](https://github.com/ShareX/ShareX/commit/6800f9cae2e070d412fc44cae09c9e1858fed008)
- Upstream copyright: Copyright (c) 2007-2026 ShareX Team
- Upstream licence: [GNU General Public License, version 3](https://github.com/ShareX/ShareX/blob/6800f9cae2e070d412fc44cae09c9e1858fed008/LICENSE.txt)

Stohs modifications: Copyright (c) 2026 Stohs contributors.

The full GNU GPL v3 licence text is in [`LICENSE.txt`](LICENSE.txt). The upstream
ShareX licence notice is also preserved in [`Licenses/ShareX_license.txt`](Licenses/ShareX_license.txt).

Third-party components retain their own licences. See `rust/Cargo.lock` and the
crate notices in the Windows package's `Notices` directory. Search
`Notices/index.json` for the crate name and version. In builds with numbered
notice files, each `File` points to a full text in that directory. The index
retains the original filename and SHA-256 for each entry. Identical files
share one copy. In 0.1.0 the files are in per-crate subdirectories.

The Rust menu
translations are built from the Stohs resources in `rust/assets/localization`.
The Rust PE and tray icons are built from the artwork
and generator under `rust/assets/icons` and `rust/scripts/generate_brand_icons.py`.
The legacy screen color picker uses the named RGB values from the .NET 10
[`KnownColorTable`](https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.Drawing.Primitives/src/System/Drawing/KnownColorTable.cs).
The [MIT licence](Licenses/dotnet-known-colors-license.txt) accompanies those values.

ShareX, the ShareX logo and the ShareX community links are used only to identify the
upstream project and to preserve compatibility. Stohs is not endorsed by the ShareX
Team.
