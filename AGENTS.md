# Testing Stohs

- Use a GitHub-hosted Windows runner (`windows-latest`) for Release builds
  and automated checks. The build workflow is
  [`.github/workflows/build.yml`](.github/workflows/build.yml).
- Run the [desktop regression scripts](tests/README.md) on a disposable
  Windows VM with an unlocked interactive desktop and a separate portable
  Stohs profile. GitHub-hosted `windows-latest` passed the desktop smoke,
  removed capture features, and after-capture copy tests. Use Windows
  PowerShell in STA mode and run the smoke test first when a portable profile
  needs initialization. If the runner lacks the required display, input, or
  clipboard support, report the affected tests as blocked.
- Use the user's desktop, running Stohs instance, mouse, keyboard, or
  clipboard for testing only when the user explicitly authorizes it.
