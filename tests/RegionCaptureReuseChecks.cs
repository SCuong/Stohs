using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

/// <summary>
/// Image analysis helpers for tests\region-capture-reuse-smoke.ps1. This file is
/// compiled by Add-Type from Windows PowerShell 5.1, so it must stay compatible
/// with the C# 5 compiler that ships with that host.
/// </summary>
public static class RegionCaptureReuseChecks
{
    public sealed class RedStats
    {
        public int Count;
        public int Left = int.MaxValue;
        public int Top = int.MaxValue;
        public int Right = int.MinValue;
        public int Bottom = int.MinValue;
    }

    public sealed class ImageDiff
    {
        public int Width;
        public int Height;
        public long TotalPixels;
        public long ChangedPixels;
        public double ChangedPercent;
        public double MeanAbsDiff;
        public int MaxDiff;
    }

    private sealed class ImageData
    {
        public readonly int Width;
        public readonly int Height;
        public readonly int Stride;
        public readonly byte[] Bytes;

        public ImageData(Bitmap bitmap)
        {
            Width = bitmap.Width;
            Height = bitmap.Height;

            BitmapData data = bitmap.LockBits(
                new Rectangle(0, 0, Width, Height),
                ImageLockMode.ReadOnly,
                PixelFormat.Format32bppArgb);

            try
            {
                Stride = data.Stride;
                Bytes = new byte[Stride * Height];
                Marshal.Copy(data.Scan0, Bytes, 0, Bytes.Length);
            }
            finally
            {
                bitmap.UnlockBits(data);
            }
        }

        public int Offset(int x, int y)
        {
            return y * Stride + x * 4;
        }
    }

    /// <summary>
    /// Counts strongly red pixels (the region capture annotation border default is
    /// #FFF23C3C) and returns their bounding box in bitmap coordinates.
    /// </summary>
    public static RedStats CountRed(Bitmap bitmap, int redMin, int greenMax, int blueMax, int channelDelta)
    {
        ImageData image = new ImageData(bitmap);
        RedStats stats = new RedStats();

        for (int y = 0; y < image.Height; y++)
        {
            int row = y * image.Stride;

            for (int x = 0; x < image.Width; x++)
            {
                int offset = row + x * 4;
                int blue = image.Bytes[offset];
                int green = image.Bytes[offset + 1];
                int red = image.Bytes[offset + 2];

                if (red >= redMin && green <= greenMax && blue <= blueMax &&
                    red - Math.Max(green, blue) >= channelDelta)
                {
                    stats.Count++;

                    if (x < stats.Left) stats.Left = x;
                    if (y < stats.Top) stats.Top = y;
                    if (x > stats.Right) stats.Right = x;
                    if (y > stats.Bottom) stats.Bottom = y;
                }
            }
        }

        return stats;
    }

    public static RedStats CountRedInRect(
        Bitmap bitmap,
        int left,
        int top,
        int right,
        int bottom,
        int redMin,
        int greenMax,
        int blueMax,
        int channelDelta)
    {
        ImageData image = new ImageData(bitmap);
        RedStats stats = new RedStats();

        int x0 = Math.Max(0, left);
        int y0 = Math.Max(0, top);
        int x1 = Math.Min(image.Width, right);
        int y1 = Math.Min(image.Height, bottom);

        for (int y = y0; y < y1; y++)
        {
            int row = y * image.Stride;

            for (int x = x0; x < x1; x++)
            {
                int offset = row + x * 4;
                int blue = image.Bytes[offset];
                int green = image.Bytes[offset + 1];
                int red = image.Bytes[offset + 2];

                if (red >= redMin && green <= greenMax && blue <= blueMax &&
                    red - Math.Max(green, blue) >= channelDelta)
                {
                    stats.Count++;

                    if (x < stats.Left) stats.Left = x;
                    if (y < stats.Top) stats.Top = y;
                    if (x > stats.Right) stats.Right = x;
                    if (y > stats.Bottom) stats.Bottom = y;
                }
            }
        }

        return stats;
    }

    /// <summary>
    /// Compares two bitmaps over their common top-left area. RGB differences are
    /// used; alpha is ignored because the capture output and a CopyFromScreen crop
    /// can encode alpha differently.
    /// </summary>
    public static ImageDiff Compare(Bitmap first, Bitmap second, int channelTolerance)
    {
        ImageData a = new ImageData(first);
        ImageData b = new ImageData(second);
        ImageDiff diff = new ImageDiff();

        diff.Width = Math.Min(a.Width, b.Width);
        diff.Height = Math.Min(a.Height, b.Height);

        long total = 0;
        long changed = 0;
        long sum = 0;
        int max = 0;

        for (int y = 0; y < diff.Height; y++)
        {
            int rowA = y * a.Stride;
            int rowB = y * b.Stride;

            for (int x = 0; x < diff.Width; x++)
            {
                int offsetA = rowA + x * 4;
                int offsetB = rowB + x * 4;

                int db = Math.Abs(a.Bytes[offsetA] - b.Bytes[offsetB]);
                int dg = Math.Abs(a.Bytes[offsetA + 1] - b.Bytes[offsetB + 1]);
                int dr = Math.Abs(a.Bytes[offsetA + 2] - b.Bytes[offsetB + 2]);
                int pixelMax = Math.Max(db, Math.Max(dg, dr));

                total++;
                sum += db + dg + dr;

                if (pixelMax > channelTolerance)
                {
                    changed++;
                }

                if (pixelMax > max)
                {
                    max = pixelMax;
                }
            }
        }

        diff.TotalPixels = total;
        diff.ChangedPixels = changed;
        diff.ChangedPercent = total > 0 ? (100.0 * changed / total) : 0.0;
        diff.MeanAbsDiff = total > 0 ? ((double)sum / (total * 3.0)) : 0.0;
        diff.MaxDiff = max;

        return diff;
    }

    public static int CountNearWhite(
        Bitmap bitmap,
        int left,
        int top,
        int right,
        int bottom,
        int threshold)
    {
        ImageData image = new ImageData(bitmap);

        int x0 = Math.Max(0, left);
        int y0 = Math.Max(0, top);
        int x1 = Math.Min(image.Width, right);
        int y1 = Math.Min(image.Height, bottom);
        int count = 0;

        for (int y = y0; y < y1; y++)
        {
            int row = y * image.Stride;

            for (int x = x0; x < x1; x++)
            {
                int offset = row + x * 4;

                if (image.Bytes[offset] >= threshold &&
                    image.Bytes[offset + 1] >= threshold &&
                    image.Bytes[offset + 2] >= threshold)
                {
                    count++;
                }
            }
        }

        return count;
    }

    /// <summary>
    /// Counts near-white pixels in a thin band just outside/inside a rectangle.
    /// Used as a secondary stale-selection-border signal.
    /// </summary>
    public static int CountNearWhiteAlongRect(
        Bitmap bitmap,
        int left,
        int top,
        int right,
        int bottom,
        int band,
        int threshold)
    {
        ImageData image = new ImageData(bitmap);
        int count = 0;

        int x0 = Math.Max(0, left - band);
        int y0 = Math.Max(0, top - band);
        int x1 = Math.Min(image.Width - 1, right + band);
        int y1 = Math.Min(image.Height - 1, bottom + band);

        for (int x = x0; x <= x1; x++)
        {
            count += CountWhiteAt(image, x, y0, threshold);
            count += CountWhiteAt(image, x, y1, threshold);

            if (y0 != y1)
            {
                count += CountWhiteAt(image, x, y0 + 1, threshold);
                count += CountWhiteAt(image, x, y1 - 1, threshold);
            }
        }

        for (int y = y0; y <= y1; y++)
        {
            count += CountWhiteAt(image, x0, y, threshold);
            count += CountWhiteAt(image, x1, y, threshold);

            if (x0 != x1)
            {
                count += CountWhiteAt(image, x0 + 1, y, threshold);
                count += CountWhiteAt(image, x1 - 1, y, threshold);
            }
        }

        return count;
    }

    private static int CountWhiteAt(ImageData image, int x, int y, int threshold)
    {
        if (x < 0 || y < 0 || x >= image.Width || y >= image.Height)
        {
            return 0;
        }

        int offset = image.Offset(x, y);

        return image.Bytes[offset] >= threshold &&
            image.Bytes[offset + 1] >= threshold &&
            image.Bytes[offset + 2] >= threshold ? 1 : 0;
    }
}
