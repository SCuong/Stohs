# Stohs performance

These measurements were recorded on November 7–8, 2026, on Windows 11 with a
Core 5 210H and 16 GB of RAM. Build configuration was Release x64. Changes
landed in `6a820ad` (startup and idle), `86ce7b3` (capture and editor lifetime),
`13d68e7` (toast reuse), and `804cdd4` (region window and editor view reuse).

## Startup and idle

| Metric | Original (1920×1200) | After startup changes (2560×1440) |
| --- | ---: | ---: |
| Startup log time | 1214 ms | 1099 ms |
| Working set at 60 s | 208.6 MB | 157.9 MB |
| Private bytes at 60 s | 125.6 MB | 133.4 MB |
| Idle working set | 200.0 MB | 159.0 MB |
| Idle private bytes | 127.5 MB | 134.2 MB |
| Idle committed managed heap | 23.65 MB | 16.8 MB |
| Idle gen2 | 9.16 MB | 2.13 MB |
| Idle assemblies | 97 | 85 |
| Idle timers | 4 | 2 |

Idle CPU measured 0.013–0.043% of 12 logical cores, with concurrent build
activity affecting the later run. Capture and editor memory measurements
require matching resolutions. The ShareX 22.2 comparison at 1920×1200 measured
1207 ms startup, 227.7 MB idle working set and 141.3 MB idle private bytes.

Startup now defers editor initialization, uploader configuration, SQLite
history, the automatic update check and registry/backup maintenance. It loads
icons per module. Idle and task lifecycle changes include bounded thumbnail
decodes, disposal of discarded editor workspaces and undo state, coalesced
progress updates, pointer-based toast hover and buffered logging.

## Capture and editor memory

For the controlled comparisons, the display was 1920×1200 at 125%. Each of
three cycles performed ten 301×201 saves and three editor open/close sequences,
followed by a 10 s settle. Paired runs used the same script, settings and
window position. Use process working set and private bytes alongside
`dotnet-counters` System.Runtime data. For live heap counts, use
`dotnet-dump` with `dumpheap -live`, or confirm gen2 collection when
interpreting a `dotnet-gcdump`. CPU sampling used `dotnet-trace`.

| 10 s after cycle 3 | Working set | Private bytes | Committed managed heap | Gen2 |
| --- | ---: | ---: | ---: | ---: |
| Before bitmap and lifetime fixes | 634.8 MB | 519.0 MB | 323.74 MB | 306.69 MB |
| After bitmap and lifetime fixes | 622.9 MB | 506.8 MB | 327.57 MB | 309.40 MB |

The buffer fixes save transient copies (about 9.2 MB per 1920×1200 bitmap)
while preserving bitmap ownership and 24-bit PNG behavior for translucent
premultiplied input. Released resources include cached editor bitmaps,
annotation effect brushes and canvas render targets. The cycle-3 difference
above was within observed run-to-run variation.

Live heap was 23.29 MB and 264,390 objects after one cycle and 34.26 MB and
389,561 objects after three cycles. The roughly 300 MB of gen2 at the 10 s
sample included uncollected Avalonia visual trees. The one-cycle live dump
showed zero region windows and zero notification windows. One editor window
and view remained rooted through shared Avalonia styles, Transitions and
NameScope after both one and three cycles. GPU shared memory plateaued near
93 MB after the first cycle in the post-fix run. Handle counts rose from 834
to 1149 in that run and warrant separate measurement under prolonged use.

`System.GC.ConserveMemory=5` produced no improvement. A 192 MB hard heap limit
caused an `OutOfMemoryException` while loading `AnnotationToolbar.axaml` in the
second editor cycle. Both settings were removed.

## Window reuse

Toast dismissal clears the payload, hides the window and closes it after five
idle seconds. In the 30-toast run this produced three windows and 30 dismissals.
Cycle-3 working set changed from 622.9 to 613.6 MB, private bytes from 506.8 to
490.3 MB and gen2 from 309.40 to 303.76 MB.

Region capture keeps one hidden window and editor view with a new view model
and screenshot on each capture. It resets selection, tools, annotations, UIA
and timers, closes after 60 idle seconds, and discards the cached window when
screen bounds or scaling differ. Set `STOHS_REGION_WINDOW_REUSE=0` to compare
against a new window per capture on the same binary.

| 10 s after cycle | Reuse off WS | Reuse on WS | Reuse off private | Reuse on private | Reuse off gen2 | Reuse on gen2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 403.0 MB | 403.3 MB | 281.3 MB | 283.2 MB | 108.47 MB | 52.55 MB |
| 2 | 501.7 MB | 435.9 MB | 378.9 MB | 313.6 MB | 198.60 MB | 83.52 MB |
| 3 | 611.4 MB | 472.0 MB | 486.8 MB | 347.8 MB | 306.94 MB | 112.12 MB |

Warm overlay opening was 40–50 ms faster. The run logged one region window
creation and 29 reuses for 30 captures. The separate annotation regression
found 1,613 strong-red pixels in the annotated 301×201 capture and zero in the
next capture. Escape, a second position and the 60 s idle trim passed. The
original benchmark predates the annotation tool reset correction. The
historical regression run after the correction passed region capture,
active-monitor mode, simplified UI and 192/192 after-capture checks.

The additional run at `804cdd4` contains the first ten captures and three
editor cycles with reuse enabled. Its console ends when the three settle
intervals were combined into a single 1,060,120-second sleep. It has no matched
reuse-off run or 100-capture result. Multi-monitor/DPI transitions and
multi-region reuse still require a suitable test environment. The standalone
editor window is still created on demand.

## Evidence

- Controlled lifetime-fix samples [before](evidence/round2-before.csv) and [after](evidence/round2-after.csv)
- [Toast reuse samples](evidence/toast-reuse.csv)
- Region reuse samples [off](evidence/region-reuse-off.csv) and [on](evidence/region-reuse-on.csv), with per-capture latency [off](evidence/region-reuse-off-latency.csv) and [on](evidence/region-reuse-on-latency.csv)
- [Partial verification at 804cdd4](evidence/head-804cdd4-partial.csv)
- [Reproducible regression scripts](../../tests/README.md)
