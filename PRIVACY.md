# Privacy

Stohs is a local Windows desktop application. It does not include advertising,
telemetry or analytics, and it does not create an account for the user.

## Data stored locally

Stohs uses a `Stohs-Rust` profile by default, beside the executable in portable
mode or under Documents otherwise. Capture history is stored in a local SQLite
database, and captures are saved to the selected output folder. Diagnostic logs contain
operational events and can be disabled in the advanced settings for the next
launch. Windows administrators can also set `DisableLogging` in the Stohs
system options. Log cleanup is optional. It retains the active log and applies
the configured file count to dated logs in the Rust profile. Sandbox mode
uses temporary storage and keeps capture history in memory.

## Network access

Stohs processes captures, recordings, editor files and history on
the device. The About link opens GitHub in the default browser when clicked.
If you choose a network folder for your files, Windows accesses that folder
with your existing permissions.

## Upstream

Stohs is derived from ShareX. ShareX's privacy policy is available at
https://getsharex.com/privacy-policy and is referenced for inherited behaviour.
