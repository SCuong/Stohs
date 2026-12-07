# Stohs

Stohs is a native Windows screenshot and recording app written in Rust. It
supports region, window and monitor capture, annotation, Photo Editor, GIF and
MP4 recording, and local capture history.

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

The Windows [build workflow](.github/workflows/build.yml) builds and checks an
extracted portable package. See the [documentation](docs/README.md) for the Rust
architecture and desktop regression harness.

## Licensing

Stohs is derived from [ShareX](https://github.com/ShareX/ShareX), copyright
2007–2026 ShareX Team, and is licensed under [GNU GPL v3](LICENSE.txt). See
[NOTICE](NOTICE.md) for the upstream source revision and third-party attribution,
and [Privacy](PRIVACY.md) for data handling. The previous implementation is
available in Git history.
