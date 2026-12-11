# Stohs

Stohs is a native Windows screenshot and recording app written in Rust.
Capture part of your screen, annotate it, and save it or paste it into another app.
Captures, recordings, and history stay on your device.

## Download

Get the x64 installer or portable ZIP from [GitHub Releases](https://github.com/SCuong/Stohs/releases/latest).
The installer adds a Start menu shortcut for the current user. The portable ZIP
keeps its settings and captures alongside the executable. See the
[installation guide](docs/installation.md) for setup, SHA-256 verification,
and moving from an older version.

## Take a screenshot

1. Open Stohs and choose **Region**, or press **Ctrl+Print Screen**.
2. Drag over the area you want to capture. Release to capture it, or press **Esc** to cancel.
3. Open the capture from **Recent captures** to annotate it. In the editor,
   **Ctrl+S** saves, **Ctrl+Shift+S** saves a separate file, and **Ctrl+C** copies the image.

By default Stohs saves screenshots to disk and copies them to the clipboard.
Enable **Annotate image** in **After capture tasks** to open the editor before those
tasks run. **Hotkey settings** lets you change the capture shortcut if Windows
or another app is already using it.

Stohs also captures specific windows and monitors, records GIF and MP4, and
includes a Photo Editor, screen color picker, and searchable local history.

## Screenshots

![Stohs Capture screen with the Region button and its keyboard shortcut](docs/screenshots/capture.png)

![Region selection with a numbered marker, annotation controls, and the pixel magnifier](docs/screenshots/region-annotation.png)

![Image Editor showing padding and corner controls around a sample capture](docs/screenshots/image-editor.png)

These images were captured on a Windows test desktop using sample data.

## Build and test

Use the stable Rust MSVC toolchain and Visual Studio C++ build tools on Windows.

```powershell
cd rust
cargo build --release --locked -p stohs-app
cargo test --workspace --locked
```

The executable is `rust/target/release/Stohs.exe`. For portable mode, place an
empty `Portable` file beside the executable before opening it. The app stores
its portable profile in `Stohs-Rust` beside the executable. A normal Windows
launch uses a separate Rust profile under the user Documents folder by default.

The [build workflow](.github/workflows/build.yml) compiles and tests the Windows
packages and runs the desktop regression harness in a disposable VM. See the
[developer documentation](docs/README.md) for the crate layout and test entry points.

## Licensing

Stohs is derived from [ShareX](https://github.com/ShareX/ShareX), copyright
2007–2026 ShareX Team, and is licensed under [GNU GPL v3](LICENSE.txt). See
[NOTICE](NOTICE.md) for the upstream source revision and third-party attribution,
and [Privacy](PRIVACY.md) for data handling. The previous implementation is
available in Git history.
