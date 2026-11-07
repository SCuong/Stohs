# Region capture hover/selection: ShareX v21 vs current Stohs

## Scope and snapshot

This is a read-only comparison of the region-capture hover and click-to-select mechanism in:

- **v21:** `V:\repos\ShareX-v21` (ShareX 21.0.0, WinForms UI).
- **current:** `V:\repos\Stohs` (Stohs, Avalonia UI, forked from ShareX 22.2.0).

The current tree contains uncommitted work for this feature:

```text
 M Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs
 M Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj
?? Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs
```

Line numbers below are from the working tree at analysis time. The file was still being edited while this document was written, so method names and nearby code are the durable references; re-check line numbers before applying patches.

No build or runtime test was performed for this document. Statements about compile/runtime behavior are static analysis.

> **Post-analysis resolution (final implementation):** the high-priority
> discrepancies in section 10 were addressed before merge:
> - the native client-area candidate is preserved as the UIA fallback;
> - a fast click runs a press-time UIA query and the release waits up to 300 ms
>   for it, so a quick click still selects the component;
> - title-bar/non-client hover keeps the whole-window outline;
> - stale results are blocked by `hoverBlocked` and the CTS disposal race is
>   fixed.
>
> Native child HWNDs are intentionally not UIA-refined: selecting the native
> child content rectangle matches v21 for Chromium/Electron/WebView2. See
> [`region-capture-verification.md`](region-capture-verification.md) for the
> final behavior and test evidence.
>
> **Rendering follow-up:** the final implementation also restores v21's black
> solid + white 5/5 animated border, the 200 ms linear hover morph, the
> light-blue magnifier crosshair and the `X/Y/W/H` hover label. The per-pointer
> UIA query was replaced by a per-window control-list cache. See
> [`region-capture-v21-rendering.md`](region-capture-v21-rendering.md) and
> [`region-capture-uia-cache-review.md`](region-capture-uia-cache-review.md).

---

## 1. How ShareX v21 works

### 1.1 When the window/control list is built

`RegionCaptureForm.Prepare` runs from the form constructor. It configures the shape manager and starts one background enumeration:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs:310-333
ShapeManager = new ShapeManager(this);
ShapeManager.WindowCaptureMode = !IsEditorMode && Options.DetectWindows;   // 313
ShapeManager.IncludeControls = Options.DetectControls;                     // 314

if (Mode == RegionCaptureMode.OneClick || ShapeManager.WindowCaptureMode)  // 319
{
    IntPtr handle = Handle;                                               // 321

    Task.Run(() =>
    {
        WindowsRectangleList wla = new WindowsRectangleList();
        wla.IgnoreHandleList.Add(handle);                                  // 326
        wla.IncludeChildWindows = ShapeManager.IncludeControls;            // 327
        wla.Timeout = 5000;                                                // 328

        ShapeManager.Windows = wla.GetWindowInfoList();                    // 330
    });
}
```

Key properties are on `ShapeManager`:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:263-266
public InputManager InputManager { get; private set; } = new InputManager();
public List<SimpleWindowInfo> Windows { get; set; }
public bool WindowCaptureMode { get; set; }
public bool IncludeControls { get; set; }
```

So the list is built **once per capture**, asynchronously, immediately after the fullscreen overlay form is constructed. `Windows` is `null` until the task finishes; `FindSelectedWindow` therefore returns `null` and there is no window hover during that short startup window. This is the same timing model the Avalonia window uses.

### 1.2 What the list contains and in what order

`WindowsRectangleList.GetWindowInfoList` enumerates top-level windows with `EnumWindows` and recursively enumerates child HWNDs:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Helpers/WindowsRectangleList.cs:49-101
windows = new List<SimpleWindowInfo>();
parentHandles = new HashSet<IntPtr>();

if (Timeout > 0)
{
    cts = new CancellationTokenSource();
    cts.CancelAfter(Timeout);                                             // 59
}

NativeMethods.EnumWindows(EvalWindow, IntPtr.Zero);                       // 67

// Post-filter: a non-window (control/client) rectangle is dropped if an
// earlier, higher-z-order rectangle already contains it.
foreach (SimpleWindowInfo window in windows)
{
    bool rectVisible = true;

    if (!window.IsWindow)
    {
        foreach (SimpleWindowInfo window2 in result)
        {
            if (window2.Rectangle.Contains(window.Rectangle))
            {
                rectVisible = false;
                break;
            }
        }
    }

    if (rectVisible)
    {
        result.Add(window);
    }
}
```

`CheckHandle` does the per-window work:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Helpers/WindowsRectangleList.cs:104-196
if (IgnoreHandleList.Contains(handle)) return true;                       // 111
WindowInfo windowInfo = new WindowInfo(handle);
if (!windowInfo.IsVisible) return true;                                   // 118-121

bool isWindow = clipRect == null;                                         // 123

if (isWindow)
{
    if (windowInfo.IsCloaked) return true;                                // 127-130
    // ignore class names (e.g. NVIDIA overlay)                            // 132-138
    // skip WS_EX_TOOLWINDOW / WS_EX_NOACTIVATE top-level windows          // 140-150
}

SimpleWindowInfo simpleWindowInfo = new SimpleWindowInfo(handle);

if (isWindow)
{
    simpleWindowInfo.IsWindow = true;
    simpleWindowInfo.Rectangle = CaptureHelpers.GetWindowRectangle(handle); // 157-158
}
else
{
    Rectangle rect = NativeMethods.GetWindowRect(handle);
    simpleWindowInfo.Rectangle = Rectangle.Intersect(rect, clipRect.Value); // 162-163
}

if (!simpleWindowInfo.Rectangle.IsValid()) return true;                    // 166-169

if (IncludeChildWindows && !parentHandles.Contains(handle))                // 171
{
    parentHandles.Add(handle);
    NativeMethods.EnumChildWindows(handle, EvalControl, IntPtr.Zero);      // 180
}

if (isWindow)
{
    Rectangle clientRect = NativeMethods.GetClientRect(handle);            // 185
    if (clientRect.IsValid() && clientRect != simpleWindowInfo.Rectangle)
    {
        windows.Add(new SimpleWindowInfo(handle, clientRect));             // 189
    }
}

windows.Add(simpleWindowInfo);                                            // 193
```

Important consequences of that code:

1. **Top-level order is z-order.** `EnumWindows` enumerates top-level windows from top to bottom.
2. **Within a top-level window, children are added before the parent.** `CheckHandle` recurses into children first (171-181), then adds the client-area entry (183-191), then the full-window entry (193). A child itself recurses into its children before adding itself, so the list is effectively **deepest descendant first, then ancestors, then client area, then full window**.
3. **`IsWindow = true` only for top-level entries.** Child controls and the client-area entry have `IsWindow = false`.
4. **Client-area entry is separate from the full window.** It exists only when `GetClientRect` differs from the window rect (185-190). It excludes the title bar and non-client border.
5. **Covered controls are filtered.** The post-filter (77-101) removes a child/client rectangle if an earlier higher-z-order rectangle contains it, so a hidden control under another window does not win the hover.
6. **`DetectControls` controls only child enumeration.** `IncludeChildWindows` is set from `Options.DetectControls`; with `DetectControls = false`, the list still has top-level windows and client-area entries.

`NativeMethods.GetClientRect` converts the Win32 client rect to **screen coordinates** via `ClientToScreen`:

```csharp
// ShareX-v21/ShareX.HelpersLib/Native/NativeMethods_Helpers.cs:274-280
public static Rectangle GetClientRect(IntPtr handle)
{
    GetClientRect(handle, out RECT rect);
    Point position = rect.Location;
    ClientToScreen(handle, ref position);
    return new Rectangle(position, rect.Size);
}
```

So every rectangle in `Windows` is in physical screen coordinates.

### 1.3 How the hovered item is found

`ShapeManager.Update` is called from the form's paint/update loop, roughly at the configured FPS limit:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:927-944
public void Update()
{
    BaseShape shape = CurrentShape;
    if (shape != null) shape.OnUpdate();

    UpdateCurrentHoverShape();   // 936
    UpdateNodes();
    // ...
}
```

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs:840-865
private new void Update()
{
    // ...
    UpdateCoordinates();          // InputManager.Update(this) at 837
    // ...
    ShapeManager.Update();        // 864
}
```

The actual hover check:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:1298-1359
private void UpdateCurrentHoverShape()
{
    CurrentHoverShape = CheckHover();
}

private BaseShape CheckHover()
{
    if (!IsCursorOnObject && !IsCreating && !IsMoving && !IsResizing)      // 1305
    {
        BaseShape shape = GetIntersectShape();

        if (shape != null && shape.IsValidShape)                           // 1309
        {
            return shape;
        }
        else
        {
            switch (CurrentTool)
            {
                // non-region tools never show a window hover               // 1315-1331
                case ShapeType.RegionFreehand:
                // ...
                    return null;
            }

            if (Options.IsFixedSize && IsCurrentShapeTypeRegion)           // 1333
            {
                // fixed-size rectangle centered on the cursor
            }
            else
            {
                SimpleWindowInfo window = FindSelectedWindow();            // 1344

                if (window != null && !window.Rectangle.IsEmpty)
                {
                    Rectangle hoverArea = Form.RectangleToClient(window.Rectangle); // 1348

                    BaseShape rectangleRegionShape = CreateShape(ShapeType.RegionRectangle);
                    rectangleRegionShape.Rectangle =
                        Rectangle.Intersect(Form.ClientArea, hoverArea);   // 1351
                    return rectangleRegionShape;
                }
            }
        }
    }

    return null;
}
```

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:1361-1369
public SimpleWindowInfo FindSelectedWindow()
{
    if (Windows != null)
    {
        return Windows.FirstOrDefault(x => x.Rectangle.Contains(InputManager.MousePosition));
    }

    return null;
}
```

`InputManager.MousePosition` is the **screen** cursor position:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Helpers/InputManager.cs:33
public Point MousePosition => mouseState.Position;

// ShareX-v21/ShareX.ScreenCaptureLib/Helpers/MouseState.cs:38-51
Buttons = Control.MouseButtons;
Position = Control.MousePosition;   // screen coordinates
```

Because `Windows` is ordered as described above, `FirstOrDefault` gives exactly this priority:

| Priority | Candidate | Notes |
| --- | --- | --- |
| 1 | Deepest native child HWND under the cursor | WinForms/Win32 controls; added before parent |
| 2 | Client-area entry of the top-level window | Excludes title bar/border; only if point is in client area |
| 3 | Full top-level window entry | Includes title bar/frame; catches title-bar hover |

Z-order dominates across windows: all entries of the topmost window appear before entries of windows below it, so a lower window cannot win while the cursor is inside the topmost window's full rectangle.

`FindSelectedWindowInfo` deliberately returns only top-level window metadata:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:1371-1384
public WindowInfo FindSelectedWindowInfo(Point position)
{
    if (Windows != null)
    {
        SimpleWindowInfo windowInfo = Windows.FirstOrDefault(x => x.IsWindow && x.Rectangle.Contains(position));

        if (windowInfo != null)
        {
            return windowInfo.WindowInfo;
        }
    }

    return null;
}
```

So the captured pixels may be a child control or client area, but the task's `WindowInfo` (window title, process, filename metadata) comes from the owning top-level window.

### 1.4 How hover is drawn

Hover is drawn as an animated dashed rectangle, separately from the selected region:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs:978-1015
if (ShapeManager.IsCurrentHoverShapeValid)
{
    if (Options.EnableAnimations)
    {
        if (!ShapeManager.PreviousHoverRectangle.IsEmpty &&
            ShapeManager.CurrentHoverShape.Rectangle != ShapeManager.PreviousHoverRectangle)
        {
            // animate from previous hover rect to current hover rect     // 983-996
        }

        regionAnimation.Update();
    }

    using (GraphicsPath hoverDrawPath = new GraphicsPath { FillMode = FillMode.Winding })
    {
        if (Options.EnableAnimations && regionAnimation.IsActive &&
            regionAnimation.CurrentRectangle.Width > 2 && regionAnimation.CurrentRectangle.Height > 2)
        {
            ShapeManager.CurrentHoverShape.OnShapePathRequested(
                hoverDrawPath, regionAnimation.CurrentRectangle.SizeOffset(-1)); // 1005
        }
        else
        {
            ShapeManager.CurrentHoverShape.AddShapePath(hoverDrawPath, -1);      // 1009
        }

        g.DrawPath(borderPen, hoverDrawPath);        // black border
        g.DrawPath(borderDotPen, hoverDrawPath);     // white dashed border
    }
}
```

The hover area is **not undimmed**. `backgroundHighlightBrush` is only applied to `ValidRegions`:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs:938-958
List<BaseShape> areas = ShapeManager.ValidRegions.ToList();

if (areas.Count > 0)
{
    UpdateRegionPath();

    if (!IsEditorMode && Options.BackgroundDimStrength > 0 && backgroundHighlightBrush != null)
    {
        using (Region region = new Region(regionDrawPath))
        {
            g.Clip = region;
            g.FillRectangle(backgroundHighlightBrush, ClientArea);
            g.ResetClip();
        }
    }

    g.DrawPath(borderPen, regionDrawPath);
    g.DrawPath(borderDotStaticPen, regionDrawPath);
}
```

Hover area info is also included in the info labels:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs:1040-1057
if (ShapeManager.IsCurrentShapeTypeRegion && ShapeManager.IsCurrentHoverShapeValid &&
    areas.All(area => area.Rectangle != ShapeManager.CurrentHoverShape.Rectangle))
{
    areas.Add(ShapeManager.CurrentHoverShape);
}
```

### 1.5 Exactly how a click selects the hovered item

The click is a **press + release with no drag**. It is implemented by creating a 1x1 shape on press, then, because the shape is invalid, replacing it with the hover rectangle on release.

**Press:**

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:424-440
private void form_MouseDown(object sender, MouseEventArgs e)
{
    if (e.Button == MouseButtons.Left)
    {
        if (!IsCreating)
        {
            StartRegionSelection();      // 430
        }
    }
    // ...
}
```

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:946-984
public void StartRegionSelection()
{
    if (IsCursorOnObject) return;                                   // 948-951

    InputManager.Update(Form);                                      // 953

    BaseShape shape = GetIntersectShape();

    if (shape != null && shape.IsSelectable)                        // 957
    {
        // select/move an existing shape
    }
    else if (shape == null && CurrentTool == ShapeType.ToolSelect)
    {
        // clear selection
    }
    else if (!IsCreating && CurrentTool != ShapeType.ToolSelect)    // 976
    {
        ClearTools();
        DeselectCurrentShape();

        shape = AddShape();                                         // 981
        shape.OnCreating();                                         // 982
    }
}
```

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/BaseShape.cs:226-241
public virtual void OnCreating()
{
    PointF pos = Manager.Form.ScaledClientMousePosition;            // 228

    if (Options.IsFixedSize && ShapeCategory == ShapeCategory.Region)
    {
        // fixed-size shape
    }
    else
    {
        Manager.IsCreating = true;
        Rectangle = new RectangleF(pos.X, pos.Y, 1, 1);             // 239
    }
}
```

**Release:**

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:442-450
private void form_MouseUp(object sender, MouseEventArgs e)
{
    if (e.Button == MouseButtons.Left)
    {
        if (IsMoving || IsCreating)
        {
            EndRegionSelection();       // 448
        }
    }
    // ...
}
```

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs:986-1045
public void EndRegionSelection()
{
    bool wasCreating = IsCreating;
    bool wasMoving = IsMoving;

    IsCreating = false;
    IsMoving = false;

    BaseShape shape = CurrentShape;

    if (shape != null)
    {
        if (!shape.IsValidShape)                                    // 998
        {
            shape.Rectangle = Rectangle.Empty;

            UpdateCurrentHoverShape();                              // 1002

            if (IsCurrentHoverShapeValid)                           // 1004
            {
                shape.Rectangle = CurrentHoverShape.Rectangle;      // 1006
            }
            else
            {
                DeleteCurrentShape();
                shape = null;
            }
        }

        if (shape != null)
        {
            if (Options.QuickCrop && IsCurrentShapeTypeRegion)      // 1017
            {
                Form.UpdateRegionPath();                            // 1019
                Form.CloseWindow(RegionResult.Region);              // 1020
            }
            else
            {
                if (wasCreating)
                {
                    shape.OnCreated();
                    OnShapeCreated(shape);
                    SelectCurrentShape();
                    // ...
                }
                else if (wasMoving)
                {
                    shape.OnMoved();
                    SelectCurrentShape();
                }
            }
        }
    }
}
```

Validity is a 5-pixel minimum:

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/Shapes/BaseShape.cs:94
public virtual bool IsValidShape =>
    !Rectangle.IsEmpty &&
    Rectangle.Width >= Options.MinimumSize &&
    Rectangle.Height >= Options.MinimumSize;
```

`Options.MinimumSize` defaults to 5 (`RegionCaptureOptions.DefaultMinimumSize`, `RegionCaptureOptions.cs:35`). A click creates a 1x1 shape, which is invalid, so `EndRegionSelection` replaces it with `CurrentHoverShape.Rectangle`. If the cursor is not over a window/control, there is no hover shape, the shape is deleted, and the click does nothing.

**QuickCrop:**

```csharp
// ShareX-v21/ShareX.ScreenCaptureLib/RegionCaptureOptions.cs:44
public bool QuickCrop = true;
```

- `QuickCrop = true`: after copying the hover rectangle into the shape, `UpdateRegionPath()` builds the crop path and `CloseWindow(RegionResult.Region)` closes the capture. `GetResultImage` then crops the frozen canvas with that path (`RegionCaptureForm.cs:1526-1552`, `RegionCaptureTasks.cs:165-191`).
- `QuickCrop = false`: the shape is kept, `OnCreated()`/`SelectCurrentShape()` run, and the capture stays open with resize nodes so the user can adjust the hovered rectangle and press Enter.
- The multi-region menu toggles the same option (`ShapeManagerMenu.cs:1012-1016`), and the screen ruler forces `QuickCrop = false` (`RegionCaptureTasks.cs:153-163`).

**Manual drag always wins.** On press, `StartRegionSelection` creates the 1x1 shape and sets `IsCreating = true`. As the mouse moves, `BaseShape.OnUpdate` grows the shape from `StartPosition` to `EndPosition`; `CheckHover` returns `null` while `IsCreating` (line 1305). On release, if the dragged rectangle is at least 5x5, `IsValidShape` is true and the hover fallback is skipped; the dragged rectangle is used. Only a sub-5px drag falls back to the hover rectangle.

---

## 2. How current Stohs works

### 2.1 When the native list is built

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:483-538
private async void OnOpened(object? sender, EventArgs e)
{
    // ...
    DrawingPoint cursorPosition = CaptureHelpers.GetCursorPosition();
    _lastPointerPoint = ClampPoint(new Point(
        cursorPosition.X - _request.ScreenBounds.X,
        cursorPosition.Y - _request.ScreenBounds.Y));               // 514-516
    UpdateToolbarPosition(new PixelPoint(cursorPosition.X, cursorPosition.Y));
    UpdateHud(_lastPointerPoint);                                   // 518

    _ = LoadWindowRegionsAsync();                                   // 520
    // ...
}
```

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:540-572
private async Task LoadWindowRegionsAsync()
{
    if (_request == null || !_request.RegionCaptureOptions.DetectWindows)
    {
        return;                                                     // 542-545
    }

    try
    {
        IntPtr ignoredHandle = TryGetPlatformHandle()?.Handle ?? IntPtr.Zero; // 549
        WindowsRectangleList windows = new WindowsRectangleList
        {
            IncludeChildWindows = _request.RegionCaptureOptions.DetectControls, // 552
            Timeout = 5000                                                  // 553
        };

        if (ignoredHandle != IntPtr.Zero)
        {
            windows.IgnoreHandleList.Add(ignoredHandle);                // 558
        }

        IReadOnlyList<SimpleWindowInfo> result = await Task.Run(windows.GetWindowInfoList); // 561
        if (!_closing)
        {
            _windows = result;                                          // 564
            UpdateHover(_lastPointerPoint);                             // 565
        }
    }
    catch (Exception ex)
    {
        DebugHelper.WriteException(ex);
    }
}
```

This is the same native enumeration as v21: the current `WindowsRectangleList` is identical to the v21 one apart from the `Stohs` namespace/using (`Stohs.ScreenCaptureLib/Helpers/WindowsRectangleList.cs:49-196`). It still sees only HWNDs.

### 2.2 How the first candidate is found and refined

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:1225-1273
private void UpdateHover(Point imagePoint)
{
    bool hoverBlocked = IsMultiRegionMode ? IsPointInAnyRegion(imagePoint) : HasValidSelection();
    if (_request == null || hoverBlocked || _interaction != RegionInteraction.None)
    {
        ClearHover();
        return;                                                     // 1228-1232
    }

    double screenX = _request.ScreenBounds.X + Math.Round(imagePoint.X); // 1234
    double screenY = _request.ScreenBounds.Y + Math.Round(imagePoint.Y); // 1235
    SimpleWindowInfo? candidate = _windows.FirstOrDefault(window =>
        ContainsPoint(window.Rectangle, screenX, screenY));         // 1236-1237

    if (candidate == null)
    {
        ClearHover();
        return;
    }

    if (_request.RegionCaptureOptions.DetectControls)               // 1245
    {
        // The native list also contains a client-area entry (IsWindow = false)
        // with the same handle as its top-level window. Treat that as the
        // top-level window too, otherwise the client-area entry would win the
        // FirstOrDefault lookup and UIA refinement would never run.
        SimpleWindowInfo? topLevel = candidate.IsWindow
            ? candidate
            : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == candidate.Handle); // 1251-1253

        if (topLevel != null)
        {
            if (TryGetCachedHover(topLevel, (int)screenX, (int)screenY, out SimpleWindowInfo? cached))
            {
                candidate = cached ?? topLevel;                     // 1257-1260
            }
            else
            {
                // Show the native top-level window immediately. The UIA query
                // runs in the background so a slow accessibility provider can
                // never block the region selection input.
                candidate = topLevel;                               // 1266
                RequestUiaHover(topLevel, (int)screenX, (int)screenY); // 1267
            }
        }
    }

    ApplyHoverCandidate(candidate);                                 // 1272
}
```

`ApplyHoverCandidate` clips the candidate to the frozen image and stores both the candidate and the overlay rectangle:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:1275-1296
DrawingRectangle candidateRectangle = candidate.Rectangle;
double candidateLeft = (double)candidateRectangle.X - _request.ScreenBounds.X;
double candidateTop = (double)candidateRectangle.Y - _request.ScreenBounds.Y;
double left = Math.Max(0, candidateLeft);
double top = Math.Max(0, candidateTop);
double right = Math.Min(_imageWidth, candidateLeft + candidateRectangle.Width);
double bottom = Math.Min(_imageHeight, candidateTop + candidateRectangle.Height);
Rect hover = right > left && bottom > top
    ? new Rect(left, top, right - left, bottom - top)
    : default;

_hoverCandidate = RegionSelectionOverlay.IsValid(hover) ? candidate : null;
_regionOverlay.HoverRectangle = hover;
```

The UIA refinement is asynchronous and debounced:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:1304-1331
private bool TryGetCachedHover(SimpleWindowInfo topLevel, int screenX, int screenY, out SimpleWindowInfo? candidate)
{
    candidate = null;

    if (topLevel.Handle != _uiaHoverWindowHandle ||
        Environment.TickCount64 - _uiaHoverQueryTicks > 500)        // 500 ms cache
    {
        return false;
    }

    DrawingPoint point = new(screenX, screenY);

    if (_uiaHoverControlRectangle.Width > 0 && _uiaHoverControlRectangle.Contains(point))
    {
        candidate = new SimpleWindowInfo(topLevel.Handle, _uiaHoverControlRectangle);
        return true;
    }

    if (_uiaHoverQueryPoint == point)
    {
        candidate = _uiaHoverControlRectangle.Width > 0
            ? new SimpleWindowInfo(topLevel.Handle, _uiaHoverControlRectangle)
            : null;
        return true;
    }

    return false;
}
```

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:1333-1380
private void RequestUiaHover(SimpleWindowInfo topLevel, int screenX, int screenY)
{
    DrawingPoint point = new(screenX, screenY);

    if (_uiaHoverPending && _uiaHoverPendingHandle == topLevel.Handle &&
        _uiaHoverPendingPoint == point)
    {
        return;
    }

    CancelUiaHover();

    CancellationTokenSource cts = new();
    _uiaHoverCts = cts;
    CancellationToken token = cts.Token;
    int version = _uiaHoverVersion;
    _uiaHoverPending = true;
    _uiaHoverPendingHandle = topLevel.Handle;
    _uiaHoverPendingPoint = point;

    _ = Task.Run(async () =>
    {
        try
        {
            // Debounce fast pointer movement. The native window highlight is
            // already visible, so a short delay does not make the UI feel slow.
            await Task.Delay(40, token).ConfigureAwait(false);      // 40 ms debounce

            SimpleWindowInfo? control = UiAutomationControlDetector.FindControl(
                topLevel,
                new DrawingPoint(screenX, screenY),
                token);                                             // 1360-1363

            if (token.IsCancellationRequested) return;

            await Dispatcher.UIThread.InvokeAsync(() =>
                ApplyUiaHover(version, topLevel, point, control));  // 1370
        }
        catch (OperationCanceledException) { }
        catch (Exception e) { DebugHelper.WriteException(e); }
    });
}
```

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:1382-1424
private void ApplyUiaHover(int version, SimpleWindowInfo topLevel, DrawingPoint point, SimpleWindowInfo? control)
{
    if (version != _uiaHoverVersion) return;                        // stale query

    _uiaHoverPending = false;

    if (_closing || _request == null || !_regionToolActive ||
        _interaction != RegionInteraction.None)                     // 1391
    {
        return;
    }

    double screenX = _request.ScreenBounds.X + Math.Round(_lastPointerPoint.X);
    double screenY = _request.ScreenBounds.Y + Math.Round(_lastPointerPoint.Y);

    if (Math.Abs(screenX - point.X) > 4 || Math.Abs(screenY - point.Y) > 4 ||
        !ContainsPoint(topLevel.Rectangle, screenX, screenY))        // 1399-1400
    {
        return;
    }

    SimpleWindowInfo? current = _windows.FirstOrDefault(window =>
        ContainsPoint(window.Rectangle, screenX, screenY));
    SimpleWindowInfo? currentTopLevel = current == null
        ? null
        : current.IsWindow
            ? current
            : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == current.Handle);

    if (currentTopLevel == null || currentTopLevel.Handle != topLevel.Handle) return;

    _uiaHoverWindowHandle = topLevel.Handle;
    _uiaHoverControlRectangle = control?.Rectangle ?? DrawingRectangle.Empty;
    _uiaHoverQueryPoint = point;
    _uiaHoverQueryTicks = Environment.TickCount64;

    ApplyHoverCandidate(control ?? topLevel);                       // 1423
}
```

### 2.3 `PendingHover`, click, `QuickCapture`, and manual drag

Press handling:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:697-748
_pressPoint = point;
_interactionStartRectangle = _regionOverlay.SelectionRectangle;
_resizeNode = SelectionResizeNode.TryGetKind((e.Source as Control)?.Tag, out SelectionResizeNodeKind resizeNode)
    ? resizeNode
    : null;

if (_resizeNode.HasValue)
{
    SetInteraction(RegionInteraction.Resizing);                    // 703-705
}
else if (HasValidSelection() && _regionOverlay.SelectionRectangle.Contains(point))
{
    SetInteraction(RegionInteraction.Moving);                      // 707-709
}
else if (FindRegionAt(point) is int regionIndex and >= 0)
{
    // Multi region: pressing an added region makes it the edited one.
    // ...
    SetInteraction(RegionInteraction.Moving);                      // 711-720
}
else if (RegionSelectionOverlay.IsValid(_regionOverlay.HoverRectangle))
{
    AddSelectionToRegions();
    SetSelection(_regionOverlay.HoverRectangle, _hoverCandidate);  // 722-725
    _interactionStartRectangle = _regionOverlay.SelectionRectangle;
    SetInteraction(RegionInteraction.PendingHover);                // 727
}
else
{
    AddSelectionToRegions();
    SetSelection(default, null);
    SetInteraction(RegionInteraction.Creating);                    // 729-733
}
```

Move handling:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:774-797
switch (_interaction)
{
    case RegionInteraction.None:
        UpdateHover(point);                                        // 776-778
        break;

    case RegionInteraction.PendingHover:
        if (Distance(_pressPoint, point) >= 4)                     // 780
        {
            SetInteraction(RegionInteraction.Creating);            // 782
            _selectedCandidate = null;
            SetSelection(default, null);
            UpdateSelectionDuringCreation(point, e.KeyModifiers);  // 785
        }
        break;

    case RegionInteraction.Creating:
        UpdateSelectionDuringCreation(point, e.KeyModifiers);      // 788-790
        break;

    case RegionInteraction.Moving:
        MoveSelection(point.X - _pressPoint.X, point.Y - _pressPoint.Y,
            _interactionStartRectangle);                           // 791-793
        break;

    case RegionInteraction.Resizing:
        ResizeSelection(point);                                    // 794-796
        break;
}
```

Release handling:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:839-867
e.Pointer.Capture(null);
SetInteraction(RegionInteraction.None);
_resizeNode = null;
_regionInputSurface.Cursor = CursorAssetLoader.GetCrosshairCursor(Math.Max(1, RenderScaling));
ResetCreationModifiers();

Rect selection = _regionOverlay.SelectionRectangle;
if (selection.Width < RegionCaptureOptions.MinimumSize ||
    selection.Height < RegionCaptureOptions.MinimumSize)          // 846
{
    if (RegionSelectionOverlay.IsValid(_regionOverlay.HoverRectangle))
    {
        SetSelection(_regionOverlay.HoverRectangle, _hoverCandidate); // 850
    }
    else
    {
        ClearSelection();
    }
}

if (HasValidSelection() && IsQuickCapture)                        // 858
{
    Complete(_regionOverlay.SelectionRectangle);                  // 860
}
else
{
    SetRegionResizeNodesVisible(HasValidSelection());             // 864
    UpdateHover(_lastPointerPoint);
    UpdateHud(_lastPointerPoint);
}
```

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs:2075-2077
private bool IsMultiRegionMode =>
    _request is { AllowMultipleRegions: true, RegionCaptureOptions.MultiRegionMode: true };

private bool IsQuickCapture =>
    _request?.RegionCaptureOptions.QuickCapture == true && !IsMultiRegionMode;
```

`Complete` snapshots the frozen editor workspace for the selected rectangle(s), masks multi-region output, resolves `WindowInfo`, stores the result, and closes (`RegionCaptureWindow.axaml.cs:1961-2018`). `FindTopLevelWindowInfo` prefers an `IsWindow` candidate, otherwise looks up the top-level window containing the cursor/selection (`2029-2049`).

### 2.4 Hover drawing in the Avalonia UI

`RegionSelectionOverlay` is the modern equivalent of `DrawShapes`' hover block:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs:220-294
Rect surface = new Rect(Bounds.Size);
Rect active = Intersect(ActiveRectangle, surface);                 // selection or hover

Rect extraHover = ShowHoverWithSelection && IsValid(SelectionRectangle) &&
    HoverRectangle != SelectionRectangle
        ? Intersect(HoverRectangle, surface)
        : default;                                                  // multi-region hover

if (DimAlpha > 0)
{
    Rect undimmed = DimAllExceptSelection &&
        (IsSelectionPending || !IsValid(SelectionRectangle))
            ? default
            : active;                                               // pending hover stays dimmed

    // dim everything outside the undimmed/region rectangles
}

// ...
if (IsValid(active))
{
    DrawAntRectangle(context, GetAntRectangle(active));             // accent + black dash
}
```

```csharp
// Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs:305-312
private void DrawAntRectangle(DrawingContext context, Rect rectangle)
{
    context.DrawRectangle(null, new Pen(AccentBrush, 1), rectangle);
    context.DrawLine(AntDashPen, rectangle.TopLeft, rectangle.TopRight);
    context.DrawLine(AntDashPen, rectangle.TopLeft, rectangle.BottomLeft);
    context.DrawLine(AntDashPen, rectangle.TopRight, rectangle.BottomRight);
    context.DrawLine(AntDashPen, rectangle.BottomLeft, rectangle.BottomRight);
}
```

`IsSelectionPending` is set only for `PendingHover` (`RegionCaptureWindow.axaml.cs:1456-1461`), and `DimAllExceptSelection` is the modern option "Dim hovered windows and controls". With `DimAllExceptSelection = false` (default), the hovered area is undimmed; v21 always kept hover dimmed. This is a deliberate modern option, not a regression.

### 2.5 Settings and defaults

```csharp
// Stohs/Stohs.ScreenCaptureLib/RegionCaptureOptions.cs:44-47
public bool QuickCapture = true;
public bool MultiRegionMode = false;
public bool DetectWindows = true;
public bool DetectControls = true;
```

```csharp
// Stohs/Stohs.Presentation/TaskSettings/TaskSettingsPageBuilder.cs:499-506
BoundValue<bool> detectWindows = new(options.DetectWindows, value => options.DetectWindows = value);
CheckBox detectControls = Check(Strings.TaskSettingsWindow_AlsoDetectControlsInsideWindows,
    () => options.DetectControls, value => options.DetectControls = value);
BindEnabled(detectControls, detectWindows);                           // 501

// Multi region mode keeps regions open for editing, so it always overrides quick capture.
BoundValue<bool> multiRegion = new(options.MultiRegionMode, value => options.MultiRegionMode = value);
CheckBox quickCapture = Check(Strings.TaskSettingsWindow_QuickCapture,
    () => options.QuickCapture, value => options.QuickCapture = value);
BindEnabled(quickCapture, multiRegion, invert: true);                 // 506
```

Placement in the Selection card:

```csharp
// Stohs/Stohs.Presentation/TaskSettings/TaskSettingsPageBuilder.cs:523-532
quickCapture,
Check(Strings.TaskSettingsWindow_MultiRegionMode, multiRegion),
Check(Strings.TaskSettingsWindow_DetectWindowRegions, detectWindows), detectControls,
// ...
Check(Strings.TaskSettingsWindow_DimHoveredWindowsAndControls,
    () => options.DimAllExceptSelection, value => options.DimAllExceptSelection = value),
```

`RegionCaptureOptions` is a field on `TaskSettingsCapture` (`Stohs/TaskSettings.cs:399`), so these settings persist per task.

---

## 3. Why v21's child-control detection worked, and why current `EnumChildWindows` cannot see Avalonia controls

### 3.1 The HWND model

In Win32 and WinForms, every control is a window:

- A WinForms `Button`, `TextBox`, `ListBox`, `Panel`, etc. is backed by an HWND.
- `EnumChildWindows(parent)` returns those HWNDs.
- `GetWindowRect(child)` returns the child's screen rectangle.
- Hovering a button finds the button's HWND entry before the parent window entry, so the dashed outline is the button, not the whole form.

v21's `RegionCaptureForm` itself is a WinForms `Form` (`RegionCaptureForm.cs:40`), and its detection code is a Win32 HWND walker. That is why v21 could highlight individual controls in WinForms/Win32 applications.

### 3.2 The retained-mode model

Avalonia, WPF, WinUI 3 and most Chromium/Electron shells do **not** create an HWND per control:

- The application has one top-level HWND (plus a few helper HWNDs).
- All controls are drawn by the framework's compositor into that window.
- `EnumChildWindows` sees no `Button`/`TextBox`/`ListItem` HWNDs; it sees at most native hosted children (e.g. a WebView2/Chromium child HWND, a video surface, a native dialog).
- Consequently the current native list contains only the top-level window entry and its client-area entry. Hovering anywhere in the app outlines the whole window (or client area), never the button/list item under the cursor.

This is exactly the reported regression: the old code still runs, but the modern target apps no longer expose the tree it walks.

### 3.3 UIA is the framework-independent tree

UI Automation is the Windows accessibility tree. Providers exist for:

- Win32/WinForms (MSAA/UIA bridge),
- WPF,
- Avalonia (Windows automation provider),
- WinUI 3,
- Chromium/Electron (when accessibility is enabled),
- many Java/Qt/custom frameworks.

Each element exposes `ControlType`, `Name`, `BoundingRectangle`, `IsOffscreen`, and parent/child/sibling navigation. `BoundingRectangle` is in physical screen pixels for a per-monitor-DPI-aware client, so it can be compared directly with the native window rectangles.

UIA is the right equivalent of v21's `EnumChildWindows` because it models **controls**, not HWNDs. It also covers things v21 could never see: WPF/Avalonia controls, WinUI controls, browser links/buttons, and WinForms `ToolStrip`/menu items (which are not separate HWNDs).

The current detector walks the control view from the hovered top-level window:

```csharp
// Stohs/Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs:48-161
public static SimpleWindowInfo? FindControl(SimpleWindowInfo topLevel, Point screenPoint,
    CancellationToken cancellationToken)
{
    cancellationToken.ThrowIfCancellationRequested();

    AutomationElement root = AutomationElement.FromHandle(topLevel.Handle); // 54
    if (root == null) return null;

    AutomationElement current = root;
    TreeWalker walker = TreeWalker.ControlViewWalker;                       // 62
    int depth = 0;

    while (depth++ < MaxDepth)                                             // 65, MaxDepth = 64
    {
        cancellationToken.ThrowIfCancellationRequested();

        AutomationElement? child = walker.GetFirstChild(current);
        AutomationElement? next = null;
        double smallestArea = double.MaxValue;

        // Pick the smallest containing sibling instead of the first one.
        while (child != null)
        {
            cancellationToken.ThrowIfCancellationRequested();

            if (IsPointInside(child, screenPoint))                         // 80
            {
                System.Windows.Rect rectangle = child.Current.BoundingRectangle;
                double area = rectangle.Width * rectangle.Height;

                if (area < smallestArea)
                {
                    smallestArea = area;
                    next = child;
                }
            }

            child = walker.GetNextSibling(child);                          // 92
        }

        if (next == null) break;
        current = next;
    }

    cancellationToken.ThrowIfCancellationRequested();

    if (ReferenceEquals(current, root)) return null;                        // no descent

    AutomationElement selected = PreferInteractiveAncestor(current, root, walker); // 110
    ControlType selectedType = selected.Current.ControlType;

    // The title bar and the window itself are not useful "components" and
    // would make the hover feel like the old whole-window highlight.
    if (selectedType == ControlType.TitleBar || selectedType == ControlType.Window)
    {
        return null;                                                       // 113-118
    }

    System.Windows.Rect bounds = selected.Current.BoundingRectangle;        // 120

    if (!IsValid(bounds)) return null;

    Rectangle rectangle = Rectangle.FromLTRB(
        (int)Math.Floor(bounds.Left),
        (int)Math.Floor(bounds.Top),
        (int)Math.Ceiling(bounds.Right),
        (int)Math.Ceiling(bounds.Bottom));                                  // 127-131

    rectangle = Rectangle.Intersect(rectangle, topLevel.Rectangle);        // 132

    if (!rectangle.IsValid()) return null;

    // If UIA only gives us the window-sized element, keep the native
    // top-level candidate instead of duplicating it.
    if (rectangle.Width >= topLevel.Rectangle.Width &&
        rectangle.Height >= topLevel.Rectangle.Height)
    {
        return null;                                                       // 141-144
    }

    return new SimpleWindowInfo(topLevel.Handle, rectangle);                // 146
}
```

`IsPointInside` checks `IsOffscreen` and the bounding rectangle (`163-185`). `PreferInteractiveAncestor` walks up from the deepest element to the nearest element whose `ControlType` is in a curated interactive list (`187-227`). If none is found it returns the deepest element itself.

The project enables the required Windows Desktop assemblies:

```xml
<!-- Stohs/Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj:10-14 -->
<ItemGroup>
  <!-- UI Automation is used to detect Avalonia/WPF/WinUI controls for the
       region capture hover, because those controls are not native HWNDs. -->
  <FrameworkReference Include="Microsoft.WindowsDesktop.App" />
</ItemGroup>
```

That reference supplies `UIAutomationClient`/`UIAutomationTypes` (`System.Windows.Automation`) and `WindowsBase` (`System.Windows.Rect`).

### 3.4 Native fast path vs UIA

The correct architecture is a two-tier lookup:

1. **Native HWND path first.** For Win32/WinForms, the native child rectangle is exact, synchronous, and cheap. Do not replace it with UIA; UIA may be slower and can return a coarser element.
2. **UIA refinement for non-HWND frameworks.** If the native candidate is the client-area entry or the top-level window, ask UIA for the control under the cursor. If UIA returns nothing useful, fall back to the native candidate.

The in-progress code does this in principle, but the fallback and the set of candidates that get refined are wrong (see section 6).

---

## 4. Exact behavior expected after the fix

### 4.1 Candidate priority

For a capture with `DetectWindows = true`, the hover candidate should be chosen in this order. "Topmost window" means the first top-level window in the native z-ordered list whose full rectangle contains the cursor.

| Order | Candidate | When | Source |
| --- | --- | --- | --- |
| 1 | **Deepest native child HWND** under the cursor | `DetectControls = true`, topmost window has a child HWND at the point | Native `WindowsRectangleList` entry with `IsWindow = false` and a handle that is not the top-level handle |
| 2 | **UIA control** under the cursor within the owning top-level window | `DetectControls = true`, native candidate is the client-area or top-level entry (or a native container that should be refined) | `UiAutomationControlDetector.FindControl` |
| 3 | **Client-area rectangle** of the top-level window | `DetectControls = false`, or UIA returned nothing, or UIA is still pending | Native client-area entry (`IsWindow = false`, handle == top-level handle) |
| 4 | **Full top-level window rectangle** | Cursor is on the title bar/non-client frame, or the window has no separate client entry | Native window entry (`IsWindow = true`) |

Rules:

- **Z-order dominates.** A topmost window's client area must beat a lower window's child control. This is already guaranteed by the native list order and `FirstOrDefault`.
- **Native child beats UIA for that same window when it is a real control.** If a real child HWND exists (WinForms/Win32 button, text box, panel), it is the most precise answer; UIA refinement is only needed when the native answer is a container (client area, whole window, or a browser/WebView2 host). If a native child is a large container, UIA may refine it to a smaller descendant.
- **UIA result must be strictly smaller than the native candidate** and must contain the cursor. Do not replace a precise native child with a coarser UIA element.
- **Fallback must be the native candidate, not always the top-level window.** If the native candidate was the client-area entry, fall back to the client rectangle. If it was the full window entry (title bar), fall back to the full window. This is the single most visible difference from v21 in the current implementation.
- **Title bar handling:** if UIA selects `ControlType.TitleBar` or `ControlType.Window`, treat it as "no UIA control" and use the native candidate. If strict v21 parity is desired, also ignore caption buttons (minimize/maximize/close) by walking up to the `TitleBar` ancestor; otherwise highlighting a caption button is a deliberate modern improvement.
- **No candidate** (cursor outside every window, or `DetectWindows = false`): no hover outline; manual drag still works.

### 4.2 Click and drag state machine

With a valid hover candidate:

1. **Press** on the hover rectangle:
   - No resize node, no existing selection, no added region under the cursor: select the hover rectangle and enter `PendingHover`.
   - The selection rectangle and the candidate (`WindowInfo` source) are stored immediately, so a release without movement captures exactly what was highlighted.
2. **Release without movement** (distance < 4 px):
   - `QuickCapture = true` and not multi-region: complete the capture with the hover rectangle and close. This is v21 `QuickCrop`.
   - `QuickCapture = false`: keep the selection, show resize nodes, allow move/resize, complete on Enter/double-click.
   - Multi-region: keep the hover rectangle as a region and stay open; `QuickCapture` is forced off in multi-region.
3. **Move at least 4 px while `PendingHover`**:
   - Discard the hover selection, switch to `Creating`, and draw a new rectangle from the original press point to the current point.
   - The hover candidate must not influence the dragged rectangle.
4. **Release after a drag**:
   - If the dragged rectangle is at least `MinimumSize` (5 px), use it.
   - If it is smaller, fall back to the hover rectangle (v21 behavior), or clear if there is no hover.
   - `QuickCapture` completes the dragged rectangle; otherwise the selection stays editable.
5. **Press on an existing selection** moves it; **press on a resize node** resizes it; **press on an added region** in multi-region edits that region. These take precedence over hover.
6. **Right-click / Escape** cancels an in-progress creation and must not capture the hover rectangle.

Manual drag always overrides hover because `UpdateHover` is only called in `RegionInteraction.None`; once the interaction is `PendingHover` or `Creating`, hover is frozen/ignored.

### 4.3 Window metadata

The captured pixels can be a control/client rectangle, but `WindowInfo` should identify the owning top-level window (title, process, filename metadata). v21 did this with `FindSelectedWindowInfo` filtering `IsWindow` entries (`ShapeManager.cs:1371-1384`). Current `FindTopLevelWindowInfo` does the same by point lookup (`RegionCaptureWindow.axaml.cs:2029-2049`), but it would be more robust to store the owning root handle on every `SimpleWindowInfo` (or resolve it with `GetAncestor(handle, GA_ROOT)`) so metadata does not depend on the current cursor position.

---

## 5. Edge cases

| Case | Expected behavior | Notes / current risk |
| --- | --- | --- |
| **Title bar** | Full top-level window outline; click captures the whole window. | Current UIA walker returns `TitleBar`, which is filtered, so it falls back to the full window. Correct. |
| **Caption buttons** | v21: whole window (buttons are not child HWNDs). Modern: button rectangle if UIA exposes it. | Current `PreferInteractiveAncestor` returns `Button`, so minimize/maximize/close highlight individually. Decide whether this is desired; filter title-bar descendants for strict parity. |
| **Client area, no UIA control** | Client rectangle, excluding title bar. | Current falls back to the full top-level window when `control == null` (`candidate = topLevel`, `control ?? topLevel`). This is a regression vs v21. |
| **Multi-region mode** | Hover outside existing regions; click adds the hover rect as a region; press inside an existing region edits/moves it; `QuickCapture` disabled. | Current blocks hover inside `IsPointInAnyRegion`; v21 instead returns the intersecting shape as hover. Visually equivalent enough; no capture regression. |
| **`DetectControls = false`** | No native child enumeration and no UIA. Hover is client area, then full window. | Current `IncludeChildWindows = false` and the `DetectControls` UIA branch is skipped. Correct. |
| **`DetectWindows = false`** | No window list, no hover. Manual drag works; a plain click does nothing. | Current `LoadWindowRegionsAsync` returns; `_windows` empty; press creates a 1x1 selection, release clears it. Correct. |
| **`QuickCapture = false`** | Click selects the hover rect but stays open with resize nodes; Enter captures. Drag also stays open. | Current `IsQuickCapture` false; release shows resize nodes. Correct. |
| **`QuickCapture = true` + click** | Capture the hover rect immediately. | Current completes on release. Correct, provided the hover candidate is already the control (see fast-click risk). |
| **Fast click after entering a window** | Capture the control under the cursor. | Current has a 40 ms debounce plus UIA latency; the press uses the current hover, which may still be the full window. High-risk regression. |
| **DPI 100/125/150/200%, mixed monitors** | Hover aligns with the control; no 1-pixel gaps. | UIA `BoundingRectangle` is physical pixels; `Rectangle.FromLTRB(floor, floor, ceil, ceil)` is correct. Test per-monitor v2 and negative-coordinate monitors. |
| **App without UIA provider** | Fall back to native child/client/window. | `FindControl` catches `ElementNotAvailableException` and all exceptions, returns null. Correct, but the fallback is currently the full window instead of the native client entry. |
| **UIA provider hangs / is slow** | UI stays responsive; hover falls back to native; no unbounded task pile-up. | Current runs on a thread-pool task with cancellation checks and a 40 ms debounce, but `CancelUiaHover` cannot abort a COM call already blocked inside a provider. There is no hard timeout. See section 6. |
| **Elevated/UAC app** | UIA may be blocked by UIPI; fall back to native. | Catch-all returns null; verify no exception dialog. |
| **Chromium/Electron/WebView2** | Ideally links/buttons; at minimum the web content rectangle. | `EnumChildWindows` finds the Chromium child HWND, so the native candidate is a child; current code never refines native children with UIA, so it highlights the whole web content, not the link/button. v21 had the same limitation, but the user's "control" expectation is not met here. |
| **WinForms/Win32** | Native child control outline; UIA not needed. | Current native child wins and UIA is skipped because no top-level entry has the child handle. Correct and fast. |
| **Tiny control (< 5 px)** | Ideally fall back to the parent; never a dead click. | `ApplyHoverCandidate` stores any non-empty rect (`RegionSelectionOverlay.IsValid` only requires width/height > 0), so a 1-4 px control becomes a hover. Press enters `PendingHover`; release cannot complete because `HasValidSelection()` requires `MinimumSize` (5 px). v21 also failed to draw such a hover (`IsValidShape` requires 5 px), but it did not create a dead pending selection. Consider filtering candidates by `MinimumSize` and falling back. |
| **Overlapping windows / z-order** | Topmost window wins; within it, deepest control. | Native list order is correct. UIA tree order is not z-order; the detector now picks the smallest direct sibling containing the point, which handles the common pane-vs-control case but is not a true hit-test. Prefer `AutomationElement.FromPoint` for overlapping/transparent elements. |
| **Window moves/closes while hovering** | Hover updates or clears; no stale capture. | The native list is a snapshot; current does not refresh it on a timer. A stationary cursor over a changing window can keep a stale hover. v21 recomputed hover every frame but still used the same snapshot list. Low risk. |
| **Popup menus / tool windows** | Menu items/controls should be hoverable. | `WindowsRectangleList` skips `WS_EX_TOOLWINDOW` / `WS_EX_NOACTIVATE` top-level windows (both v21 and current), so popups may not get a top-level candidate and UIA is never queried. Same as v21, but a known gap for "control" detection. |
| **Touch/pen** | Same press/release semantics as mouse. | Avalonia pointer events feed the same handlers; test with touch if available. |
| **Fullscreen/active-monitor mode** | Hover within the captured screen; window list restricted to that screen? | Native list enumerates all windows; rectangles are clipped to the image in `ApplyHoverCandidate`. Test active-monitor mode on multi-monitor setups. |
| **Capture overlay itself** | The fullscreen Avalonia overlay must never appear in the window list; otherwise hover always selects the whole screen. | `LoadWindowRegionsAsync` ignores `TryGetPlatformHandle()?.Handle` (`RegionCaptureWindow.axaml.cs:549-559`). Verify the handle is non-zero in `OnOpened`; if it is zero, the overlay is enumerated. |
| **Selection exists + pending UIA result** | Pending result must not override the selection or re-show hover. | Current `ApplyUiaHover` only checks `_interaction == None`; after a `QuickCapture = false` release, interaction is `None` and a selection exists, so a late UIA result can call `ApplyHoverCandidate` and set a stale hover. The overlay does not draw it over the selection, but a subsequent click outside the selection can use the stale hover. See section 6. |

---

## 6. Discrepancies between the in-progress implementation and v21 behavior

Severity is relative to the user request ("move mouse to auto-detect/highlight a window or control, click to select it quickly; manual drag must still work").

| # | Severity | Discrepancy | Evidence | Impact / fix |
| --- | --- | --- | --- | --- |
| 1 | **High** | When `DetectControls = true` and the native candidate is the client-area entry, the code replaces it with the **full top-level window** before UIA resolves, and falls back to the full window when UIA returns null. v21 would use the client-area rectangle (no title bar). | `RegionCaptureWindow.axaml.cs:1251-1267` (`candidate = topLevel`), `1423` (`control ?? topLevel`) | Hover initially includes the title bar and can stay that way for apps with no UIA provider. Keep a `nativeCandidate` variable and use it as the immediate/fallback value; use `topLevel` only to root the UIA query. |
| 2 | **High** | A fast click after entering a control can capture the whole window because the press uses the current hover and the UIA query is debounced 40 ms and asynchronous. v21's prebuilt list made the control hover exact immediately. | `RegionCaptureWindow.axaml.cs:722-727` (press uses `HoverRectangle`), `1358` (40 ms debounce), `1360-1370` (async UIA) | Resolve the UIA hover earlier (on pointer enter / continuously, without debounce), or at press use the last known control and only fall back to the native candidate; optionally do a bounded synchronous UIA query on press. Test with a fast click. |
| 3 | **Medium** | Native child candidates are never refined by UIA. For Chromium/Electron/WebView2 and native container controls, the native child is the whole content surface, so links/buttons inside it cannot be hovered. | `RegionCaptureWindow.axaml.cs:1251-1253`: `topLevel` lookup requires a top-level entry with the same handle; a child handle has no such entry | Resolve the owning root with `GetAncestor(handle, GA_ROOT)` (or store a root handle in `SimpleWindowInfo`) and run UIA for child candidates too; use the UIA rect only if it is smaller and contains the point. |
| 4 | **Medium** | A late UIA result can apply hover after a selection exists or after hover was blocked. `ApplyUiaHover` only checks `_interaction == None`, not `HasValidSelection()` or `IsPointInAnyRegion`. | `RegionCaptureWindow.axaml.cs:1391` vs `UpdateHover` block at `1227-1232` | Re-check the same hover-blocking conditions in `ApplyUiaHover`; cancel the pending query when a selection starts or the region tool is deactivated. |
| 5 | **Low** | UIA tree walk now picks the **smallest direct sibling** containing the point, but it still walks one child at a time in tree order rather than doing a true desktop hit-test. A smaller descendant of a larger overlapping sibling, or a transparent overlay at a different depth, can still be missed. | `UiAutomationControlDetector.cs:65-101` (smallest sibling), `110` (`PreferInteractiveAncestor`) | Prefer `AutomationElement.FromPoint` (UIA hit-test) as the primary lookup, or compare candidates across depths; keep a depth/sibling budget. The smallest-sibling change already fixes the common pane-vs-control case. |
| 6 | **Medium** | `PreferInteractiveAncestor` returns the deepest element when no interactive ancestor exists (e.g. `TextBlock`, `Pane`, `Image`, `Document`). Hover can become a tiny text glyph rectangle or a large pane, unlike v21's HWND controls. | `UiAutomationControlDetector.cs:187-202`; interactive list at `204-227` excludes `Pane`, `Text`, `Image`, `Document` | Decide the policy: return null for non-interactive elements (fall back to the window/client), or accept the deepest element. For v21 parity, only return HWND-like/interactive controls; for modern UX, a text block may be a valid "control". |
| 7 | **Low** | Caption buttons are returned as `Button` and highlighted individually; v21 highlighted the whole window because caption buttons are not child HWNDs. | `UiAutomationControlDetector.cs:113-118` only filters `TitleBar`/`Window` | If strict parity is desired, filter elements whose ancestor chain contains `TitleBar`; otherwise document this as intentional. |
| 8 | **Low** | Cache freshness is checked before containment: after 500 ms, moving within the same cached control starts a new UIA query even though the point is still inside the cached rectangle. | `RegionCaptureWindow.axaml.cs:1308-1318` | Check `_uiaHoverControlRectangle.Contains(point)` before the 500 ms freshness test, or refresh only when the point leaves the cached rectangle. |
| 9 | **Low** | The 4 px tolerance can apply a control rectangle when the cursor is just outside that control (the UIA query was for a point up to 4 px away). | `RegionCaptureWindow.axaml.cs:1399-1401`, `1423` | Re-check `control.Rectangle.Contains(currentPoint)` before applying, or reduce the tolerance. |
| 10 | **Medium** | No hard UIA timeout. `CancellationToken` is checked between UIA calls, but a provider blocked inside `GetFirstChild`/`GetNextSibling` keeps a thread-pool task and COM call alive; repeated hovers can accumulate blocked queries. | `RegionCaptureWindow.axaml.cs:1352-1379`; `UiAutomationControlDetector.cs:65-91` | Allow only one in-flight UIA query; add a watchdog/time budget and abandon (do not wait on) a blocked query; consider `AutomationElement.FromPoint` with a timeout policy. Never run UIA on the UI thread. |
| 11 | **Low** | Multi-region hover inside an existing region is suppressed; v21 returns the intersecting shape as the hover shape. | `RegionCaptureWindow.axaml.cs:1227` (`IsPointInAnyRegion`); v21 `ShapeManager.cs:1307-1312` | Visual-only difference; regions are already outlined. Accept or highlight the region under the cursor. |
| 12 | **Low** | Hover is recomputed only on pointer move/actions, not on a timer. A stationary cursor over changing content can keep a stale hover. | `RegionCaptureWindow.axaml.cs:776-778` is the only `UpdateHover` path during normal hover | Add a low-frequency refresh (e.g. 100-250 ms) or refresh on window activation/layout changes. v21 recomputed every paint. |
| 13 | **Low** | `ReferenceEquals` is used to stop the ancestor walk at the UIA root. `AutomationElement` wrappers may not be reference-equal for the same element, so the walk can climb past the root. | `UiAutomationControlDetector.cs:95`, `181` | Use `Equals`/`RuntimeId` comparison instead of `ReferenceEquals`. |
| 14 | **Info** | `Microsoft.WindowsDesktop.App` is added to a library that otherwise uses Avalonia, pulling WPF/WindowsBase assemblies into the dependency graph. | `Stohs.ScreenCaptureLib.csproj:10-14` | Acceptable for a Windows-only app; alternatively reference only `UIAutomationClient`/`UIAutomationTypes` from the Windows Desktop targeting pack. Verify single-file/publish trimming still works. |
| 15 | **Info** | The earlier 2-argument `FindControl(topLevel, point)` call is now a 3-argument call matching the detector signature. | `RegionCaptureWindow.axaml.cs:1360-1363`; `UiAutomationControlDetector.cs:48` | Static review indicates it compiles; no build was run. Re-run the build after the file stops changing. |

### The most important discrepancy

The in-progress code is architecturally correct: native list first, UIA refinement second, async so the UI never blocks. But it does not yet reproduce v21's **immediate, exact hover**:

- Before UIA resolves, it shows the **full window** instead of the native client area or native child.
- When UIA returns null, it keeps the full window instead of the native client area.
- A click in the first ~40 ms + UIA latency can therefore capture the whole window, not the control the user sees highlighted.

Fixing the fallback to `nativeCandidate` and warming the UIA cache on pointer move (rather than only after a debounce) removes most of the perceived regression.

---

## 7. Test checklist

Use a scratch profile or a test task. For each case, verify the hover outline, the captured pixels, and the resulting `WindowInfo` (title/process) where applicable.

### 7.1 Core click-to-select

- [ ] **WinForms/Win32 app**: hover a button, text box, list item, and a label. The outline should be the individual control. Click without dragging; the capture should be exactly that control's rectangle.
- [ ] **Avalonia app** (Stohs settings window is convenient): hover a button, tab, list item, check box, and text box. The outline should be the control, not the whole window. Click captures the control.
- [ ] **WPF app**: same control-level hover and click.
- [ ] **WinUI 3 app** (Settings/Calculator): same control-level hover and click.
- [ ] **Client-area empty space** in an app with no UIA control at the point: outline should be the client area, **excluding the title bar**.
- [ ] **Title bar**: outline should be the whole window; click captures the whole window including the title bar.
- [ ] **Caption button** (close/minimize): note whether the button or the whole window is outlined; decide the desired behavior.

### 7.2 Manual drag

- [ ] Press on a hovered control and drag 50 px: the result must be the dragged rectangle, not the control.
- [ ] Press on a hovered control and drag 3 px: the result should fall back to the hovered control (v21 behavior).
- [ ] Press on empty space (no hover) and drag: normal rectangle capture.
- [ ] Press on empty space and release without dragging: no capture, no selection.
- [ ] Press on a control, drag, and release back at the press point: falls back to the hovered control (sub-5 px result).
- [ ] Drag with Shift (square) and Ctrl (move-during-creation) still works.

### 7.3 Settings matrix

- [ ] `DetectControls = false`, `DetectWindows = true`: no control-level hover; client area/window only; click captures client/window.
- [ ] `DetectWindows = false`: no hover at all; manual drag works; a plain click does nothing.
- [ ] `QuickCapture = false`: click a control -> selection stays, resize nodes appear; move/resize; Enter captures.
- [ ] `QuickCapture = true`: click a control -> immediate capture; drag -> immediate capture of the dragged rect.
- [ ] `MultiRegionMode = true`: click a control -> region added and capture stays open; click another control -> second region; click inside an existing region -> edit/move it; Enter captures the union with transparent pixels outside the regions.
- [ ] `MultiRegionMode = true` forces `QuickCapture` off in the settings UI (`TaskSettingsPageBuilder.cs:506`).

### 7.4 Hover correctness and timing

- [ ] Move the cursor slowly across a toolbar: each control highlights in turn; no flicker back to the whole window.
- [ ] Move quickly across a window and stop: the final control highlights within ~100 ms; the UI never freezes.
- [ ] Move onto a control and click immediately (as fast as possible): the captured rectangle must be the control, not the window (this is the known high-risk case).
- [ ] Hover a control, wait 1 s, move 2 px within it: the control stays highlighted; no full-window flicker.
- [ ] Hover a control, then a window below it becomes active/moves: hover does not capture a stale rectangle.
- [ ] Hover a window with no UIA provider (old game, custom-rendered app): hover falls back to the client area or window; no crash and no stuck "pending" state.

### 7.5 DPI and multi-monitor

- [ ] 100%, 125%, 150%, 200% scaling: hover outline aligns with the control edges within 1 px; captured pixels match.
- [ ] Mixed-DPI setup (e.g. 100% + 150% monitors): capture on each monitor; hover and captured rectangle align.
- [ ] Monitor with negative coordinates (left/above primary): hover and capture align.
- [ ] `ActiveMonitorMode = true`: hover only within the active monitor; captured bounds are correct.

### 7.6 Edge/failure cases

- [ ] Hover an elevated app (Task Manager, an elevated console): UIA may be blocked; capture falls back to the window/client; no exception dialog.
- [ ] Hover a Chromium/Electron app (Chrome, VS Code, Teams): note whether links/buttons are detected. If only the web content is outlined, the native-child UIA refinement is missing (discrepancy #3).
- [ ] Hover a popup menu or tool window: note whether it is detected at all (the native list skips `WS_EX_TOOLWINDOW`/`WS_EX_NOACTIVATE`).
- [ ] Hover a control smaller than 5 px (splitter/separator): should not create a dead click; ideally falls back to the parent.
- [ ] The capture overlay itself is excluded: hover never selects the fullscreen overlay, and the first hover is a real app window. Confirm `TryGetPlatformHandle()` returned a non-zero handle in `OnOpened`.
- [ ] Close/cancel the capture while a UIA query is pending: no crash, no dispatcher exception, no capture.
- [ ] Right-click during `PendingHover`/`Creating`: cancels the region creation; does not capture the hover rectangle.
- [ ] Press Escape during a pending hover: cancels cleanly.
- [ ] Use touch/pen if available: press/release selects the hovered control; drag works.

### 7.7 Metadata

- [ ] Click a control inside an app: the resulting task metadata/window info names the owning top-level window, not a control handle.
- [ ] Click a client-area region: same.
- [ ] Click a title bar: same.
- [ ] Multi-region capture: window info is sensible (cursor window or selection center fallback).

---

## 8. Minimal recommended changes

1. **Preserve the native candidate for fallback.** In `UpdateHover`, keep `nativeCandidate` and only use `topLevel` to root the UIA query. Set `candidate = nativeCandidate` immediately; when the UIA result arrives, use `control ?? nativeCandidate`. This alone fixes the title-bar-inclusive hover and the UIA-null fallback.
2. **Refine native child candidates too.** Resolve the owning root (`GetAncestor(handle, GA_ROOT)`) and run UIA when the native candidate is a child that covers a large area or is a known container. Use the UIA rect only if it is smaller than the native rect and contains the point. This enables browser/WebView2 link/button hover.
3. **Warm the UIA hover before the click.** Request UIA on pointer enter/move without the 40 ms debounce (throttle to one in-flight query), and keep the last resolved control for the current point. On press, use the last resolved control; if none, use the native candidate. This avoids capturing the whole window on a fast click.
4. **Guard the async apply.** In `ApplyUiaHover`, re-check `HasValidSelection()` / `IsPointInAnyRegion()` and `_hoverCandidate` state, and cancel the pending query when a selection or interaction starts.
5. **Use UIA hit-testing or smallest-containing-child selection.** The detector already picks the smallest direct sibling; for overlapping/transparent elements, prefer `AutomationElement.FromPoint` as the primary lookup. Filter `TitleBar` descendants if strict v21 parity is desired.
6. **Add a UIA time budget.** Only one in-flight query; a watchdog that abandons a blocked query; never call UIA on the UI thread. Log timeouts at debug level.
7. **Filter sub-`MinimumSize` candidates.** If the chosen hover rectangle is smaller than 5 px, fall back to the next candidate (parent/client/window) instead of creating a dead `PendingHover`.
8. **Store the owning root handle.** Add a `RootHandle` (or resolve on demand) to `SimpleWindowInfo` so `WindowInfo` metadata does not depend on the cursor position or a later point lookup.

---

## 9. File/line index

### v21

| File | Lines | Content |
| --- | --- | --- |
| `ShareX-v21/ShareX.ScreenCaptureLib/Forms/RegionCaptureForm.cs` | 40 | `RegionCaptureForm : Form` (WinForms) |
| | 310-333 | `Prepare`: async `WindowsRectangleList` build, `DetectWindows`, `DetectControls`, ignore overlay, timeout 5000 |
| | 840-865 | `Update`: `InputManager.Update`, `ShapeManager.Update` every paint |
| | 921-1057 | `DrawShapes`: regions, effects, hover animation/dashed border, area info |
| | 1497-1524 | `UpdateRegionPath` |
| | 1526-1552 | `GetResultImage` crop |
| `ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManager.cs` | 263-266 | `Windows`, `WindowCaptureMode`, `IncludeControls` |
| | 424-450 | `form_MouseDown` / `form_MouseUp` |
| | 927-944 | `Update` -> `UpdateCurrentHoverShape` |
| | 946-984 | `StartRegionSelection` |
| | 986-1045 | `EndRegionSelection` (hover fallback + `QuickCrop`) |
| | 1298-1359 | `UpdateCurrentHoverShape` / `CheckHover` |
| | 1361-1384 | `FindSelectedWindow` / `FindSelectedWindowInfo` |
| `ShareX-v21/ShareX.ScreenCaptureLib/Helpers/WindowsRectangleList.cs` | 49-101 | `GetWindowInfoList`, timeout, z-order post-filter |
| | 104-196 | `CheckHandle`: visibility, cloaked, class ignore, tool-window skip, child enumeration, client/window entries |
| `ShareX-v21/ShareX.ScreenCaptureLib/RegionCaptureOptions.cs` | 44, 50-51 | `QuickCrop`, `DetectWindows`, `DetectControls` |
| `ShareX-v21/ShareX.ScreenCaptureLib/Shapes/BaseShape.cs` | 94, 226-241 | `IsValidShape` 5 px minimum; `OnCreating` 1x1 |
| `ShareX-v21/ShareX.ScreenCaptureLib/Helpers/InputManager.cs` | 33 | `MousePosition` screen coordinates |
| `ShareX-v21/ShareX.ScreenCaptureLib/Helpers/MouseState.cs` | 38-51 | `Control.MousePosition` / `PointToClient` |
| `ShareX-v21/ShareX.ScreenCaptureLib/Shapes/ShapeManagerMenu.cs` | 1012-1016 | QuickCrop menu toggle |
| `ShareX-v21/ShareX.ScreenCaptureLib/RegionCaptureTasks.cs` | 153-163 | Ruler forces `QuickCrop = false` |
| `ShareX-v21/ShareX.HelpersLib/Native/NativeMethods_Helpers.cs` | 274-280 | `GetClientRect` -> screen coordinates |

### current Stohs

| File | Lines | Content |
| --- | --- | --- |
| `Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionCaptureWindow.axaml.cs` | 483-538 | `OnOpened`, initial cursor, starts `LoadWindowRegionsAsync` |
| | 540-572 | `LoadWindowRegionsAsync`: `DetectWindows`, `IncludeChildWindows = DetectControls`, timeout 5000, ignore overlay, `Task.Run`, `UpdateHover` |
| | 642-750 | `OnRegionPointerPressed`: resize/move/region edit/`PendingHover`/`Creating` |
| | 752-800 | `OnRegionPointerMoved`: hover, `PendingHover` 4 px threshold, drag |
| | 802-870 | `OnRegionPointerReleased`: min-size fallback, `QuickCapture`, resize nodes |
| | 1225-1273 | `UpdateHover`: block conditions, first native candidate, client->top-level mapping, cache/UIA request |
| | 1275-1296 | `ApplyHoverCandidate`: clip, `_hoverCandidate`, `HoverRectangle` |
| | 1298-1331 | `ClearHover`, `TryGetCachedHover` (500 ms cache) |
| | 1333-1380 | `RequestUiaHover` (40 ms debounce, background task) |
| | 1382-1424 | `ApplyUiaHover` (version/interaction/4 px validation, `control ?? topLevel`) |
| | 1426-1433 | `CancelUiaHover` |
| | 1443-1461 | `SetSelection`, `SetInteraction` |
| | 1952-2018 | `Complete` (snapshot, multi-region mask, `WindowInfo`, close) |
| | 2029-2049 | `FindTopLevelWindowInfo` |
| | 2063-2073 | `HasValidSelection` |
| | 2075-2077 | `IsMultiRegionMode`, `IsQuickCapture` |
| `Stohs/Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs` | 48-161 | `FindControl`: `FromHandle`, control-view walk, depth 64, smallest-sibling selection, title bar/window filter, rect clip, window-size guard |
| | 163-185 | `IsPointInside` (`IsOffscreen`, `BoundingRectangle`) |
| | 187-202 | `PreferInteractiveAncestor` |
| | 204-227 | `IsInteractive` control type list |
| | 229-238 | `IsValid` |
| `Stohs/Stohs.ScreenCaptureLib/Helpers/WindowsRectangleList.cs` | 49-196 | Native list (same behavior as v21) |
| `Stohs/Stohs.ScreenCaptureLib/RegionCaptureOptions.cs` | 44-47 | `QuickCapture`, `MultiRegionMode`, `DetectWindows`, `DetectControls` |
| `Stohs/Stohs.ScreenCaptureLib/Presentation/RegionCapture/RegionSelectionOverlay.cs` | 183-216 | `DimAllExceptSelection`, `IsSelectionPending` |
| | 220-294 | `Render`: dimming, regions, extra hover, selection, crosshair |
| | 305-312 | `DrawAntRectangle` accent + dash |
| `Stohs/Stohs.Presentation/TaskSettings/TaskSettingsPageBuilder.cs` | 499-506, 523-532 | DetectWindows/DetectControls/QuickCapture/MultiRegion bindings and placement |
| `Stohs/TaskSettings.cs` | 399 | `RegionCaptureOptions` field on `TaskSettingsCapture` |
| `Stohs/Stohs.ScreenCaptureLib/Stohs.ScreenCaptureLib.csproj` | 10-14 | `Microsoft.WindowsDesktop.App` framework reference for UIA |

---

## Bottom line

v21's behavior is simple and synchronous: one prebuilt z-ordered HWND list, `FirstOrDefault` on the cursor point, a dashed hover outline, and `EndRegionSelection` copying the hover rectangle into a 1x1 click shape before `QuickCrop` closes. It worked for WinForms because WinForms controls are HWNDs.

Current Stohs still has the same native list, but Avalonia/WPF/WinUI/Chromium controls are not HWNDs, so the native list only finds the window/client rectangle. The UIA refinement is the correct replacement. The in-progress implementation is on the right track, but it must:

1. fall back to the **native client-area/child candidate**, not the full window;
2. warm/resolve the UIA hover before a click so fast clicks do not capture the whole window;
3. refine native child/container candidates (browsers, WebView2) as well;
4. guard the async result against selections and stale points;
5. keep UIA off the UI thread with a hard time budget.

With those changes, the old "move to highlight a window or control, click to select it" behavior returns while the Avalonia toolbar, annotations, multi-region mode, and manual drag remain intact.
