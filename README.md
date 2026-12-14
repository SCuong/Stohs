# <picture><source media="(prefers-color-scheme: dark)" srcset="rust/assets/icons/stohs-white-256.png"><img src="rust/assets/icons/stohs-256.png" width="38" height="38" alt="" align="absmiddle"></picture> Stohs

Stohs is a native Windows app for capturing a region, marking it up, and saving it or pasting it into another app. Your captures and history stay on your device.

**[Download the Windows x64 installer](https://github.com/SCuong/Stohs/releases/download/v0.1.1/Stohs-0.1.1-setup-x64.exe)** · [Portable ZIP](https://github.com/SCuong/Stohs/releases/download/v0.1.1/Stohs-0.1.1-portable-x64.zip) · [Release notes and checksums](https://github.com/SCuong/Stohs/releases/tag/v0.1.1)

![Stohs Image Editor with markup tools and controls for padding, rounded corners, and shadows](docs/screenshots/image-editor.png)

## Take your first screenshot

1. Press <kbd>Ctrl</kbd> + <kbd>Print Screen</kbd> or choose **Region** in Stohs.
2. Drag over the area to capture. Release to take the screenshot or press <kbd>Esc</kbd> to cancel.
3. Open the image from **Recent captures** to add arrows, text, or highlights. In the editor, <kbd>Ctrl</kbd> + <kbd>S</kbd> saves and <kbd>Ctrl</kbd> + <kbd>C</kbd> copies the image. Use <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>S</kbd> to save a separate file.

Stohs saves and copies new captures by default. Enable **Annotate image** under **After capture tasks** to open the editor before those tasks run. If another app uses the capture shortcut, change it under **Hotkey settings**.

## Install or run portable

The installer adds Stohs to the Start menu for your Windows account. For portable mode, extract the entire ZIP to a writable folder and open `Stohs.exe`. Keep the `Portable` marker next to it so Stohs stores its profile alongside the executable.

The downloads are unsigned. The [v0.1.1 release notes](https://github.com/SCuong/Stohs/releases/tag/v0.1.1) list the Windows checks and their limitations. See the [installation guide](docs/installation.md) for SHA-256 verification, updates, and importing an older profile.

See [portable release measurements](docs/releases/portable-comparison.md) for Stohs and ShareX download sizes, launch times and memory use. [Region capture timings](docs/releases/portable-comparison.md#region-capture-on-a-development-build) cover a development build from before v0.1.1.

## Other capture tools

- Capture a window or monitor, or join a scrolling region into one image.
- Record part of the screen as GIF or MP4. MP4 can include system audio and microphone input.
- Find previous captures in local History, pick a screen color, or open the Photo Editor for layers and adjustments.

<details>
<summary>See the Capture screen and region selection</summary>

![Stohs Capture screen with its Region shortcut and Window, Monitor, Record, and GIF buttons](docs/screenshots/capture.png)

![Region selection with a draw toolbar, numbered marker, and pixel magnifier](docs/screenshots/region-annotation.png)

</details>

Screenshots show the v0.1.0 interface with sample data. Starting with v0.1.1, the app and installer use the transparent Contact icon.

## Build from source

On Windows, install the stable Rust MSVC toolchain and Visual Studio C++ build tools. Run these commands from the repository root.

```powershell
cd rust
cargo build --release --locked -p stohs-app
cargo test --workspace --locked
```

The executable is `rust/target/release/Stohs.exe`. See the [developer documentation](docs/README.md) for the crate layout and the [Windows build workflow](.github/workflows/build.yml) for how the installer and desktop workflow are tested.

## Feedback and contributions

Did your arrow show up when you pasted the screenshot into Paint?
[Tell us where you got stuck](https://github.com/SCuong/Stohs/issues/7) in English or Vietnamese. A sentence is enough. Please leave out personal images and logs.

[Report a Windows bug](https://github.com/SCuong/Stohs/issues/new?template=bug_report.md)
using sample data. The [contributor guide](CONTRIBUTING.md) maps features to
crates and shows how to run a focused test without capturing your desktop.

## License and privacy

Stohs is derived from [ShareX](https://github.com/ShareX/ShareX), copyright 2007–2026 ShareX Team, and is licensed under [GNU GPL v3](LICENSE.txt). See [NOTICE](NOTICE.md) for the upstream revision and third-party attribution, and [Privacy](PRIVACY.md) for data handling.
