# ShareX v21.0.0 Region Capture — rendering & behavior spec

Reference: `V:\repos\ShareX-v21` (GPL-3.0). All `file:line` references below are from that tree unless prefixed with `Stohs`.
Scope: the interactive region-capture overlay only (not the image editor, not annotation tools).
Coordinate model in v21: the form is a borderless fullscreen window whose client origin is the top-left of `ScreenBounds` (the virtual desktop). All drawing is in client **physical pixels**; `ZoomFactor` is 1 outside editor mode.

---

## 1. Pens and marching ants

### 1.1 The pen set

`RegionCaptureForm.cs:157-163`

```csharp
borderPen         = new Pen(Color.Black);
borderDotPen      = new Pen(Color.White) { DashPattern = new float[] { 5, 5 } };
borderDotStaticPen= new Pen(Color.White) { DashPattern = new float[] { 5, 5 } };
infoFont          = new Font("Verdana", 9);
infoFontMedium    = new Font("Verdana", 12);
infoFontBig       = new Font("Verdana", 16, FontStyle.Bold);
markerPen         = new Pen(Color.FromArgb(200, Color.Red));
```

| Pen | Color | Width | Dash pattern | Dash offset |
| --- | --- | --- | --- | --- |
| `borderPen` | `Color.Black` (opaque) | 1 px (Pen default) | solid | n/a |
| `borderDotPen` | `Color.White` | 1 px | `{ 5, 5 }` = 5 on / 5 off | animated, see 1.3 |
| `borderDotStaticPen` | `Color.White` | 1 px | `{ 5, 5 }` | always 0 (never written) |
| `markerPen` | `rgba(255,0,0,200)` | 1 px | solid | n/a |

In GDI+, `Pen.DashPattern` values are multiples of pen width; width is 1, so the pattern is literally 5 px on / 5 px off (10 px period).

### 1.2 Geometry: every 1 px border is inset by 1 px

All rectangle borders go through `GraphicsExtensions.cs:34-45`:

```csharp
public static void DrawRectangleProper(this Graphics g, Pen pen, RectangleF rect)
{
    if (pen.Width == 1)
    {
        rect = rect.SizeOffset(-1);   // width-1, height-1 (x/y unchanged)
    }
    ...
    g.DrawRectangle(pen, rect.X, rect.Y, rect.Width, rect.Height);
}
```

`SizeOffset` is `new RectangleF(rect.X, rect.Y, rect.Width + offset, rect.Height + offset)` (`Extensions.cs:242-255`). So for an area `(x,y,w,h)` the black ring and the white dash ring are both drawn at `(x, y, w-1, h-1)`; GDI+ then paints the boundary pixels `x..x+w-1` and `y..y+h-1`. Net effect: a 1 px border on the outermost pixel ring of the area, with the right/bottom edge one pixel inside the mathematical `w/h`.

### 1.3 Dash motion (the "ants")

`RegionCaptureForm.cs:859-862` (inside `Update()`, which runs on every `OnPaint`):

```csharp
if (Options.EnableAnimations)
{
    borderDotPen.DashOffset = (float)timerStart.Elapsed.TotalSeconds * -15;
}
```

- Speed: **15 px/s**, negative sign.
- GDI+ maps line position `p` to pattern position `(p + DashOffset) mod 10`; a decreasing offset therefore moves the visible dashes **forward along the path**. `DrawRectangle`/`GraphicsPath.AddRectangle` run clockwise from the top-left, so the ants march **clockwise**.
- Period 10 px → one full dash cycle every `10 / 15 = 0.6667 s` (1.5 Hz).
- Phase origin: `timerStart` starts on the first `Update()` (`RegionCaptureForm.cs:842-845`).
- `borderDotStaticPen` is never given an offset → static dashes.
- `Options.EnableAnimations` defaults to `true` (`RegionCaptureOptions.cs:73`). When false, both the hover morph and the dash scroll stop; every border becomes static 5/5.

### 1.4 Which element uses which pen

| Element | Black underlay | White dashes | Animated? | Evidence |
| --- | --- | --- | --- | --- |
| Hovered window/control frame | `borderPen` | `borderDotPen` | **yes** | `RegionCaptureForm.cs:1001-1013` |
| Current selection (region being drawn/edited) | `borderPen` | `borderDotPen` | **yes** | `RegionCaptureForm.cs:1037`, `1087-1093` |
| All valid regions, incl. the current one (multi-region path) | `borderPen` | `borderDotStaticPen` | no | `RegionCaptureForm.cs:956-957` |
| Screen-wide cursor crosshair (4 arms) | `borderPen` | `borderDotPen` | **yes** | `RegionCaptureForm.cs:1276-1295` |
| Center crosshair (`ShowCenterCrosshair`) | `Pens.Black` + `Pens.White`, solid | — | no | `RegionCaptureForm.cs:1031-1035` |
| Snap-size markers (Alt-resize) | `markerPen` red 200 alpha | — | no | `RegionCaptureForm.cs:930-934` |

### 1.5 v21 quirk: the current selection is drawn twice

`ShapeManager.ValidRegions` includes the shape currently being created or edited, because `AddShape()` inserts it into `Shapes` immediately (`ShapeManager.cs:1140-1146`) and `Regions => Shapes.OfType<BaseRegionShape>()` (`ShapeManager.cs:153-155`). Therefore, in `DrawShapes`:

1. the "all regions" block draws the selection with **static** dashes (`RegionCaptureForm.cs:940-958`), then
2. the "selection area" block draws the same rectangle again with **animated** dashes (`RegionCaptureForm.cs:1017-1038`).

At `t = 0` both patterns coincide. As the animated offset advances, the moving dashes fill the static gaps: the border alternates between normal 5/5 dashes and an apparently **solid** white line, pulsing at 1.5 Hz. This is the real v21 selection look. The hover frame does **not** have the static underlay (the hover shape is a temporary shape that is never added to `Shapes`), so hover = clean marching ants, selection = marching ants over static ants.

---

## 2. Hover frame animation

### 2.1 The animation object

`RegionCaptureForm.cs:142-145`

```csharp
regionAnimation = new RectangleAnimation()
{
    Duration = TimeSpan.FromMilliseconds(200)
};
```

`RectangleAnimation.cs:40-63`:

```csharp
if (IsActive)
{
    base.Update();
    float amount = (float)Timer.Elapsed.Ticks / Duration.Ticks;
    amount = Math.Min(amount, 1);
    float x = MathHelpers.Lerp(FromRectangle.X, ToRectangle.X, amount);
    ...
    CurrentRectangle = new RectangleF(x, y, width, height);
    if (amount >= 1) Stop();
}
return IsActive;
```

- Duration **200 ms**, **linear**, no easing, no overshoot.
- `x`, `y`, `width`, `height` are lerped **independently** (the frame can change aspect ratio during the morph).
- `BaseAnimation.Start()` sets `IsActive = true` and restarts a `Stopwatch` (`BaseAnimation.cs:46-50`); `Stop()` stops the timer and clears `IsActive` (`52-56`).

### 2.2 Start/stop state machine

`RegionCaptureForm.cs:978-1015`:

```csharp
if (ShapeManager.IsCurrentHoverShapeValid)
{
    if (Options.EnableAnimations)
    {
        if (!ShapeManager.PreviousHoverRectangle.IsEmpty &&
            ShapeManager.CurrentHoverShape.Rectangle != ShapeManager.PreviousHoverRectangle)
        {
            if (regionAnimation.CurrentRectangle.Width > 2 && regionAnimation.CurrentRectangle.Height > 2)
                regionAnimation.FromRectangle = regionAnimation.CurrentRectangle;
            else
                regionAnimation.FromRectangle = ShapeManager.PreviousHoverRectangle;

            regionAnimation.ToRectangle = ShapeManager.CurrentHoverShape.Rectangle;
            regionAnimation.Start();
        }
        regionAnimation.Update();
    }
    ...
}
```

Rules:

1. **First hover after nothing is hovered → no animation, instant frame.** `CurrentHoverShape`'s setter stores the *old* shape's rectangle into `PreviousHoverRectangle`, or `Rectangle.Empty` when the old value was null (`ShapeManager.cs:165-189`). The `!PreviousHoverRectangle.IsEmpty` guard therefore fails on the first appearance, and the frame is drawn with `AddShapePath(hoverDrawPath, -1)` at its real rectangle (`1007-1010`).
2. **Hover A → hover B → animate 200 ms** from A to B, provided both rectangles are non-empty and differ.
3. **Interrupting an in-flight animation** (cursor moves to a third window before 200 ms): `FromRectangle` becomes the animation's current interpolated frame if it is larger than 2×2 px, otherwise the previous hover rectangle. So the motion stays continuous.
4. **Hover becomes invalid (cursor over nothing) → outline disappears instantly; no fade-out.** `CurrentHoverShape` becomes null, `PreviousHoverRectangle` becomes `Empty` (`ShapeManager.cs:180-183`). `regionAnimation.Update()` is only called inside the `IsCurrentHoverShapeValid` block, so a running animation **freezes** rather than completing.
5. **Re-appearing after a mid-animation loss**: `PreviousHoverRectangle` is empty, so no new `Start()`; but the frozen `regionAnimation.IsActive` is still true, so the draw path still uses the frozen `CurrentRectangle` for the remaining time, then snaps to the new hover rectangle. This is a 200 ms edge-case quirk of v21.
6. `Options.EnableAnimations == false` → no `Start()`, no `Update()`, and the hover is always drawn at its real rect with a static dash offset.

### 2.3 How the animated frame is drawn

`RegionCaptureForm.cs:1001-1013`:

```csharp
using (GraphicsPath hoverDrawPath = new GraphicsPath { FillMode = FillMode.Winding })
{
    if (Options.EnableAnimations && regionAnimation.IsActive &&
        regionAnimation.CurrentRectangle.Width > 2 && regionAnimation.CurrentRectangle.Height > 2)
    {
        ShapeManager.CurrentHoverShape.OnShapePathRequested(hoverDrawPath,
            regionAnimation.CurrentRectangle.SizeOffset(-1));
    }
    else
    {
        ShapeManager.CurrentHoverShape.AddShapePath(hoverDrawPath, -1);
    }

    g.DrawPath(borderPen, hoverDrawPath);
    g.DrawPath(borderDotPen, hoverDrawPath);
}
```

- The path is built by the shape itself; for a rectangle region it is `gp.AddRoundedRectangle(rect, CornerRadius)` (`RectangleRegionShape.cs:48-51`). Default `AnnotationOptions.RegionCornerRadius` is 0, so it is a plain rectangle.
- Both branches shrink width/height by 1 (the `-1` inset). During the animation the interpolated rect is also `SizeOffset(-1)`.
- The frame is **not** filled and the hovered area is **not** undimmed — see §5.
- Draw order: valid-region borders → effect/drawing/tool shapes → **hover** → **selection** → area labels → resize nodes → magnifier/info → screen crosshair (`RegionCaptureForm.cs:921-1085`).

---

## 3. Magnifier

### 3.1 Options and defaults

`RegionCaptureOptions.cs:65-69`:

```csharp
public bool ShowInfo = true;
public bool ShowMagnifier = true;
public bool UseSquareMagnifier = false;
public int MagnifierPixelCount = 15;   // Must be odd number like 11, 13, 15 etc.
public int MagnifierPixelSize = 10;
```

Hard limits (`RegionCaptureOptions.cs:36-39`):

```csharp
MagnifierPixelCountMinimum = 3;  MagnifierPixelCountMaximum = 35;
MagnifierPixelSizeMinimum  = 3;  MagnifierPixelSizeMaximum  = 30;
```

### 3.2 Size math

`RegionCaptureForm.cs:1415-1432`:

```csharp
horizontalPixelCount = (horizontalPixelCount | 1).Clamp(1, 101);   // force odd
verticalPixelCount   = (verticalPixelCount   | 1).Clamp(1, 101);
pixelSize            = pixelSize.Clamp(1, 1000);

if (horizontalPixelCount * pixelSize > ClientArea.Width ||
    verticalPixelCount   * pixelSize > ClientArea.Height)
{
    horizontalPixelCount = verticalPixelCount = 15;
    pixelSize = 10;
}

RectangleF srcRect = new RectangleF(position.X - (horizontalPixelCount / 2) - CanvasRectangle.X,
    position.Y - (verticalPixelCount / 2) - CanvasRectangle.Y,
    horizontalPixelCount, verticalPixelCount).Round();

int width  = horizontalPixelCount * pixelSize;   // 15 * 10 = 150
int height = verticalPixelCount   * pixelSize;   // 150
Bitmap bmp = new Bitmap(width - 1, height - 1);  // 149 x 149
```

- Default: 15 × 15 source pixels, 10 px per cell, **150 × 150 logical**, **149 × 149 bitmap** (one pixel short on the right/bottom).
- `horizontalPixelCount / 2` is integer division → 7. The source window is `cursor - 7 … cursor + 7`; the cursor pixel is cell index 7 (the center cell).
- If the requested size does not fit the screen, v21 silently falls back to **15 / 10** (not a clamp).

### 3.3 Bitmap sampling

`RegionCaptureForm.cs:1434-1445`:

```csharp
g.InterpolationMode = InterpolationMode.NearestNeighbor;
if (!new RectangleF(0, 0, img.Width, img.Height).Contains(srcRect))
    g.Clear(canvasBackgroundColor);          // rgba(39,39,39) in the default dark theme
g.PixelOffsetMode = PixelOffsetMode.Half;
g.DrawImage(img, new Rectangle(0, 0, width, height), srcRect, GraphicsUnit.Pixel);
g.PixelOffsetMode = PixelOffsetMode.None;
```

- Nearest-neighbor, no smoothing. `PixelOffsetMode.Half` keeps the samples on pixel centers.
- Out-of-canvas source pixels are **cleared to `canvasBackgroundColor`** (`ShareXResources.Theme.BackgroundColor`, default dark `rgb(39,39,39)`), so near a screen edge the magnifier shows a flat theme-colored band. v21 does **not** clamp/repeat edge pixels.

### 3.4 Overlays inside the magnifier bitmap

All coordinates below use `width = height = 150`, `pixelSize = 10`, `count = 15`.

**Crosshair arms** — `RegionCaptureForm.cs:1447-1453`:

```csharp
using (SolidBrush crosshairBrush = new SolidBrush(Color.FromArgb(125, Color.LightBlue)))
{
    g.FillRectangle(crosshairBrush, new Rectangle(0, (height - pixelSize) / 2, (width - pixelSize) / 2, pixelSize));                       // Left
    g.FillRectangle(crosshairBrush, new Rectangle((width + pixelSize) / 2, (height - pixelSize) / 2, (width - pixelSize) / 2, pixelSize)); // Right
    g.FillRectangle(crosshairBrush, new Rectangle((width - pixelSize) / 2, 0, pixelSize, (height - pixelSize) / 2));                       // Top
    g.FillRectangle(crosshairBrush, new Rectangle((width - pixelSize) / 2, (height + pixelSize) / 2, pixelSize, (height - pixelSize) / 2)); // Bottom
}
```

- Color: **`rgba(173,216,230,125)`** (LightBlue at **49% alpha**), 1-cell-thick arms.
- Geometry (default): left `(0,70,70,10)`, right `(80,70,70,10)`, top `(70,0,10,70)`, bottom `(70,80,10,70)`. The center `10×10` cell `(70,70)–(79,79)` is left un-tinted.

**Cell grid** — `RegionCaptureForm.cs:1455-1466`:

```csharp
using (Pen pen = new Pen(Color.FromArgb(75, Color.Black)))
{
    for (int x = 1; x < horizontalPixelCount; x++)
        g.DrawLine(pen, new Point((x * pixelSize) - 1, 0), new Point((x * pixelSize) - 1, height - 1));
    for (int y = 1; y < verticalPixelCount; y++)
        g.DrawLine(pen, new Point(0, (y * pixelSize) - 1), new Point(width - 1, (y * pixelSize) - 1));
}
```

- Color: **`rgba(0,0,0,75)`** (black at **29.4% alpha**), 1 px.
- Lines sit at `10, 20, … 140` minus 1 → pixels `9, 19, … 139` (immediately before each cell boundary).

**Center-cell outline** — `RegionCaptureForm.cs:1468-1473`:

```csharp
g.DrawRectangle(Pens.Black, ((width - pixelSize) / 2) - 1, ((height - pixelSize) / 2) - 1, pixelSize, pixelSize);
if (pixelSize >= 6)
    g.DrawRectangle(Pens.White, (width - pixelSize) / 2, (height - pixelSize) / 2, pixelSize - 2, pixelSize - 2);
```

- Default (`pixelSize = 10`): black 1 px rectangle at `(69,69,10,10)` → pixels `69..79` (11 px outer span); white 1 px rectangle at `(70,70,8,8)` → pixels `70..78` (9 px span), i.e. one pixel inside the black.
- The white inner outline is **omitted when `pixelSize < 6`**.

### 3.5 Circular vs square border

`RegionCaptureForm.cs:1355-1377`:

```csharp
if (Options.UseSquareMagnifier)
{
    g.DrawImage(magnifier, x, y + magnifierPosition, magnifier.Width, magnifier.Height);
    g.DrawRectangleProper(Pens.White, x - 1, y + magnifierPosition - 1, magnifier.Width + 2, magnifier.Height + 2);
    g.DrawRectangleProper(Pens.Black, x, y + magnifierPosition, magnifier.Width, magnifier.Height);
}
else
{
    using (GraphicsQualityManager quality = new GraphicsQualityManager(g, true))   // high quality / anti-aliased
    using (TextureBrush brush = new TextureBrush(magnifier))
    {
        brush.TranslateTransform(x, y + magnifierPosition);
        g.FillEllipse(brush, x, y + magnifierPosition, magnifier.Width, magnifier.Height);
        g.DrawEllipse(Pens.White, x - 1, y + magnifierPosition - 1, magnifier.Width + 2 - 1, magnifier.Height + 2 - 1);
        g.DrawEllipse(Pens.Black, x, y + magnifierPosition, magnifier.Width - 1, magnifier.Height - 1);
    }
}
```

- Default is **circular** (`UseSquareMagnifier = false`).
- Circular: the bitmap is clipped by an ellipse; white 1 px ellipse **outside** (150 × 150 at `x-1,y-1`), black 1 px ellipse **inside** (148 × 148 at `x,y`). Anti-aliased.
- Square: white 1 px outline 1 px outside the bitmap, black 1 px outline on the bitmap edge.
- Total footprint: 151 px (white ring included), content 149 px.

### 3.6 Placement, cursor offset, gap, flip

`RegionCaptureForm.cs:1299-1412`:

```csharp
int cursorOffsetX = 10, cursorOffsetY = 10, itemGap = 10, itemCount = 0;
...
magnifier = Magnifier(Canvas, ScaledClientMousePosition, Options.MagnifierPixelCount,
    Options.MagnifierPixelCount, Options.MagnifierPixelSize);
totalSize.Width  = Math.Max(totalSize.Width, magnifier.Width);   // 149
totalSize.Height += magnifier.Height;                            // 149

int infoTextPadding = 3;
if (Options.ShowInfo)
{
    if (itemCount > 0) totalSize.Height += itemGap;              // +10
    infoTextPosition = totalSize.Height;
    ...
    infoTextRect.Size = new Size(textSize.Width + 6, textSize.Height + 6);
    totalSize.Width = Math.Max(totalSize.Width, infoTextRect.Width);
    totalSize.Height += infoTextRect.Height;
}

Point mousePos = InputManager.ClientMousePosition;
Rectangle activeScreenClientRect = RectangleToClient(CaptureHelpers.GetActiveScreenBounds());
int x = mousePos.X + cursorOffsetX;
if (x + totalSize.Width > activeScreenClientRect.Right)
    x = mousePos.X - cursorOffsetX - totalSize.Width;
int y = mousePos.Y + cursorOffsetY;
if (y + totalSize.Height > activeScreenClientRect.Bottom)
    y = mousePos.Y - cursorOffsetY - totalSize.Height;
```

- Offset from the cursor: **+10 px, +10 px** (physical pixels).
- Gap between magnifier bottom and info text top: **10 px**.
- The magnifier + info text form one vertical stack; `totalSize.Width` is the **max** of the two widths (not the sum), and the info text is centered under the widest item:
  `infoTextRect.X = x + (totalSize.Width / 2) - (infoTextRect.Width / 2)` (`1405`).
- Flip is independent per axis and based on the **active monitor's** client rect; v21 does not additionally clamp to the screen (the flip formula is the only correction).
- If `ShowMagnifier` is false and `ShowInfo` true, the text is the only item and starts at `y = mouse.Y + 10` with no gap.

### 3.7 Mouse-wheel zoom

`ShapeManager.cs:508-540`:

```csharp
if (e.Delta > 0)
{
    if (Options.ShowMagnifier)
        Options.MagnifierPixelCount = Math.Min(Options.MagnifierPixelCount + 2, MagnifierPixelCountMaximum);
    else
        Options.ShowMagnifier = true;
}
else if (e.Delta < 0)
{
    int magnifierPixelCount = Options.MagnifierPixelCount - 2;
    if (magnifierPixelCount < MagnifierPixelCountMinimum)
    {
        magnifierPixelCount = MagnifierPixelCountMinimum;
        Options.ShowMagnifier = false;      // hides the magnifier at the minimum
    }
    Options.MagnifierPixelCount = magnifierPixelCount;
}
```

- Wheel **up** = more source pixels at a fixed 10 px cell → **larger magnifier** (zoomed out).
- Wheel **down** = fewer source pixels → **smaller magnifier** (zoomed in); at the minimum it **hides the magnifier**.
- Count changes by 2, range 3…35; `Magnifier()` forces odd values.
- `MagnifierPixelSize` is not changed by the wheel.

---

## 4. Info text

### 4.1 Area label ("X: … Y: … W: … H: …")

Format string (`Resources.resx:333-334`):

```xml
<data name="RectangleRegion_GetAreaText_Area" xml:space="preserve">
  <value>X: {0} Y: {1} W: {2} H: {3}</value>
```

`RegionCaptureForm.cs:1217-1234`:

```csharp
Rectangle area = rect.Round();
return string.Format(Resources.RectangleRegion_GetAreaText_Area, area.X, area.Y, area.Width, area.Height);
```

- Coordinates are **form client coordinates** (virtual-desktop-relative in region capture), not absolute screen coordinates.
- `Rectangle.Round()` = banker's rounding of all four values.

Placement (`RegionCaptureForm.cs:1155-1179`):

```csharp
int offset = 6;
int backgroundPadding = 3;
Size textSize = g.MeasureString(text, infoFont).ToSize();   // Verdana 9

if (area.Y - offset - textSize.Height - (backgroundPadding * 2) < ClientArea.Y)
    textPos = new PointF(area.X + offset + backgroundPadding, area.Y + offset + backgroundPadding);   // inside
else
    textPos = new PointF(area.X + backgroundPadding, area.Y - offset - backgroundPadding - textSize.Height); // above

if (textPos.X + textSize.Width + backgroundPadding >= ClientArea.Width)
    textPos.X = ClientArea.Width - textSize.Width - backgroundPadding;

RectangleF backgroundRect = new RectangleF(textPos.X - backgroundPadding, textPos.Y - backgroundPadding,
    textSize.Width + (backgroundPadding * 2), textSize.Height + (backgroundPadding * 2));
DrawInfoText(g, text, backgroundRect, infoFont, backgroundPadding);
```

- Preferred: **above** the area, left edge flush with `area.X`, text top at `area.Y - 9 - textHeight`; the visible box bottom sits **6 px above** `area.Y` (`backgroundRect.Y = area.Y - 12 - textHeight`, height `textHeight + 6`).
- If there is no room above the **client area** top: **inside** the area's top-left, text at `area.X + 9, area.Y + 9`; visible box at `area.X + 6, area.Y + 6`.
- Right-edge correction: `textPos.X = ClientArea.Width - textWidth - 3` when the label would cross the client right edge.
- One label is drawn for **every** valid region, plus the hover area if it is not already in that list (`RegionCaptureForm.cs:1041-1057`).

### 4.2 Pointer info text

`RegionCaptureForm.cs:1236-1263`:

```csharp
return $"X: {CurrentPosition.X} Y: {CurrentPosition.Y}";        // normal region capture
```

- `CurrentPosition = InputManager.MousePosition` → **absolute screen coordinates**.
- `UseCustomInfoText` → `CodeMenuEntryPixelInfo.Parse(Options.CustomInfoText, color, CurrentPosition)`.
- Screen-color-picker mode → `RectangleRegion_GetColorPickerText`:

```text
RGB: {0}, {1}, {2}
Hex: {3}
X: {4} Y: {5}
```

and a color swatch is prepended inside the box (`RegionCaptureForm.cs:1382-1401`).

Placement: same stack as the magnifier; `infoTextRect` is `textSize + 6` in both dimensions, top = `y + infoTextPosition` (i.e. magnifier height + 10 when the magnifier is shown), horizontally centered under `totalSize.Width` (`RegionCaptureForm.cs:1405`).

### 4.3 Label / info-box styling

`RegionCaptureForm.cs:165-178` (default `ShareXTheme.DarkTheme`, `ShareXTheme.cs:157-174`):

```csharp
textColor            = Color.FromArgb(231, 233, 234);
textShadowColor      = Color.FromArgb(31, 31, 31);
textBackgroundColor  = Color.FromArgb(200, 39, 39, 39);
textOuterBorderColor = Color.FromArgb(200, 31, 31, 31);   // SeparatorDark
textInnerBorderColor = Color.FromArgb(200, 44, 44, 44);   // SeparatorLight
```

`RegionCaptureForm.cs:1145-1153`:

```csharp
g.FillRectangle(backgroundBrush, rect.Offset(-2));            // fill = rect inset 2 px
g.DrawRectangleProper(innerBorderPen, rect.Offset(-1));       // rgba(44,44,44,200), 1 px, inset 1 px
g.DrawRectangleProper(outerBorderPen, rect);                  // rgba(31,31,31,200), 1 px, on the rect edge
g.DrawTextWithShadow(text, rect.LocationOffset(padding, padding).Location, font, textBrush, textShadowBrush);
```

Note `Offset` with a negative value **insets**: `new RectangleF(rect.X - offset, rect.Y - offset, rect.Width + offset*2, rect.Height + offset*2)` (`Extensions.cs:197-200`), so `Offset(-1)` is `x+1, y+1, w-2, h-2`.

- Font: **Verdana 9** (`infoFont`, `RegionCaptureForm.cs:160`).
- Text shadow: same text drawn at **+1, +1 px** in `rgba(31,31,31)` (`GraphicsExtensions.cs:244-253`).
- Box geometry for a `rect` of `w × h`: outer 1 px `rgba(31,31,31,200)` ring on the `rect` edge, then a 1 px `rgba(44,44,44,200)` ring at `rect+1`, then the `rgba(39,39,39,200)` fill from `rect+2`; the text starts 3 px from the box edge. Total box size = `rect` (text + 6 px for both the area label and the pointer info text).
- Square corners, 3 px text padding (`backgroundPadding`), no rounding.

---

## 5. Dimming / background

`RegionCaptureForm.cs:392-408`:

```csharp
else if (Options.BackgroundDimStrength > 0)
{
    DimmedCanvas = (Bitmap)Canvas.Clone();
    int alpha = (int)Math.Round(255 * (Options.BackgroundDimStrength / 100f));
    using (Graphics g = Graphics.FromImage(DimmedCanvas))
    using (Brush brush = new SolidBrush(Color.FromArgb(alpha, Color.Black)))
    {
        g.FillRectangle(brush, 0, 0, DimmedCanvas.Width, DimmedCanvas.Height);
        backgroundBrush = new TextureBrush(DimmedCanvas) { WrapMode = WrapMode.Clamp };
    }
    backgroundHighlightBrush = new TextureBrush(Canvas) { WrapMode = WrapMode.Clamp };
}
```

- `BackgroundDimStrength` default **20** (`RegionCaptureOptions.cs:54`) → alpha `round(255 * 0.20) = 51` (20 % black).
- The dimmed copy is the *whole* canvas; there is no separate overlay rectangle.
- **Selection highlight** — `RegionCaptureForm.cs:946-954`:

```csharp
if (!IsEditorMode && Options.BackgroundDimStrength > 0 && backgroundHighlightBrush != null)
{
    using (Region region = new Region(regionDrawPath))
    {
        g.Clip = region;
        g.FillRectangle(backgroundHighlightBrush, ClientArea);   // undimmed original pixels
        g.ResetClip();
    }
}
```

  The undimmed area is exactly `regionDrawPath` = every **valid region** (`UpdateRegionPath`, `RegionCaptureForm.cs:1497-1524`), built with `AddShapePath(..., -1)`, i.e. 1 px smaller on the right/bottom (the same `SizeOffset(-1)` inset as the border). The current selection is included because it is a valid region (§1.5).
- **The hover area is never undimmed.** Hover is only outlined (`RegionCaptureForm.cs:979-1014`). This is a core part of the v21 look: the candidate window stays at 20 % black while its white ants move over it.
- There is no translucent fill on the selection in region-capture mode. (Ruler mode is the only mode with a fill: `Color.FromArgb(50,255,255,255)`, `RegionCaptureForm.cs:1020-1025`.)
- `BackgroundDimStrength == 0` → no dimmed canvas, no highlight brush, no dimming at all.

---

## 6. Input and selection behavior

### 6.1 Click-to-select and the drag threshold

v21 has no explicit pixel threshold; the threshold emerges from `MinimumSize`:

- `BaseShape.IsValidShape => !Rectangle.IsEmpty && Width >= Options.MinimumSize && Height >= Options.MinimumSize` (`BaseShape.cs:94`), `MinimumSize = 5` (`RegionCaptureOptions.cs:35`).
- Mouse down (`ShapeManager.cs:424-432`) → `StartRegionSelection()`; with no shape under the cursor it creates a new region shape and sets `IsCreating = true` (`ShapeManager.cs:976-983`).
- `OnCreating` starts the shape at the cursor with size **1 × 1** (`BaseShape.cs:226-241`).
- Mouse up → `EndRegionSelection()` (`ShapeManager.cs:986-1045`):

```csharp
if (!shape.IsValidShape)
{
    shape.Rectangle = Rectangle.Empty;
    UpdateCurrentHoverShape();
    if (IsCurrentHoverShapeValid)
        shape.Rectangle = CurrentHoverShape.Rectangle;
    else
        DeleteCurrentShape();
}
```

So a click (or a pointer travel shorter than 4 px) on a window/control selects that window/control's rectangle. A drag of ≥ 4 px on both axes creates a free region. `CaptureHelpers.CreateRectangle` adds +1 to each dimension (`CaptureHelpers.cs:207-232`), so a 4 px pointer travel is already 5 px wide and counts as a real drag.

- Hover detection itself is immediate: `ShapeManager.Update()` → `UpdateCurrentHoverShape()` runs on every paint (`ShapeManager.cs:927-944`), so the outline follows the cursor with no debounce.
- Hover is suspended while `IsCursorOnObject || IsCreating || IsMoving || IsResizing` (`ShapeManager.cs:1305`). After a selection is released (non-quick mode), hover resumes and is shown **in addition to** the existing selection.

### 6.2 QuickCrop

`ShapeManager.cs:1015-1021`:

```csharp
if (Options.QuickCrop && IsCurrentShapeTypeRegion)
{
    Form.UpdateRegionPath();
    Form.CloseWindow(RegionResult.Region);
}
```

- `QuickCrop = true` by default (`RegionCaptureOptions.cs:44`).
- On release of a valid region, v21 immediately closes with `RegionResult.Region`; the user never sees resize nodes or a persistent selection.
- With `QuickCrop = false`, the selection stays editable (9 custom resize nodes, `CustomNodeImage = Resources.CircleNode`, `RegionCaptureForm.cs:91`), and multi-region is possible.

### 6.3 Title bar and window vs client-area hover

The native list (`WindowsRectangleList.cs:104-196`) adds, per top-level window, in this order:

1. child HWNDs (only when `IncludeChildWindows`, i.e. `DetectControls`), each clipped to the parent window rectangle (`171-181`);
2. a **client-area** entry `new SimpleWindowInfo(handle, clientRect)` when `clientRect != windowRect` (`183-191`), where `NativeMethods.GetClientRect` converts the client rect to **screen coordinates** (`NativeMethods_Helpers.cs:274-280`);
3. the **window** entry with `Rectangle = CaptureHelpers.GetWindowRectangle(handle)` (DWM extended frame bounds, `CaptureHelpers.cs:320-340`).

`FindSelectedWindow()` takes the **first** rectangle containing the mouse (`ShapeManager.cs:1361-1369`). Consequences:

- Over a child control → the control's rectangle (smallest, added first).
- Over the client area of a normal window → the **client-area** entry wins over the window entry, so the title bar and borders are excluded.
- Over the title bar / non-client frame → only the window entry matches → the **whole window including the title bar** is outlined.
- `UiAutomationControlDetector`-style non-HWND controls do not exist in v21; only real HWNDs are detected.

The overlay form itself is borderless and topmost (`FormBorderStyle.None`, `Bounds = ScreenBounds`, `TopMost = true` outside DEBUG, `RegionCaptureForm.cs:199-207`); its `Text` is `"ShareX - Region capture"` but no title bar is ever visible.

### 6.4 Multi-region

- `Ctrl` while dragging moves the region being created (`ShapeManager.cs:572-587`, `BaseShape.OnCreating`), rather than adding a new one.
- Multiple regions are kept in `Shapes`; all valid ones are outlined with the **static** dash pen and undimmed; the current one is also drawn with the **animated** pen (§1.5).
- Double-click with a region tool and at least one valid region closes with `RegionResult.Region` (`ShapeManager.cs:492-506`).
- Enter closes with `RegionResult.Region` after starting/ending a region selection (`RegionCaptureForm.cs:643-650`); Space = fullscreen; `~` = active monitor; `0-9` = monitor index (`RegionCaptureForm.cs:638-691`).

### 6.5 Other mouse behavior

- Right click while creating: delete the current shape and end selection; otherwise close the capture (`ShapeManager.cs:451-470`).
- Middle click: swap tool type (default `RegionCaptureActionMiddleClick = SwapToolType`, `RegionCaptureOptions.cs:47`).
- X1 = fullscreen, X2 = active monitor (defaults, `RegionCaptureOptions.cs:48-49`).

---

## 7. Current Stohs implementation vs the v21 spec

Snapshot: **2026-11-07 11:05**. `RegionCaptureWindow.axaml.cs` is being edited concurrently and changed several times while this spec was written; its line numbers were accurate when read. If a line no longer matches, grep for the quoted expression or method name (given in the table). `RegionSelectionOverlay.cs`, `MagnifierPixelGrid.cs` and `RegionCaptureOptions.cs` were stable during the final pass.

Severity: **High** = visibly different in the default capture flow; **Medium** = different in a common mode/setting; **Low** = subtle or edge-case.

| # | Sev. | Area | v21 (evidence) | Stohs now (evidence) | Effect |
| --- | --- | --- | --- | --- | --- |
| 1 | **High** | Hover dimming | Hover is only outlined; the hovered window stays dimmed; only valid regions are undimmed (`RegionCaptureForm.cs:946-954`, `979-1014`) | `DimAllExceptSelection` defaults to `false` (`RegionCaptureOptions.cs:50`), and `undimmed = active`, where `active` is the hover when there is no selection (`RegionSelectionOverlay.cs:304`) | Hovering a window makes it **pop bright** instead of staying dimmed. Set `DimAllExceptSelection = true` to match v21. |
| 2 | **Medium** | Hover while a selection exists | Hover is independent of selection; it is only blocked while creating/moving/resizing (`ShapeManager.cs:1305`, `1298-1359`; `RegionCaptureForm.cs:979-1015`) | `hoverBlocked = IsMultiRegionMode ? IsPointInAnyRegion(point) : HasValidSelection()` (`UpdateHover`, `RegionCaptureWindow.axaml.cs:1330-1333`) | In single-region non-quick mode you cannot preview the next window after making a selection; v21 can. Multi-region is already closer (hover allowed outside regions). |
| 3 | **Medium** | Wheel vs magnifier size | Up: `count += 2` (max 35) at fixed 10 px cell → the magnifier grows from 150 px; Down: `count -= 2`, hides at < 3 (`ShapeManager.cs:508-540`, `1430-1432`) | Direction and hide now match (`OnRegionPointerWheelChanged`, `RegionCaptureWindow.axaml.cs:993-1029`), but `MagnifierSize` stays fixed at 150 DIP (`ApplyMagnifierShape`, `404-447`) and the count is capped to that box (`NormalizeMagnifierPixelCount`, `2047-2072`) | Wheel up shows more source pixels as **smaller cells in the same 150 px box**; v21 makes the box bigger (150 → 350 px). |
| 4 | **Medium** | Area labels | A label for **every** valid region, plus the hover area if not already listed (`RegionCaptureForm.cs:1041-1057`) | Only one label: selection, else hover (`UpdateSelectionInfo`, `RegionCaptureWindow.axaml.cs:2074-2141`) | Multi-region mode shows one label instead of N+1. |
| 5 | **Medium** | Magnifier out-of-bounds pixels | Clears the out-of-canvas part to `canvasBackgroundColor` rgb(39,39,39) (`RegionCaptureForm.cs:1438-1441`) | Clamps source coordinates to the image edge (`UpdateMagnifier`, `RegionCaptureWindow.axaml.cs:1989, 1993`) | Near screen edges v21 shows a flat theme-colored band; Stohs repeats/stretches the edge pixels. |
| 6 | **Medium** | `ShowCenterCrosshair` default | `false` (`RegionCaptureOptions.cs:70`) | `true` (`RegionCaptureOptions.cs:66`) | New installs show a center crosshair that v21 does not. |
| 7 | **Medium** | DPI units | Magnifier is 150 **physical** px with 10 px cells; cursor offset is 10 physical px (`RegionCaptureForm.cs:1301, 1430-1432`) | Magnifier is 150 **DIP** (`ApplyMagnifierShape`, `RegionCaptureWindow.axaml.cs:404-447`) and offset is 10 DIP (`UpdateHud`, `1922`) | At 150 % scaling the magnifier is 225 physical px with 15 px cells and sits 15 px from the cursor. The overlay border itself is correctly 1 physical px because of the `1/RenderScaling` transform (`~2470`). |
| 8 | **Medium** | `EnableAnimations` option | Exists, default true; gates both the hover morph and the dash scroll (`RegionCaptureOptions.cs:73`, `RegionCaptureForm.cs:859-862, 981`) | No option in `RegionCaptureOptions`; `RegionSelectionOverlay.AnimationsEnabled` is never assigned (only declared at `RegionSelectionOverlay.cs:138`) | Users cannot turn off the ants/morph; the setting page has no equivalent. |
| 9 | Low | Area/pointer label styling | Verdana 9, square, 200-alpha theme box, two 1 px borders, 1 px text shadow (`160, 165-178, 1145-1153`) | FontSize 12 SemiBold, `CornerRadius=5`, 7/4 padding, theme border, no shadow (`RegionCaptureWindow.axaml:103-125`) | Deliberate "modern Stohs" styling; visually different from v21. |
| 10 | Low | Cursor-crosshair arm visibility | Arm is drawn only when its length is **> 10 px** (`RegionCaptureForm.cs:1274-1296`) | Drawn whenever `end > start` (`RegionSelectionOverlay.cs:517-526`) | Stohs draws short stubs near screen edges where v21 draws nothing. |
| 11 | Low | Pending click outline | Mouse-down clears the hover and creates an invisible 1×1 shape; nothing is outlined until release (`ShapeManager.cs:976-983`, `1305`) | Press on hover → `SetSelection(hover)` + `PendingHover`, so the window stays outlined (`OnRegionPointerPressed`, `RegionCaptureWindow.axaml.cs:781-783`; `SetInteraction`, `1794`) | A click shows an outline during the press in Stohs; v21 shows none. |
| 12 | Low | Hover animation after an invalid hover | Frozen `regionAnimation` can draw the new hover at the old rect for the remainder of the 200 ms (`RegionCaptureForm.cs:998-1013`) | Hover reset clears `_hoverDisplayRectangle`, so the next hover is instant (`RegionSelectionOverlay.cs:111-128`) | 200 ms edge case; Stohs is arguably better. |
| 13 | Low | Hover morph source | From `PreviousHoverRectangle`, but from the live `CurrentRectangle` when it is > 2×2 (`983-995`) | Always from `_hoverDisplayRectangle` (`124`) | Practically identical; differs only for tiny (< 3 px) frames. |
| 14 | Low | Magnifier bitmap size | 149 × 149 bitmap drawn at 150 × 150, so the right/bottom arm is 1 px short (`1430-1432, 1361`) | 150 × 150 content; right/bottom arm is full length (`ApplyMagnifierShape`, `RegionCaptureWindow.axaml.cs:404-447`) | 1 px difference in the crosshair arms. |
| 15 | Low | Label z-order | Area label is drawn before the magnifier, so the magnifier covers it (`RegionCaptureForm.cs:1041-1066`) | `SelectionInfoPanel` is declared after `MagnifierPanel`, so the label covers the magnifier (`RegionCaptureWindow.axaml:74-125`) | Only matters when the label and HUD overlap. |
| 16 | Low | "Above vs inside" test | Compares against the **client area** top (`ClientArea.Y`, `1162`) | Compares against the **monitor** top (`UpdateSelectionInfo`, `RegionCaptureWindow.axaml.cs:2121`) | A region at the top of a secondary monitor gets an inside label in Stohs but an above label (possibly on the adjacent monitor) in v21. |
| 17 | Low | Magnifier-info stack width/alignment | Gap 10 px; stack width = max(magnifier 149, text); magnifier left-aligned when the text is wider (`1309-1337, 1405`) | `StackPanel Spacing=10` (`RegionCaptureWindow.axaml:74-76`); both children centered; stack width = max(152, text) | Gap matches; alignment differs only when the info text is wider than the magnifier. |

> **Intentional modern-UI choice:** hover dimming remains governed by Stohs'
> existing `DimAllExceptSelection` setting. The default `false` keeps the modern
> bright hover; set it to `true` for the exact v21 dimmed-hover look. It was not
> forced because the request also says to keep the modern Stohs UI and settings.

Not counted as mismatches (intentional/neutral):

- **Fixed in the current snapshot** (they matched v21 by the 11:05 snapshot): magnifier crosshair alpha (no `PushOpacity`; `MagnifierPixelGrid.cs:95-98`), selection static-dash underlay (`RegionSelectionOverlay.cs:350-396`), per-edge dash restart (now one `DrawRectangle` per ring), area-label client coordinates (`UpdateSelectionInfo`, `RegionCaptureWindow.axaml.cs:2085-2089`), area-label X above the area (`2117-2122`), white center-cell outline gated on `pixelSize >= 6` (`MagnifierPixelGrid.cs:129-141`), and wheel direction/hide (`OnRegionPointerWheelChanged`, `993-1029`).
- Stohs uses UI Automation to refine HWND detection (`UiAutomationControlDetector.cs`), so it can highlight non-HWND controls (Avalonia/WPF/WinUI) that v21 cannot see. The title-bar rule is explicitly preserved (`RegionCaptureWindow.axaml.cs:1359-1372`), and the native list is byte-identical to v21 (`WindowsRectangleList.cs` diff: namespace/using only).
- Stohs uses a `DispatcherTimer` at 16 ms instead of v21's 100 FPS paint loop; both are above the 200 ms animation's sampling needs.
- Stohs' `GetAntRectangle` adds 0.5 to x/y and subtracts 1 from w/h (`RegionSelectionOverlay.cs:373-380`), which reproduces GDI+'s `DrawRectangleProper` pixel ring exactly.
- The dash offset is normalized modulo 10 (`RegionSelectionOverlay.cs:404-410`); this is equivalent to v21's unbounded negative offset for a 10 px period.

---

## 8. Visual test checklist

Run at 100 % DPI first, then at 150 %, then on a secondary monitor with a negative origin.

**Border / ants**

- [ ] Hover a window: 1 px black line with white 5 on / 5 off dashes; no fill, no brightening of the window.
- [ ] Watch a single dash for 0.667 s: it travels 10 px (one period) clockwise; 15 px in 1 s.
- [ ] All four corners: dashes flow around the corner without a restart (v21 and the current Stohs both use one closed path per ring).
- [ ] Drag a region ≥ 5×5 px: the border is static + animated dashes in v21, so the gaps periodically close (pulse at 1.5 Hz).
- [ ] Multi-region: previous regions use static dashes, the current one animated.
- [ ] Turn animations off (v21): dashes stop, hover frame jumps instantly.

**Hover animation**

- [ ] Move the cursor from window A to window B: the frame morphs over exactly 200 ms, linear, no bounce; at 100 ms it is halfway in x/y/w/h.
- [ ] Hover the first window after launch: the frame appears instantly, not growing from 0×0.
- [ ] Move onto empty desktop: the outline disappears instantly (no fade).
- [ ] Move A → B → C quickly: the second morph starts from the currently displayed frame, not from A.
- [ ] Hover a button/menu item inside a window: the control rectangle is outlined, not the whole window.
- [ ] Hover the title bar: the whole window (including the title bar) is outlined, never a caption button.
- [ ] Hover the client area: the client rectangle is outlined (title bar excluded) in v21.
- [ ] After releasing a selection with QuickCrop off, hover another window: v21 still shows the hover outline.

**Magnifier**

- [ ] 15 × 15 cells, 10 px each, 150 px overall, nearest-neighbor (no blur).
- [ ] Cursor pixel is the center cell; the four arms are one cell thick and leave the center cell clear.
- [ ] Arms: light blue at ~49 % alpha (not ~14 %).
- [ ] Grid: 1 px black at ~29 % alpha on every cell boundary.
- [ ] Center cell: 1 px black outline and a 1 px white outline one pixel inside (white omitted below 6 px cells).
- [ ] Circular border by default; square with `UseSquareMagnifier`; 1 px white outside, 1 px black inside.
- [ ] 10 px right/down from the cursor; flips left/up at the monitor edges; 10 px gap to the info text.
- [ ] At a screen edge the out-of-canvas part is a flat theme-color band (rgb 39,39,39), not stretched edge pixels.
- [ ] Wheel up = bigger magnifier (more pixels at 10 px); wheel down = smaller; at the minimum the magnifier hides.

**Info text**

- [ ] Pointer: `X: <screenX> Y: <screenY>`, Verdana 9, dark translucent box, 1 px dark outer + 1 px light inner border, 1 px shadow.
- [ ] Area: `X: n Y: n W: n H: n`, above the area, left edge flush with the area, 6 px above it; inside the top-left when there is no room above.
- [ ] Multi-region: one label per region + one for the hover.
- [ ] Custom info text: `$x/$y/$r/$g/$b/$hex/$HEX/$n` expand correctly.

**Dimming / selection**

- [ ] Background is 20 % black everywhere except valid regions.
- [ ] Hover stays dimmed; only the outline moves.
- [ ] The selection is shown at full brightness with no tint/fill.
- [ ] `BackgroundDimStrength = 0`: no dimming at all.

**Input**

- [ ] Click a window: capture exactly that window's rectangle (client area if clicked inside the client area).
- [ ] Click a control: capture the control's rectangle.
- [ ] Drag 3 px: treated as a click/window select (4 px result is below the 5 px minimum); drag 4 px: a 5×5 region.
- [ ] QuickCrop on: release captures immediately; QuickCrop off: selection stays with resize nodes.
- [ ] Enter = region, Space = fullscreen, `~` = active monitor, `0-9` = monitor N.
- [ ] Right click during a drag cancels the drag; right click otherwise closes.
