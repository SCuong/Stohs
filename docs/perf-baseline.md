# Stohs performance baseline

Date: 2026-11-07
Environment: Windows 11 Home 10.0.26300, Intel Core 5 210H (8C/12T),
16 GB RAM, 1920x1200 at 125%, Balanced power plan. Stohs and ShareX were
measured in the same interactive session with OpenCode, Chrome, Explorer and
Task Manager running.

## Method

- `Get-Process` for Working Set, Private Bytes, CPU, threads and handles.
- `dotnet-counters collect` (`System.Runtime`) for GC heap, committed heap,
  gen collections, timers, thread-pool and assembly count.
- `dotnet-trace collect --profile cpu-sampling` for 20 s idle and a
  capture/editor session; `dotnet-trace report topN`.
- `dotnet-gcdump collect` at idle and 10 s after editor close;
  `dotnet-gcdump report`.
- Clipboard/capture tests used a deterministic 300x200 region; editor used a
  1920x1200 PNG.

## Startup and idle

| Phase | Startup | Working Set | Private | CPU idle | Threads | Handles | Modules | Assemblies | Timers | Heap commit | Gen2 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Stohs long-running idle (PID 6100, ~75.7 min, prior activity) | — | 560.7 MB | 361.6 MB | 0.026% of 12 cores | 31 | 1510 | n/a | 118 | 3 | 81.3 MB | 55.4 MB |
| Stohs fresh at 60 s | 1214 ms | 208.6 MB | 125.6 MB | — | 34 | 863 | 197 | 97 | 4 | 16.6 MB | 2.1 MB |
| Stohs idle after 60 s | — | 200.0 MB | 127.5 MB | 0.013% | 33 | 820 | 197 | 97 | 3 | 23.65 MB | 9.16 MB |
| ShareX 22.2 at 60 s | 1207 ms | 228.2 MB | 143.8 MB | — | 37 | 905 | 192 | 92 | 4 | 22.6 MB | 8.6 MB |
| ShareX 22.2 idle after 60 s | — | 227.7 MB | 141.3 MB | 0.009% | 33 | 906 | 192 | 92 | 3 | 22.6 MB | 8.6 MB |

Stohs startup repeats: 1190 ms and 1162 ms. The first-ever ShareX run with the
Welcome screen open (18758 ms) was excluded.

## Capture and editor

| Phase | Working Set | Private | CPU total | Handles | Heap commit | Gen2 |
|---|---:|---:|---:|---:|---:|---:|
| Capture before | 221.4 MB | 138.0 MB | 1.844 s | 863 | 16.68 MB | 2.14 MB |
| Capture immediately after overlay closed | 325.7 MB | 233.1 MB | 3.578 s | 966 | 23.43 MB | 14.74 MB |
| Capture 10 s after | 284.1 MB | 183.1 MB | 5.359 s | 1086 | 29.30 MB | 14.74 MB |
| Editor before | 300.7 MB | 199.0 MB | 7.297 s | 1071 | 35.47 MB | 18.78 MB |
| Editor open | 414.2 MB | 311.2 MB | 7.875 s | 1101 | 37.39 MB | 29.96 MB |
| Editor 10 s after close | 308.6 MB | 205.0 MB | 7.938 s | 1090 | 37.39 MB | 29.96 MB |

The editor runs in the same Stohs process. A 300x200 drag produced a 301x201
PNG. A clean no-instrumentation capture used +1.562 s CPU during and +1.765 s
after 10 s, 1.62 s wall; WS fell from +87 MB peak to +14 MB at 10 s.

## Profile findings

- CPU traces are wait-dominated. Idle: `WaitOneNoCheck` 49.96%,
  `IOCompletionPoller` 16.66%, `Win32Dispatcher.RunLoop` 16.66%.
  Capture/editor: `LowLevelLifoSemaphore` 47.84%, `WaitOneNoCheck` 27.11%,
  `Win32Dispatcher.RunLoop` 8.97%; Skia flush 0.09%, `DrawImage` 0.04%.
  No sustained managed CPU hotspot.
- GC pauses are small: 0.044 s during capture, 0.046 s during editor, one
  gen2 GC 0.014 s at fresh idle, none in long-running idle.
- Idle heap dump: 10.0 MiB, 127,015 objects. Top: `Byte[]` 1.09 MB/2,603;
  `RuntimeMethodInfo` 0.39 MB/3,922; `String` 0.38 MB/15,801;
  `DynamicResourceExpression` 0.35 MB/2,682; `StyleInstance` 0.27 MB/2,527.
- 10 s after editor close: 19.2 MiB, 233,888 objects. Additional top types
  include `ServerCompositionDrawListVisual`, `Entry<IClassesChangedListener>[]`,
  `ValueStore`, `CompositionDrawListVisual`, `ReadbackData`.
- Stohs fresh: 97 managed assemblies, 4 timers settling to 3, 197 native modules.
  ShareX: 92 assemblies, 3 timers, 192 native modules. After capture: 103
  assemblies. After capture + editor: 227 native modules (+30).
- Long-running Stohs had 118 assemblies and 81.3 MB committed heap versus 97/23.65
  fresh: accumulated state, not proof of a leak.

## Interpretation

- Idle CPU is already near zero (0.013–0.026% of 12 cores) on both apps.
- Fresh Stohs is lighter than ShareX 22.2 by ~19.6 MB WS and ~18.2 MB private.
- The user's ~400 MB / 3.4% observation matches a long-running session with prior
  capture/editor activity, not fresh idle. The optimization target is retention
  after capture/editor and task/thumbnail accumulation.
- A 4K bitmap is ~31.6 MiB; a 1080p bitmap is ~7.9 MiB. Removing one full-image
  copy per capture removes that transient native memory and UI-thread copy time.

## Artifacts

`artifacts/perf/baseline/` contains the raw CSVs, startup samples, trace topN
reports, gcdump reports, editor fixture and config backups. Key files:
`summary.md`, `03-stohs-idle-after60-30s.csv`, `04-stohs-capture-samples.csv`,
`05-stohs-editor-samples.csv`, `06-sharex-idle-after60-30s.csv`,
`07-stohs-idle-20s-topN.txt`, `07-stohs-capture-editor-30s-topN.txt`,
`07-stohs-idle-gcdump-toptypes.txt`, `07-stohs-after-editor-gcdump-toptypes.txt`.
