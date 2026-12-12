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
