# Contributing to Stohs

## Reproduce a problem

Search [existing issues](https://github.com/SCuong/Stohs/issues) first.
[Report a bug](https://github.com/SCuong/Stohs/issues/new?template=bug_report.md)
with the smallest example that shows the difference between what you
expected and what happened. For example, if pasting fails after capture,
say whether a file appeared and which after-capture options were on.

Issues are public. Use a blank document with sample text. Keep personal
screenshots, recordings, history databases, profiles and raw logs private.

## Run a focused test

Use stable Rust with the MSVC toolchain and Visual Studio C++ build tools
on Windows. From the repository root, try the headless capture test.

```powershell
cd rust
cargo test --locked -p stohs-ui --test ui_kittest capture_region_button_and_after_capture_toggles_emit_expected_state
```

| Change | Where to start |
| --- | --- |
| Saving, file names, settings or history | [stohs-core](rust/crates/stohs-core) |
| Image transformations or layer history | [stohs-editor](rust/crates/stohs-editor) |
| Capture controls, layout or keyboard navigation | [stohs-ui tests](rust/crates/stohs-ui/tests) |
| Overlay, hotkeys, clipboard or recording | [stohs-win32](rust/crates/stohs-win32) |
| How capture, editing and output fit together | [stohs-app pipeline](rust/crates/stohs-app/src/pipeline.rs) |

## Submit a change

Start a branch from `main`. For a bug fix, add a regression test that
reproduces the problem before the fix and passes afterward. In the pull
request, include the user-visible change, the test command and any
untested conditions.

The [build workflow](.github/workflows/build.yml) checks formatting,
Clippy and workspace tests. The Windows runner also builds the release
application and tests installation and desktop behavior. The desktop
harness controls input and the clipboard. Run it only on an unlocked
disposable Windows VM with its own portable profile. Report missing
hardware separately from passing tests. See the [testing rules](AGENTS.md).
