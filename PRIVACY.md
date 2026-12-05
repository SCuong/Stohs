# Privacy

Stohs is a local Windows desktop application. It does not include advertising,
telemetry or analytics, and it does not create an account for the user.

## Data stored locally

Stohs stores its configuration, logs, history and captures in the user's personal
folder (`Documents\Stohs` by default, or the folder beside the executable in portable
mode). Capture history is stored in a local SQLite database. Logs are written only
when logging is enabled and can be disabled through the system options.

The Windows Rust build uses a separate `Stohs-Rust` profile by default, beside
the executable in portable mode or under Documents otherwise. It saves the
capture history and user-selected output locally. Diagnostic logs contain
operational events and can be disabled in the advanced settings for the next
launch. Windows administrators can also set `DisableLogging` in the Stohs
system options. Log cleanup is optional. It retains the active log and applies
the configured file count to dated logs in the Rust profile. Sandbox mode
uses temporary storage and keeps capture history in memory.

## Network access

The Rust edition processes captures, recordings, editor files and history on
the device. The About link opens GitHub in the default browser when clicked.
If you choose a network folder for your files, Windows accesses that folder
with your existing permissions.

The C# edition can check for updates on GitHub. You can disable update checks
in settings or with the `DisableUpdateCheck` system option. It can download
optional components when you request them. Where a build exposes an uploader,
it sends files directly to the selected destination and may open that
provider's OAuth authorisation. The destination's privacy policy applies.

## Upstream

Stohs is derived from ShareX. ShareX's privacy policy is available at
https://getsharex.com/privacy-policy and is referenced for inherited behaviour.
