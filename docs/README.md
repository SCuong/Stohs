# Stohs documentation

| Location | Contents |
| --- | --- |
| [Installation and upgrades](installation.md) | Installer, portable ZIP, checksums, and legacy profiles |
| [Windows v0.1.1 release](https://github.com/SCuong/Stohs/releases/tag/v0.1.1) | Downloads, checksums and verification results |
| [Windows v0.1.0 verification](releases/v0.1.0.md) | Tested builds, performance, limitations and how to repeat the checks |
| [Portable comparison](releases/portable-comparison.md) | Stohs and ShareX download sizes, window timings and memory samples |
| [Rust architecture](rust-rewrite/ARCHITECTURE.md) | Application crates and Windows integration |
| [Windows regression harness](../rust/scripts/windows-bench-and-smoke.ps1) | Portable desktop tests |
| [After-capture copy behavior](regression/after-capture-copy-regression.md) | Clipboard behavior shared across versions |
| [Release v22.2.0](releases/v22.2.0/README.md) | Historical release, checksums, and verification |

Generated files go under the repository-root `artifacts/` directory. Selected
evidence under `docs/` is checked in with the report it supports.

## Application icons

The Contact mark repeats a selected region while preserving the original.
The app uses the white mask on dark surfaces and tints it black on light ones.
The installer and executable embed the Windows icon. Both icon sets have
eight sizes from 16 to 256 px, with extra space around the inner shape at
32 px and below.

To regenerate the committed SVG, PNG and ICO files, install Pillow 12.3.0 and
resvg-py 0.5.0 in a Python 3.11 environment. From the repository root, run
`python rust/scripts/generate_brand_icons.py --preview artifacts/contact.png`.
Cargo builds use the committed assets directly. Windows packaging uses
Python 3 and its standard library to compare each Windows icon resource
in the app and installer with the corresponding image in `stohs.ico`.
To check downloaded binaries on Windows, run
`python rust/scripts/verify_windows_icons.py <path-to-Stohs.exe> <path-to-setup.exe>`
from a checkout of the same release.
