# Native/Avalonia/Skia retention audit

Date: 2026-11-07/08
Scope: 3 stress cycles at 1920x1200. Each cycle is 10 region captures
(301x201 output) plus 3 image-editor open/close cycles, followed by a 10 s
settle. The earlier 2560x1440 numbers are kept in the other perf documents but
are not directly comparable.

## Verdict

The ~100-120 MB/cycle 10 s after-cycle memory growth is **GC high-water, not
a live managed leak**. The live managed heap is small and grows slowly:

| Point | Total heap | Live heap after a GC | Live objects |
|---|---:|---:|---:|
| One cycle, full dump + `dumpheap -live` | 117.98 MB | **23.29 MB** | 264,390 |
| One cycle, gcdump after GC (`gcroots/one-cycle.gcdump`) | - | **23.71 MB** | 273,635 |
| Three cycles, gcdump after GC (`editor-content-fix-3cycles.gcdump`) | - | **34.26 MB** | 389,561 |

A separate one-cycle gcdump after the copy/content fixes
(`editor-content-fix.gcdump`) measured 23.74 MB / 274,033 objects, consistent
with the 23.71 MB value.

The three-cycle after run's `final.gcdump` reported 293.30 MB (279.71 MiB) /
3,364,014 objects, but the gcdump **did not trigger a gen2 collection**: private
memory fell from 506.8 MB to 485.1 MB, while committed/gen2 stayed at
327.57/309.40 MB. That report counts uncollected garbage, **not live objects**.
The before run showed the same pattern: 293.34 MB (279.75 MiB) / 3,364,386
objects while gen2 stayed at 306.69 MB.

The real picture after three cycles is therefore:

1. **~300 MB of gen2 garbage** from short-lived Avalonia visual trees, styles,
   bindings and composition objects created by the capture/editor windows. The
   GC's gen2 budget lets this accumulate; a diagnostic GC reclaims it, leaving
   34.26 MB live after three cycles.
2. **~34 MB live managed heap** after three cycles, versus ~23 MB after one
   cycle. The extra ~10 MB is consistent with the main-window task list,
   thumbnails, history and caches, not with a per-cycle window leak.
3. **One bounded EditorWindow/EditorView retention**, not one per cycle. The
   `gcroot` path runs from a main-window GC handle through Avalonia's shared
   style/Transitions/NameScope objects to the editor's visual tree. The count is
   1 after both one and three cycles. `EditorWindow.OnClosed` now also clears
   `Content` after disposing the workspace, but that did not remove the single
   retained window; it remains a follow-up.
4. **No live RegionCaptureWindow or NotificationWindow.** A `dumpheap -live`
   on the one-cycle full dump found 0 live instances of either type, even
   though the raw heap contained 10 of each. They are garbage waiting for a
   gen2 collection.
5. **GPU/native memory plateaus (after run).** GPU shared memory goes from
   ~56 MB fresh to ~93 MB after the first cycle and then stays at ~93 MB. GPU
   dedicated is 0 on this 1920x1200 panel. Native proxy (private minus committed
   managed heap) is ~160 MB after cycle 1 and ~179 MB after cycles 2-3, so it
   does not grow with the managed heap.

No evidence supports a per-capture native/GPU leak or a ~100-120 MB/cycle live
managed-object leak.

## Why the live heap grows ~5 MB/cycle

The live heap grew from 23.3-23.7 MB after one cycle to 34.26 MB after three.
The stress run produced 30 captures and 9 editor sessions, so this is roughly
5 MB/cycle. The main-window task list, history rows, thumbnails and editor
caches are expected to grow with completed work; the retained window counts do
not grow. A task-list/thumbnail cap or history retention policy is the next
place to look if the live heap must stay flat over hundreds of cycles.

## Copy and lifetime fixes implemented

These remove redundant full-size buffers and release visual-only resources.
They reduce transient allocation and native high-water; they do not change the
dominant gen2 garbage total.

- `CaptureRegion`: transfer the captured full-screen bitmap to the region
  request instead of `canvas.Copy()` (saves ~9.2 MB at 1920x1200, ~14.7 MB at
  2560x1440).
- `RegionCaptureTasks`: same direct ownership.
- `CaptureRegion`: transfer `AvaloniaRegionCaptureResult.Image` directly to
  `TaskMetadata` instead of `result.Image.Copy()`.
- `EditorView.LoadImageFromViewModel` / `UpdateSourceImageFromViewModel`:
  transfer the owned `SKBitmap` to `EditorCore.UpdateSourceImage` instead of
  `skBitmap.Copy()`.
- `SkiaImageHelpers.IsImageTransparent`: scan Bgra8888/Rgba8888 alpha bytes in
  place instead of allocating a full-size `SkiaPixelBuffer` copy.
- `SkiaImageHelpers.SavePNG`: encode an opaque view of the existing pixels for
  the common Bgra/Rgba screenshot case instead of allocating a second
  full-size opaque bitmap; 24-bit PNG output is preserved.
- `EditorInputController`: dispose `_cachedSkBitmap` from
  `EditorView.DisposeWorkspace`.
- `AnnotationEffectVisualUpdater`: dispose the previous `ImageBrush.Source`
  before replacing it; workspace cleanup releases effect `Fill`/`Stroke`
  image-brush sources.
- `EditorView.CoreBridge.GetPixelColorFromRenderedCanvas`: dispose the
  `RenderTargetBitmap` with `using`.
- `MainViewModel.Dispose`: clear the static `Current` when it points at the
  disposed instance.
- `EditorWindow.OnClosed`: clear `Content` after disposing the workspace. This
  is a cleanup; it did not eliminate the single bounded editor retention.

### Final review fixes (edge paths)

- `SavePNG`: the opaque-view fast path is used only for straight-alpha
  (`Unpremul`) pixels or genuinely opaque premultiplied pixels. `Bit24` +
  `Premul` + translucent pixels fall back to the old unpremultiply/force-alpha
  path, so 24-bit output is not darkened.
- `EditorView`: if `UpdateSourceImage` raises a handler exception after
  assigning `SourceImage`, the `finally` no longer disposes the bitmap that the
  core owns.
- `CaptureRegion` / `RegionCaptureTasks`: dispose the full-screen/cursor
  bitmaps if the integration throws synchronously before the window takes
  ownership.
- `AnnotationEffectVisualUpdater`: create the replacement brush before
  disposing the old source; a conversion failure keeps the old fill.
- `EditorView.ReleaseAnnotationDisplayBitmaps`: dispose a shared Fill/Stroke
  source only once.

These are edge-path/correctness fixes; the normal capture/editor path and the
benchmark numbers are unchanged. The final build was re-tested: region smoke
PASS, after-capture 192/192 PASS, simplified UI PASS.

## GC policy experiments (not shipped)

The diagnosis points at GC policy, so two runtime settings were measured
(`artifacts/perf/round2/after-gc5/`, `artifacts/perf/round2/after-gc192/`):

- `System.GC.ConserveMemory=5`: no measurable reduction. Cycle-3 gen2 was
  314.58 MB versus 309.40 MB without it; cycle-3 private was 509.4 MB versus
  506.8 MB. Removed.
- `System.GC.HeapHardLimit=0xC000000` (192 MB): the process hit an unhandled
  `System.OutOfMemoryException` in `AnnotationToolbar.axaml` (line 159) during
  the second editor cycle. Removed. A safe hard limit would need to be at least
  256 MB and still needs a large-image test before shipping.

Do not force `GC.Collect`, call `EmptyWorkingSet`/`SetProcessWorkingSetSize`,
reduce capture/editor resolution, or disable GPU rendering.

## Evidence

- `artifacts/perf/round2/` - controlled 3-cycle before/after runs at 1920x1200,
  plus the gc5/gc192 GC-policy experiments.
- `artifacts/perf/native-profile/gcroots/one-cycle.dmp` - full one-cycle dump
  (117.98 MB total heap, 1,304,258 objects).
- `artifacts/perf/native-profile/gcroots/live-stat-editor-root.txt` -
  `dumpheap -live` (22.22 MiB / 23.29 MB live, 264,390 objects) and the
  `gcroot` chains.
- `artifacts/perf/native-profile/gcroots/one-cycle.gcdump` - one-cycle gcdump
  after GC (23.71 MB live, 273,635 objects).
- `artifacts/perf/native-profile/editor-content-fix.gcdump` - one-cycle gcdump
  after the copy/content fixes (23.74 MB live, 274,033 objects).
- `artifacts/perf/native-profile/editor-content-fix-3cycles.gcdump` - three-cycle
  gcdump after a GC (34.26 MB live, 389,561 objects).
- `artifacts/perf/native-profile/summary.md` - earlier native/GPU audit.
- `artifacts/perf/native-profile/wpr-attempt.txt` - WPR requires elevation.
- `Stohs/bin/Release/win-x64/Stohs/Logs/Stohs-Log-2026-11.txt` - unhandled OOM
  stack at `AnnotationToolbar.axaml:159` in the gc192 run.
