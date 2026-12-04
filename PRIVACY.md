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

Stohs only contacts the network when a feature the user invokes needs it:

- Uploading to a destination configured by the user.
- Checking for updates against the Stohs GitHub releases API. Update checking can be
  disabled by the user or by the `DisableUpdateCheck` system option.
- OAuth authorisation for uploaders that require it.
- Downloading optional components (for example FFmpeg or OCR models) when the user
  requests them.

Uploads are sent directly to the destination the user selects. Stohs does not proxy
uploads through a Stohs-operated server. Third-party destinations have their own
privacy policies.

## Upstream

Stohs is derived from ShareX. ShareX's privacy policy is available at
https://getsharex.com/privacy-policy and is referenced for inherited behaviour.
