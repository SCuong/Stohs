using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

/// <summary>
/// Image analysis helpers for the region capture smoke test. This file is compiled by
/// Add-Type from region-capture-smoke.ps1 and must stay compatible with the C# compiler
/// that ships with Windows PowerShell 5.1 (C# 5).
/// </summary>
public static class RegionCaptureVisualChecks
{
    public sealed class BorderBandDiff
    {
        public int Total;
        public int Changed;
        public int ChangedLeft;
        public int ChangedRight;
        public int ChangedTop;
        public int ChangedBottom;
        public int ChangedEdges;
        public int MaxDelta;
    }

    public sealed class EdgeResult
    {
        public bool Found;
        public int Position;
        public int RunLength;
        public int Transitions;
    }

    public sealed class DetectedBorder
    {
        public EdgeResult Left = new EdgeResult();
        public EdgeResult Top = new EdgeResult();
        public EdgeResult Right = new EdgeResult();
        public EdgeResult Bottom = new EdgeResult();
        public bool Complete;
    }

    public sealed class MagnifierDetection
    {
        public bool Found;
        public int CenterX;
        public int CenterY;
        public int Radius;
        public int Score;
        public int SampleCount;
    }

    public sealed class DiffComponent
    {
        public int Area;
        public double CentroidX;
        public double CentroidY;
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    private sealed class ImageData
    {
        public readonly int Width;
        public readonly int Height;
        public readonly int[] Pixels;

        public ImageData(int width, int height, int[] pixels)
        {
            Width = width;
            Height = height;
            Pixels = pixels;
        }

        public int Get(int x, int y)
        {
            if (x < 0 || y < 0 || x >= Width || y >= Height)
            {
                return unchecked((int)0xFF000000);
            }

            return Pixels[y * Width + x];
        }
    }

    private static ImageData Load(Bitmap source)
    {
        int width = source.Width;
        int height = source.Height;
        int[] pixels = new int[width * height];
        Bitmap working = source;
        bool disposeWorking = false;

        if (source.PixelFormat != PixelFormat.Format32bppArgb)
        {
            // Clone preserves the exact pixels. Do not use Graphics.DrawImageUnscaled
            // here: the source and destination DPI can differ (for example 120 vs 96),
            // which silently resamples high-contrast edges such as the magnifier ring.
            working = source.Clone(new Rectangle(0, 0, width, height), PixelFormat.Format32bppArgb);
            disposeWorking = true;
        }

        try
        {
            BitmapData data = working.LockBits(
                new Rectangle(0, 0, width, height),
                ImageLockMode.ReadOnly,
                PixelFormat.Format32bppArgb);

            try
            {
                for (int y = 0; y < height; y++)
                {
                    Marshal.Copy(IntPtr.Add(data.Scan0, y * data.Stride), pixels, y * width, width);
                }
            }
            finally
            {
                working.UnlockBits(data);
            }
        }
        finally
        {
            if (disposeWorking)
            {
                working.Dispose();
            }
        }

        return new ImageData(width, height, pixels);
    }

    private static int ColorDelta(int first, int second)
    {
        int firstR = (first >> 16) & 0xFF;
        int firstG = (first >> 8) & 0xFF;
        int firstB = first & 0xFF;
        int secondR = (second >> 16) & 0xFF;
        int secondG = (second >> 8) & 0xFF;
        int secondB = second & 0xFF;

        return Math.Abs(firstR - secondR) +
            Math.Abs(firstG - secondG) +
            Math.Abs(firstB - secondB);
    }

    /// <summary>
    /// Compares a narrow band around a rectangle perimeter in two frames. The band is
    /// sampled on both sides of each edge so a one-pixel UIA/rendering offset still hits
    /// the animated border.
    /// </summary>
    public static BorderBandDiff CompareBorderBand(
        Bitmap first,
        Bitmap second,
        int left,
        int top,
        int right,
        int bottom,
        int band,
        int threshold)
    {
        ImageData firstImage = Load(first);
        ImageData secondImage = Load(second);
        BorderBandDiff result = new BorderBandDiff();

        for (int x = left; x <= right; x++)
        {
            for (int offset = -band; offset <= band; offset++)
            {
                CompareSample(firstImage, secondImage, x, top + offset, threshold, result, 0);
                CompareSample(firstImage, secondImage, x, bottom + offset, threshold, result, 1);
            }
        }

        for (int y = top; y <= bottom; y++)
        {
            for (int offset = -band; offset <= band; offset++)
            {
                CompareSample(firstImage, secondImage, left + offset, y, threshold, result, 2);
                CompareSample(firstImage, secondImage, right + offset, y, threshold, result, 3);
            }
        }

        result.ChangedEdges =
            (result.ChangedTop >= 3 ? 1 : 0) +
            (result.ChangedBottom >= 3 ? 1 : 0) +
            (result.ChangedLeft >= 3 ? 1 : 0) +
            (result.ChangedRight >= 3 ? 1 : 0);

        return result;
    }

    private static void CompareSample(
        ImageData first,
        ImageData second,
        int x,
        int y,
        int threshold,
        BorderBandDiff result,
        int edge)
    {
        if (x < 0 || y < 0 || x >= first.Width || y >= first.Height ||
            x >= second.Width || y >= second.Height)
        {
            return;
        }

        int delta = ColorDelta(first.Get(x, y), second.Get(x, y));
        result.Total++;

        if (delta >= threshold)
        {
            result.Changed++;

            if (edge == 0)
            {
                result.ChangedTop++;
            }
            else if (edge == 1)
            {
                result.ChangedBottom++;
            }
            else if (edge == 2)
            {
                result.ChangedLeft++;
            }
            else
            {
                result.ChangedRight++;
            }
        }

        if (delta > result.MaxDelta)
        {
            result.MaxDelta = delta;
        }
    }

    /// <summary>
    /// Finds the hover rectangle in a frame by looking for the black solid + white dashed
    /// border line between the old and new UIA rectangles. Each edge is scored by its
    /// longest run of black/white pixels and the number of black/white transitions (the
    /// 5/5 dash pattern), which rejects ordinary window/text edges.
    /// </summary>
    public static DetectedBorder DetectHoverRectangle(
        Bitmap frame,
        int oldLeft,
        int oldTop,
        int oldRight,
        int oldBottom,
        int newLeft,
        int newTop,
        int newRight,
        int newBottom,
        int excludeLeft,
        int excludeTop,
        int excludeRight,
        int excludeBottom,
        int corridor,
        int minRun)
    {
        ImageData image = Load(frame);
        DetectedBorder result = new DetectedBorder();

        int spanTop = Math.Min(oldTop, newTop);
        int spanBottom = Math.Max(oldBottom, newBottom);
        int spanLeft = Math.Min(oldLeft, newLeft);
        int spanRight = Math.Max(oldRight, newRight);

        result.Left = FindVerticalEdge(
            image,
            Math.Min(oldLeft, newLeft) - corridor,
            Math.Max(oldLeft, newLeft) + corridor,
            spanTop,
            spanBottom,
            excludeLeft,
            excludeTop,
            excludeRight,
            excludeBottom,
            minRun);

        result.Right = FindVerticalEdge(
            image,
            Math.Min(oldRight, newRight) - corridor,
            Math.Max(oldRight, newRight) + corridor,
            spanTop,
            spanBottom,
            excludeLeft,
            excludeTop,
            excludeRight,
            excludeBottom,
            minRun);

        result.Top = FindHorizontalEdge(
            image,
            Math.Min(oldTop, newTop) - corridor,
            Math.Max(oldTop, newTop) + corridor,
            spanLeft,
            spanRight,
            excludeLeft,
            excludeTop,
            excludeRight,
            excludeBottom,
            minRun);

        result.Bottom = FindHorizontalEdge(
            image,
            Math.Min(oldBottom, newBottom) - corridor,
            Math.Max(oldBottom, newBottom) + corridor,
            spanLeft,
            spanRight,
            excludeLeft,
            excludeTop,
            excludeRight,
            excludeBottom,
            minRun);

        result.Complete = result.Left.Found && result.Right.Found &&
            result.Top.Found && result.Bottom.Found;

        return result;
    }

    private static EdgeResult FindVerticalEdge(
        ImageData image,
        int xStart,
        int xEnd,
        int yStart,
        int yEnd,
        int excludeLeft,
        int excludeTop,
        int excludeRight,
        int excludeBottom,
        int minRun)
    {
        EdgeResult best = new EdgeResult();
        int bestScore = -1;
        int bestDistance = int.MaxValue;
        int corridorMiddle = (xStart + xEnd) / 2;
        int minTransitions = Math.Max(2, (yEnd - yStart + 1) / 30);

        for (int x = Math.Max(0, xStart); x <= Math.Min(image.Width - 1, xEnd); x++)
        {
            int run = 0;
            int bestRun = 0;
            int transitions = 0;
            int bestTransitions = 0;
            int lastColor = 0;

            for (int y = Math.Max(0, yStart); y <= Math.Min(image.Height - 1, yEnd); y++)
            {
                if (IsExcluded(x, y, excludeLeft, excludeTop, excludeRight, excludeBottom))
                {
                    continue;
                }

                int color = GetBorderColor(image.Get(x, y));
                if (color == 0)
                {
                    run = 0;
                    lastColor = 0;
                    continue;
                }

                run++;
                if (run > bestRun)
                {
                    bestRun = run;
                }

                if (lastColor != 0 && lastColor != color)
                {
                    transitions++;
                    if (transitions > bestTransitions)
                    {
                        bestTransitions = transitions;
                    }
                }

                lastColor = color;
            }

            if (bestRun < minRun || bestTransitions < minTransitions)
            {
                continue;
            }

            int score = bestRun * 1000 + bestTransitions;
            int distance = Math.Abs(x - corridorMiddle);

            if (score > bestScore || (score == bestScore && distance < bestDistance))
            {
                bestScore = score;
                bestDistance = distance;
                best.Found = true;
                best.Position = x;
                best.RunLength = bestRun;
                best.Transitions = bestTransitions;
            }
        }

        return best;
    }

    private static EdgeResult FindHorizontalEdge(
        ImageData image,
        int yStart,
        int yEnd,
        int xStart,
        int xEnd,
        int excludeLeft,
        int excludeTop,
        int excludeRight,
        int excludeBottom,
        int minRun)
    {
        EdgeResult best = new EdgeResult();
        int bestScore = -1;
        int bestDistance = int.MaxValue;
        int corridorMiddle = (yStart + yEnd) / 2;
        int minTransitions = Math.Max(2, (xEnd - xStart + 1) / 30);

        for (int y = Math.Max(0, yStart); y <= Math.Min(image.Height - 1, yEnd); y++)
        {
            int run = 0;
            int bestRun = 0;
            int transitions = 0;
            int bestTransitions = 0;
            int lastColor = 0;

            for (int x = Math.Max(0, xStart); x <= Math.Min(image.Width - 1, xEnd); x++)
            {
                if (IsExcluded(x, y, excludeLeft, excludeTop, excludeRight, excludeBottom))
                {
                    continue;
                }

                int color = GetBorderColor(image.Get(x, y));
                if (color == 0)
                {
                    run = 0;
                    lastColor = 0;
                    continue;
                }

                run++;
                if (run > bestRun)
                {
                    bestRun = run;
                }

                if (lastColor != 0 && lastColor != color)
                {
                    transitions++;
                    if (transitions > bestTransitions)
                    {
                        bestTransitions = transitions;
                    }
                }

                lastColor = color;
            }

            if (bestRun < minRun || bestTransitions < minTransitions)
            {
                continue;
            }

            int score = bestRun * 1000 + bestTransitions;
            int distance = Math.Abs(y - corridorMiddle);

            if (score > bestScore || (score == bestScore && distance < bestDistance))
            {
                bestScore = score;
                bestDistance = distance;
                best.Found = true;
                best.Position = y;
                best.RunLength = bestRun;
                best.Transitions = bestTransitions;
            }
        }

        return best;
    }

    private static bool IsExcluded(
        int x,
        int y,
        int excludeLeft,
        int excludeTop,
        int excludeRight,
        int excludeBottom)
    {
        if (excludeRight <= excludeLeft || excludeBottom <= excludeTop)
        {
            return false;
        }

        return x >= excludeLeft && x <= excludeRight &&
            y >= excludeTop && y <= excludeBottom;
    }

    private static int GetBorderColor(int argb)
    {
        int red = (argb >> 16) & 0xFF;
        int green = (argb >> 8) & 0xFF;
        int blue = argb & 0xFF;
        int luma = (red * 299 + green * 587 + blue * 114) / 1000;

        if (luma <= 90)
        {
            return 1;
        }

        if (luma >= 170)
        {
            return 2;
        }

        return 0;
    }

    /// <summary>
    /// Detects the magnifier by scoring the white outer ring and the black inner ring.
    /// Both rings must be present around the full perimeter, which is distinctive even on
    /// busy frozen-desktop content.
    /// </summary>
    public static MagnifierDetection FindMagnifier(
        Bitmap frame,
        int searchLeft,
        int searchTop,
        int searchRight,
        int searchBottom,
        double expectedRadius,
        bool square)
    {
        ImageData image = Load(frame);
        MagnifierDetection best = new MagnifierDetection();

        int minCenterX = Math.Max(0, searchLeft);
        int maxCenterX = Math.Min(image.Width - 1, searchRight);
        int minCenterY = Math.Max(0, searchTop);
        int maxCenterY = Math.Min(image.Height - 1, searchBottom);

        int expected = (int)Math.Round(expectedRadius);
        int radiusMin = Math.Max(8, expected - 12);
        int radiusMax = Math.Max(radiusMin, expected + 12);

        int bestScore = -1;
        int bestDistance = int.MaxValue;
        int searchCenterX = (minCenterX + maxCenterX) / 2;
        int searchCenterY = (minCenterY + maxCenterY) / 2;

        // Coarse search: 2-pixel steps, 48 perimeter samples.
        for (int centerY = minCenterY; centerY <= maxCenterY; centerY += 2)
        {
            for (int centerX = minCenterX; centerX <= maxCenterX; centerX += 2)
            {
                for (int radius = radiusMin; radius <= radiusMax; radius += 2)
                {
                    int score = ScoreMagnifier(image, centerX, centerY, radius, square, 48);
                    int distance = Math.Abs(centerX - searchCenterX) + Math.Abs(centerY - searchCenterY);

                    if (score > bestScore || (score == bestScore && distance < bestDistance))
                    {
                        bestScore = score;
                        bestDistance = distance;
                        best.Found = true;
                        best.CenterX = centerX;
                        best.CenterY = centerY;
                        best.Radius = radius;
                    }
                }
            }
        }

        if (!best.Found)
        {
            return best;
        }

        int coarseX = best.CenterX;
        int coarseY = best.CenterY;
        int coarseRadius = best.Radius;
        int refinedScore = -1;
        int refinedDistance = int.MaxValue;

        // Fine search around the coarse result, 72 perimeter samples.
        for (int centerY = Math.Max(minCenterY, coarseY - 2);
            centerY <= Math.Min(maxCenterY, coarseY + 2);
            centerY++)
        {
            for (int centerX = Math.Max(minCenterX, coarseX - 2);
                centerX <= Math.Min(maxCenterX, coarseX + 2);
                centerX++)
            {
                for (int radius = Math.Max(radiusMin, coarseRadius - 2);
                    radius <= Math.Min(radiusMax, coarseRadius + 2);
                    radius++)
                {
                    int score = ScoreMagnifier(image, centerX, centerY, radius, square, 72);
                    int distance = Math.Abs(centerX - coarseX) + Math.Abs(centerY - coarseY);

                    if (score > refinedScore || (score == refinedScore && distance < refinedDistance))
                    {
                        refinedScore = score;
                        refinedDistance = distance;
                        best.CenterX = centerX;
                        best.CenterY = centerY;
                        best.Radius = radius;
                    }
                }
            }
        }

        best.Score = refinedScore;
        best.SampleCount = 72;
        best.Found = refinedScore >= 40;

        return best;
    }

    private static int ScoreMagnifier(
        ImageData image,
        int centerX,
        int centerY,
        int radius,
        bool square,
        int samples)
    {
        if (radius < 4)
        {
            return 0;
        }

        int white = 0;
        int black = 0;

        if (square)
        {
            int sideSamples = Math.Max(8, samples / 4);

            for (int i = 0; i < sideSamples; i++)
            {
                double t = -radius + (2.0 * radius * i) / Math.Max(1, sideSamples - 1);
                int offset = (int)Math.Round(t);

                ScoreMagnifierPoint(image, centerX + offset, centerY - radius, ref white, ref black);
                ScoreMagnifierPoint(image, centerX + offset, centerY + radius, ref white, ref black);
                ScoreMagnifierPoint(image, centerX - radius, centerY + offset, ref white, ref black);
                ScoreMagnifierPoint(image, centerX + radius, centerY + offset, ref white, ref black);
            }
        }
        else
        {
            for (int i = 0; i < samples; i++)
            {
                double angle = (2.0 * Math.PI * i) / samples;
                int x = centerX + (int)Math.Round(Math.Cos(angle) * radius);
                int y = centerY + (int)Math.Round(Math.Sin(angle) * radius);
                ScoreMagnifierPoint(image, x, y, ref white, ref black);
            }
        }

        return Math.Min(white, black);
    }

    private static void ScoreMagnifierPoint(
        ImageData image,
        int x,
        int y,
        ref int white,
        ref int black)
    {
        bool hasWhite = false;
        bool hasBlack = false;

        for (int offsetY = -2; offsetY <= 2 && (!hasWhite || !hasBlack); offsetY++)
        {
            for (int offsetX = -2; offsetX <= 2 && (!hasWhite || !hasBlack); offsetX++)
            {
                int argb = image.Get(x + offsetX, y + offsetY);
                int red = (argb >> 16) & 0xFF;
                int green = (argb >> 8) & 0xFF;
                int blue = argb & 0xFF;

                if (red >= 180 && green >= 180 && blue >= 180)
                {
                    hasWhite = true;
                }

                if (red <= 70 && green <= 70 && blue <= 70)
                {
                    hasBlack = true;
                }
            }
        }

        if (hasWhite)
        {
            white++;
        }

        if (hasBlack)
        {
            black++;
        }
    }

    /// <summary>
    /// Returns 8-connected components of pixels that differ between two frames. Used as a
    /// fallback when the magnifier ring cannot be detected directly.
    /// </summary>
    public static DiffComponent[] FindDifferenceComponents(
        Bitmap first,
        Bitmap second,
        int left,
        int top,
        int right,
        int bottom,
        int threshold,
        int minArea)
    {
        ImageData firstImage = Load(first);
        ImageData secondImage = Load(second);

        int x0 = Math.Max(0, left);
        int y0 = Math.Max(0, top);
        int x1 = Math.Min(Math.Min(firstImage.Width, secondImage.Width) - 1, right);
        int y1 = Math.Min(Math.Min(firstImage.Height, secondImage.Height) - 1, bottom);

        if (x1 < x0 || y1 < y0)
        {
            return new DiffComponent[0];
        }

        int width = x1 - x0 + 1;
        int height = y1 - y0 + 1;
        bool[] mask = new bool[width * height];

        for (int y = 0; y < height; y++)
        {
            for (int x = 0; x < width; x++)
            {
                int delta = ColorDelta(
                    firstImage.Get(x0 + x, y0 + y),
                    secondImage.Get(x0 + x, y0 + y));

                if (delta >= threshold)
                {
                    mask[y * width + x] = true;
                }
            }
        }

        List<DiffComponent> components = new List<DiffComponent>();
        bool[] visited = new bool[mask.Length];
        int[] stack = new int[mask.Length];
        int[] directionX = new int[] { 1, -1, 0, 0, 1, 1, -1, -1 };
        int[] directionY = new int[] { 0, 0, 1, -1, 1, -1, 1, -1 };

        for (int start = 0; start < mask.Length; start++)
        {
            if (!mask[start] || visited[start])
            {
                continue;
            }

            int stackCount = 0;
            stack[stackCount++] = start;
            visited[start] = true;

            int area = 0;
            long sumX = 0;
            long sumY = 0;
            int minX = int.MaxValue;
            int minY = int.MaxValue;
            int maxX = int.MinValue;
            int maxY = int.MinValue;

            while (stackCount > 0)
            {
                int index = stack[--stackCount];
                int pixelX = index % width;
                int pixelY = index / width;

                area++;
                sumX += pixelX;
                sumY += pixelY;

                if (pixelX < minX) minX = pixelX;
                if (pixelX > maxX) maxX = pixelX;
                if (pixelY < minY) minY = pixelY;
                if (pixelY > maxY) maxY = pixelY;

                for (int i = 0; i < 8; i++)
                {
                    int nextX = pixelX + directionX[i];
                    int nextY = pixelY + directionY[i];

                    if (nextX < 0 || nextY < 0 || nextX >= width || nextY >= height)
                    {
                        continue;
                    }

                    int nextIndex = nextY * width + nextX;
                    if (mask[nextIndex] && !visited[nextIndex])
                    {
                        visited[nextIndex] = true;
                        stack[stackCount++] = nextIndex;
                    }
                }
            }

            if (area >= minArea)
            {
                DiffComponent component = new DiffComponent();
                component.Area = area;
                component.CentroidX = x0 + (double)sumX / area;
                component.CentroidY = y0 + (double)sumY / area;
                component.Left = x0 + minX;
                component.Top = y0 + minY;
                component.Right = x0 + maxX;
                component.Bottom = y0 + maxY;
                components.Add(component);
            }
        }

        components.Sort(delegate(DiffComponent firstComponent, DiffComponent secondComponent)
        {
            return secondComponent.Area.CompareTo(firstComponent.Area);
        });

        return components.ToArray();
    }
}
