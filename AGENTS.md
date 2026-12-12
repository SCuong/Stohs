# Testing Stohs

- Do not start the three-hour, 200-cycle soak test. Leave the workflow's
  `soak` input false and omit `-RunSoak`, including during repo reviews.
  Use the standard Windows regression suite. If a release gate requires
  a soak, report it as unmet and leave the gate intact.
- Use a GitHub-hosted Windows runner (`windows-latest`) for Release builds
  and automated checks. The build workflow is
  [`.github/workflows/build.yml`](.github/workflows/build.yml).
- Run the [Rust desktop regression harness](rust/scripts/windows-bench-and-smoke.ps1)
  on a disposable Windows VM with an unlocked interactive desktop and a separate
  portable Stohs profile. Use Windows PowerShell in STA mode. Report tests as
  blocked when the runner lacks the required display, audio, input or clipboard.
- Use the user's desktop, running Stohs instance, mouse, keyboard, or
  clipboard for testing only when the user explicitly authorizes it.
