# Window reuse results: Option B and Option A2

Date: 2026-11-08
Environment: 1920x1200, Release x64, 3 cycles x (10 region captures +
3 editor open/close), 10 s settle after each cycle. The same benchmark script,
config and main-window position (`388, 165`) were used for every pair below.

## Option B: reuse one NotificationWindow

Implementation: `NotificationWindow.Dismiss()` hides the toast and releases
its per-toast config/preview/buttons instead of calling `Close()`. A 5 s idle
timer performs a real close when no new toast arrives, so the hidden window and
its compositor surface do not stay resident forever. `CloseActiveWindowAsync`
uses `Dismiss()`.

Before: copy/lifetime-fix build with one window per toast
(`artifacts/perf/round2/after`). After: Option B
(`artifacts/perf/window-reuse/option-b2`).

| 10 s after cycle | Before WS | After WS | Before private | After private | Before committed | After committed | Before gen2 | After gen2 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Fresh idle 60 s | 200.6 | 194.9 | 126.6 | 122.4 | 16.74 | 16.74 | 2.17 | 2.14 |
| 1 | 397.7 | 403.5 | 284.9 | 283.9 | 124.90 | 122.68 | 106.20 | 111.52 |
| 2 | 517.5 | 499.9 | 403.5 | 376.4 | 223.73 | 224.25 | 204.65 | 204.68 |
| 3 | 622.9 | 613.6 | 506.8 | 490.3 | 327.57 | 315.58 | 309.40 | 303.76 |

Cycle-3 deltas: WS **-9.3 MB**, WS-private **-17.8 MB**, private **-16.5 MB**,
committed **-12.0 MB**, gen2 **-5.6 MB**. Cycle 1 is mixed/noisy; cycle 2 and
cycle 3 improve in WS/private, and cycle 3 improves in all five metrics.

Toast evidence: 3 cycles / 30 toasts created **3** NotificationWindows (one
per cycle, because the 5 s idle close runs between cycles), with 30
`dismissed for reuse` events and 3 `idle close` events. No exceptions. The
window count returns to 8 at each 10 s sample, so the idle trim removes the
hidden surface before the measurement.

## Option A2: reuse one RegionCaptureWindow + EditorView

Implementation: `RegionCaptureIntegration` keeps one idle hidden
`RegionCaptureWindow`. Each capture creates a new `MainViewModel`, reattaches
it to the existing `EditorView`, loads the new screenshot, and resets the
selection/annotation/toolbar/UIA/timer state. The old create-per-capture path
remains as the fallback and can be forced with
`STOHS_REGION_WINDOW_REUSE=0`. Reuse is gated on the same screen bounds and
render scaling; a DPI/monitor change discards the idle window. A 60 s idle
timer closes the hidden window and releases its visual tree/compositor surface;
the 10 s benchmark samples below therefore still include the hidden window.

The before/after below use the **same binary**: `STOHS_REGION_WINDOW_REUSE=0`
versus `1`.

| 10 s after cycle | Reuse off WS | Reuse on WS | Off private | On private | Off committed | On committed | Off gen2 | On gen2 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Fresh idle 60 s | 200.1 | 200.4 | 127.2 | 127.3 | 16.87 | 16.74 | 2.14 | 2.14 |
| 1 | 403.0 | 403.3 | 281.3 | 283.2 | 126.68 | 72.12 | 108.47 | 52.55 |
| 2 | 501.7 | 435.9 | 378.9 | 313.6 | 215.33 | 95.49 | 198.60 | 83.52 |
| 3 | 611.4 | 472.0 | 486.8 | 347.8 | 323.64 | 131.74 | 306.94 | 112.12 |

Cycle-3 deltas: WS **-139.4 MB (-22.8%)**, WS-private **-137.3 MB**, private
**-139.0 MB (-28.6%)**, committed **-191.9 MB (-59.3%)**, gen2 **-194.8 MB
(-63.5%)**. The cycle-2 deltas are also large (WS -65.8 MB, private -65.3 MB,
committed -119.8 MB, gen2 -115.1 MB).

### Capture open latency

Measured from the `-RectangleRegion` trigger to the overlay being found, then
to the saved PNG (`captures.csv`):

| Cycle | Off avg overlay | On avg overlay | Off avg total | On avg total |
|---|---:|---:|---:|---:|
| 1 | 447.7 ms | 423.5 ms | 1841.3 ms | 1824.7 ms |
| 2 | 369.8 ms | 330.3 ms | 1750.8 ms | 1718.2 ms |
| 3 | 380.9 ms | 331.1 ms | 1770.6 ms | 1728.6 ms |

The warm overlay is about **40-50 ms faster** (11-13%) after the first cold
capture; the total capture time is about 25-40 ms faster.

### Reuse evidence

The A2-on benchmark log shows **1** `RegionCaptureWindow created`, **29**
`RegionCaptureWindow reused`, **0** discarded and **0** exceptions for the 30
captures. The hidden window is counted as one extra window at the 10 s samples
(9 vs 8) and its GPU shared memory is ~35 MB higher, but the net WS/private is
still ~139 MB lower because nine capture visual trees per cycle are no longer
allocated as garbage.

## Correctness

- `tests/region-capture-smoke.ps1`: **PASS** on the final A2 build - control
  click, hover/marching-ants/magnifier, 300x200 drag, Escape cancel.
- `tests/after-capture-copy-regression.ps1`: **192/192 PASS**, 0 FAIL, 0 WARN
  on the final A2 build.
- `tests/simplified-ui-smoke.ps1`: **PASS** on the final A2 build (clean
  Copy+Save config, test-only hotkey/control-detection settings).
- `tests/region-capture-reuse-smoke.ps1`: **PASS** - the annotated capture is
  301x201 with 1,613 strongly-red annotation pixels; the next capture of the
  same area is 301x201 with 0 red pixels (reference 0), so the annotation did
  not leak. Escape-then-capture and a second position also pass. The 60 s idle
  trim closes the hidden window, and the next capture creates a fresh one
  (`created=2`, `reused=5`, `discarded=0` in the test batch).
- The reuse test found one real state-drift bug: the new `MainViewModel`
  initially remembered the previous annotation tool, so the second selection
  drag was swallowed by the editor canvas. Each capture now sets
  `viewModel.ActiveTool = EditorTool.Select` and calls `ActivateRegionTool()`
  after loading the screenshot.
- `tests/region-capture-smoke.ps1` with
  `RegionCaptureOptions.ActiveMonitorMode=true`: **PASS** (control click,
  hover/ants/magnifier, 300x200, Escape), covering the per-capture cursor-lock
  scope.
- No `Exception`, `Unhandled`, or `OutOfMemory` entries in the A2 benchmark log.

Not exercised in this single-monitor environment: multi-region selection and a
real DPI/monitor transition. The reset clears `_regions` and the overlay
regions, and `CanReuseFor` discards the idle window when screen bounds or
render scaling differ; a multi-monitor machine should still run the reuse
smoke before shipping.

The A2 benchmark was captured before the annotation-reuse state-reset fix
(`ActiveTool = Select` plus `ActivateRegionTool()` at the start of every
capture). That fix affects annotation/tool state only; the final build was
re-run through the full regression above.

## Decision

Keep both optimizations:

- Option B is a low-risk toast-reuse win with a 5 s idle trim; it improves
  cycle-3 WS/private and removes nine toast visual trees per cycle.
- Option A2 is the large win: cycle-3 gen2 drops from ~307 MB to ~112 MB and
  private memory from ~487 MB to ~348 MB, with warm capture open ~40-50 ms
  faster. The old path remains available through
  `STOHS_REGION_WINDOW_REUSE=0`.

Not done: Option C (warm EditorWindow), multi-monitor/DPI transition was not
exercised because the second monitor is disconnected; the reuse gate is
implemented and will discard the window when bounds/scaling differ.
