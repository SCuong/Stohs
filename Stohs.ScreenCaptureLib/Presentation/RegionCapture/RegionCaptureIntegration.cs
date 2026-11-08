#region License Information (GPL v3)

/*
    ShareX - A program that allows you to take screenshots and share any file type
    Copyright (c) 2007-2026 ShareX Team

    This program is free software; you can redistribute it and/or
    modify it under the terms of the GNU General Public License
    as published by the Free Software Foundation; either version 2
    of the License, or (at your option) any later version.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program; if not, write to the Free Software
    Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301, USA.

    Optionally you can also view the license at <http://www.gnu.org/licenses/>.
*/

#endregion License Information (GPL v3)

#nullable enable

using Avalonia.Threading;
using Stohs.AvaloniaUI.Integration;
using Stohs.HelpersLib;
using Stohs.ImageEditor.Integration;
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Threading.Tasks;

namespace Stohs.ScreenCaptureLib.Presentation.RegionCapture;

/// <summary>UI-thread boundary for the Avalonia region capture experience.</summary>
public static class RegionCaptureIntegration
{
    /// <summary>Bounds of the last captured region, or of all regions when several were captured.</summary>
    public static Rectangle LastRegionRectangle { get; private set; }

    /// <summary>Screen rectangles of the last captured regions. Holds more than one item after a multi region capture.</summary>
    public static IReadOnlyList<Rectangle> LastRegionRectangles { get; private set; } = [];

    private static RegionCaptureWindow? _idleWindow;
    private static DispatcherTimer? _idleTrimTimer;

    /// <summary>
    /// Reuses one hidden RegionCaptureWindow across captures. Set
    /// STOHS_REGION_WINDOW_REUSE=0 to force the old create-per-capture path.
    /// </summary>
    internal static bool WindowReuseEnabled { get; set; } =
        !string.Equals(Environment.GetEnvironmentVariable("STOHS_REGION_WINDOW_REUSE"), "0",
            StringComparison.OrdinalIgnoreCase);

    internal static void SetLastRegion(Rectangle bounds, IReadOnlyList<Rectangle> regions)
    {
        LastRegionRectangle = bounds;
        LastRegionRectangles = regions;
    }

    public static Task<AvaloniaRegionCaptureResult?> CaptureAsync(AvaloniaRegionCaptureRequest request)
    {
        ArgumentNullException.ThrowIfNull(request);

        try
        {
            AvaloniaBootstrapper.EnsureInitialized();
        }
        catch (Exception ex)
        {
            request.Screenshot.Dispose();
            request.CursorBitmap?.Dispose();
            return Task.FromException<AvaloniaRegionCaptureResult?>(ex);
        }

        TaskCompletionSource<AvaloniaRegionCaptureResult?> completion =
            new(TaskCreationOptions.RunContinuationsAsynchronously);

        Dispatcher.UIThread.Post(async () =>
        {
            RegionCaptureWindow? window = null;
            _idleTrimTimer?.Stop();

            try
            {
                ImageEditorIntegration.Initialize();

                if (!WindowReuseEnabled && _idleWindow != null)
                {
                    RegionCaptureWindow stale = _idleWindow;
                    _idleWindow = null;
                    stale.DisposePooled();
                    DebugHelper.WriteLine("RegionCaptureWindow discarded (reuse disabled).");
                }

                if (WindowReuseEnabled && _idleWindow != null)
                {
                    if (_idleWindow.CanReuseFor(request))
                    {
                        window = _idleWindow;
                        _idleWindow = null;
                        DebugHelper.WriteLine("RegionCaptureWindow reused.");
                    }
                    else
                    {
                        RegionCaptureWindow stale = _idleWindow;
                        _idleWindow = null;
                        stale.DisposePooled();
                        DebugHelper.WriteLine("RegionCaptureWindow discarded (screen/DPI changed).");
                    }
                }

                if (window == null)
                {
                    window = new RegionCaptureWindow();
                    DebugHelper.WriteLine("RegionCaptureWindow created.");
                }

                completion.TrySetResult(await window.CaptureAsync(request));
            }
            catch (Exception ex)
            {
                if (window == null)
                {
                    request.Screenshot.Dispose();
                    request.CursorBitmap?.Dispose();
                }

                completion.TrySetException(ex);
            }
            finally
            {
                if (window != null)
                {
                    if (WindowReuseEnabled && window.TryReleaseForReuse())
                    {
                        if (_idleWindow == null)
                        {
                            _idleWindow = window;
                            ScheduleIdleTrim();
                        }
                        else
                        {
                            window.DisposePooled();
                        }
                    }
                    else
                    {
                        window.DisposePooled();
                    }
                }
            }
        });

        return completion.Task;
    }

    private static void ScheduleIdleTrim()
    {
        if (!WindowReuseEnabled)
        {
            return;
        }

        if (_idleTrimTimer == null)
        {
            _idleTrimTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(60) };
            _idleTrimTimer.Tick += (_, _) =>
            {
                _idleTrimTimer?.Stop();
                RegionCaptureWindow? idle = _idleWindow;
                _idleWindow = null;

                if (idle != null)
                {
                    DebugHelper.WriteLine("RegionCaptureWindow idle trim.");
                    idle.DisposePooled();
                }
            };
        }

        _idleTrimTimer.Stop();
        _idleTrimTimer.Start();
    }

    /// <summary>
    /// Lets the user draw a rectangle over the live desktop and returns it in screen pixels, or null when cancelled.
    /// The selection window is closed when the task completes, so the caller can capture the screen right after.
    /// </summary>
    public static Task<Rectangle?> SelectTransparentRegionAsync(Rectangle screenBounds, bool lockCursorToWindow)
    {
        AvaloniaBootstrapper.EnsureInitialized();

        TaskCompletionSource<Rectangle?> completion = new(TaskCreationOptions.RunContinuationsAsynchronously);

        Dispatcher.UIThread.Post(async () =>
        {
            try
            {
                RegionCaptureTransparentWindow window = new(screenBounds, lockCursorToWindow);
                Rectangle? selection = await window.SelectAsync();

                if (selection is Rectangle rectangle)
                {
                    SetLastRegion(rectangle, [rectangle]);
                }

                completion.TrySetResult(selection);
            }
            catch (Exception ex)
            {
                completion.TrySetException(ex);
            }
        });

        return completion.Task;
    }
}
