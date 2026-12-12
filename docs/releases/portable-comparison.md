# Portable releases on Windows

How much space does each download need, and what happens when you reopen the app?
We ran [Stohs 0.1.0](https://github.com/SCuong/Stohs/releases/tag/v0.1.0)
and [ShareX 22.5.0](https://github.com/ShareX/ShareX/releases/tag/v22.5.0)
on the same disposable Windows runner. The two x64 packages include different
features and dependencies. These figures describe the published ZIPs only.

| Metric | Stohs | ShareX |
| --- | ---: | ---: |
| ZIP, bytes | 4,533,115 | 232,582,994 |
| Extracted files, bytes | 9,199,744 | 541,772,399 |
| Main window detected, ms | 54 (47–59) | 1,928.5 (1,917–1,960) |
| Private memory, MiB | 23.29 (22.75–24.09) | 102.35 (101.56–103.55) |
| Working set, MiB | 46.96 (46.67–47.15) | 198.265 (197.97–198.58) |

Launch and memory rows show the median and range of six runs. A window can
appear while the app is still initializing. We did not time the first usable
hotkey, capture, recording or editing. Memory covers the main process alone,
five seconds after window detection. A single VM cannot predict performance
across PCs.

## Repeat the measurement

Run [Compare portable releases](https://github.com/SCuong/Stohs/actions/workflows/compare-portable.yml)
from GitHub Actions on a hosted Windows runner.
The [script](../../rust/scripts/compare-portable.ps1) verifies both SHA-256
hashes and uses fresh portable profiles. It sets ShareX's ShowStartScreen and
ShowIconPackPrompt to false, matching dismissal of its welcome screen.

Each app opens once before sampling. Each subsequent launch starts a new
process with the same profile and a warm file cache. The timer starts before
Start-Process. The script polls at roughly 10 ms intervals for a main window
whose title starts with the app name. It checks that the same window still
responds five seconds later and requests a clean exit before the next launch.

## Recorded samples

[12 December 2026 run](https://github.com/SCuong/Stohs/actions/runs/48993597718/job/150693521000)
on windows-latest, image 20261207.335.1, four logical processors.
Each cell lists milliseconds to window / private MiB / working set MiB.

| Round | First launch | Stohs | ShareX |
| --- | --- | ---: | ---: |
| 1 | ShareX | 47 / 24.09 / 47.15 | 1960 / 103.41 / 198.21 |
| 2 | Stohs | 57 / 23.92 / 47.10 | 1917 / 101.56 / 198.07 |
| 3 | ShareX | 53 / 22.78 / 46.67 | 1933 / 102.46 / 197.97 |
| 4 | Stohs | 54 / 22.75 / 46.76 | 1928 / 102.19 / 198.58 |
| 5 | ShareX | 54 / 22.75 / 46.82 | 1918 / 103.55 / 198.32 |
| 6 | Stohs | 59 / 23.80 / 47.10 | 1929 / 102.24 / 198.53 |

## Region capture on a development build

How soon can you paste after releasing the mouse? On the
[Windows runner](https://github.com/SCuong/Stohs/actions/runs/49001268332/job/150718335842),
the first capture took 85 ms to reach the clipboard. The next two took
18 and 26 ms. All three produced a 301 × 201 image.

| Capture | Region command to visible overlay | Mouse release to readable image |
| --- | ---: | ---: |
| First | 161 ms | 85 ms |
| Second | 118 ms | 18 ms |
| Third | 103 ms | 26 ms |

The [test harness](https://github.com/SCuong/Stohs/blob/f7310c3beafedc4d6cc93432c333b1d521f46332/rust/scripts/windows-bench-and-smoke.ps1#L585-L668)
starts a region command with Stohs already running. After the simulated
drag, it checks for a changed clipboard and reads the image dimensions,
waiting 10 ms between attempts. The two timers exclude the drag itself.
The second includes the time to read the clipboard. Neither measures
how long another app takes to display the paste.

These three samples cover one VM and one image size. The same job built a
3,803,266-byte portable ZIP from [f7310c3](https://github.com/SCuong/Stohs/commit/f7310c3beafedc4d6cc93432c333b1d521f46332).
The downloads above still refer to the published 0.1.0 release.
