# Stohs documentation

| Document | Contents |
| --- | --- |
| [`upstream-architecture.md`](upstream-architecture.md) | ShareX 22.2.0 architecture, project map, capture/task/upload/editor pipelines, packaging and risks |
| [`rebrand-inventory.md`](rebrand-inventory.md) | What was renamed, what was deliberately kept for compatibility, and the important identity files |
| [`feature-parity.md`](feature-parity.md) | 294-feature checklist with Verified / Present / Blocked status |
| [`verification.md`](verification.md) | Build result, end-to-end tests, evidence and known limitations |
| [`verification/`](verification/) | Screenshots and logs from the verification run |
| [`rea-verification.md`](rea-verification.md) | Why REA is not used for Windows UI testing and the PowerShell UIA alternative |
| [`rebrand-audit.md`](rebrand-audit.md) | Independent audit of remaining rebrand/compatibility risks and the fixes applied |
| [`verification-additional.md`](verification-additional.md) | Additional UI feature verification (quick task menu, actions toolbar, clipboard/URL upload, auto/scrolling capture, editors) |
| [`region-capture-v21-analysis.md`](region-capture-v21-analysis.md) | Source comparison of ShareX v21 and current Stohs region hover/selection |
| [`region-capture-v21-rendering.md`](region-capture-v21-rendering.md) | Exact v21 border, hover morph, magnifier, info text and dimming specification |
| [`region-capture-verification.md`](region-capture-verification.md) | Region Capture v21 behavior restoration, test matrix and evidence |
| [`region-capture-scope-audit.md`](region-capture-scope-audit.md) | Scope/threading audit for the region capture change |
| [`region-capture-uia-cache-review.md`](region-capture-uia-cache-review.md) | UI Automation control-list cache design review and risk analysis |
| [`removed-capture-features.md`](removed-capture-features.md) | Fullscreen, active-window, transparent-region and last-region capture removed from UI, menus, hotkeys and saved config |
| [`simplified-ui.md`](simplified-ui.md) | Dedicated screenshot-app navigation, home screen and upload removal |
| [`after-capture-copy-regression.md`](after-capture-copy-regression.md) | After-capture copy/save checkbox correctness, editor auto-copy and regression matrix |
| [`perf-audit.md`](perf-audit.md) | Source audit of idle RAM/CPU, timers, caches, bitmaps and startup work |
| [`perf-baseline.md`](perf-baseline.md) | Baseline startup/idle/capture/editor measurements and profiling |
| [`perf-optimization.md`](perf-optimization.md) | Performance changes, before/after numbers, regression results and follow-ups |

## Related top-level files

- [`../README.md`](../README.md) — build, feature overview, compatibility notes.
- [`../NOTICE.md`](../NOTICE.md) — upstream ShareX attribution and GPL-3.0 notice.
- [`../PRIVACY.md`](../PRIVACY.md) — local data and network access.
- [`../LICENSE.txt`](../LICENSE.txt) — GNU GPL v3.
- [`../tests/`](../tests/) — PowerShell UI verification harness.
