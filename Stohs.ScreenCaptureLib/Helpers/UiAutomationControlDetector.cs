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

using Stohs.HelpersLib;
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Threading;
using System.Windows.Automation;
using DrawingPoint = System.Drawing.Point;
using DrawingRectangle = System.Drawing.Rectangle;

namespace Stohs.ScreenCaptureLib;

/// <summary>
/// Finds the UI Automation element under the cursor for the region capture hover.
/// The native WindowsRectangleList can only see HWNDs, so Avalonia, WPF and WinUI
/// controls are invisible to it. This helper walks the UIA tree of the hovered
/// top-level window and returns the deepest control rectangle. It restores the
/// ShareX 21 behaviour where hovering over a button, menu item or list item
/// highlights that component instead of only its top-level window.
/// </summary>
internal static class UiAutomationControlDetector
{
    private const int MaxDepth = 64;
    private const int MaxElements = 4000;

    /// <summary>
    /// Enumerates the whole UI Automation tree of a window once. ShareX 21 built its
    /// window/control list once per capture too, so this is the modern equivalent of
    /// that list and makes hover hit-testing instant instead of querying UIA on every
    /// pointer move.
    /// </summary>
    public static UiAutomationControlList? BuildControlList(SimpleWindowInfo topLevel, CancellationToken cancellationToken)
    {
        try
        {
            cancellationToken.ThrowIfCancellationRequested();

            AutomationElement root = AutomationElement.FromHandle(topLevel.Handle);

            if (root == null)
            {
                return null;
            }

            TreeWalker walker = TreeWalker.ControlViewWalker;
            List<UiAutomationControlEntry> entries = [];
            Stack<(AutomationElement Element, int Depth, DrawingRectangle ParentTarget, bool InTitleBar)> pending = new();
            pending.Push((root, 0, DrawingRectangle.Empty, false));
            int visited = 0;
            bool depthLimitHit = false;

            while (pending.Count > 0 && visited < MaxElements)
            {
                cancellationToken.ThrowIfCancellationRequested();

                (AutomationElement element, int depth, DrawingRectangle parentTarget, bool inTitleBar) = pending.Pop();
                visited++;

                ControlType type;
                System.Windows.Rect bounds;
                bool offscreen;

                try
                {
                    type = element.Current.ControlType;
                    bounds = element.Current.BoundingRectangle;
                    offscreen = element.Current.IsOffscreen;
                }
                catch (OperationCanceledException)
                {
                    throw;
                }
                catch
                {
                    // One unavailable or flaky element must not discard the
                    // hundreds of valid elements around it.
                    continue;
                }

                bool titleBar = inTitleBar || type == ControlType.TitleBar;
                DrawingRectangle own = ToRectangle(bounds);
                DrawingRectangle target;

                if (IsInteractive(type) || !IsUsable(own))
                {
                    target = own;
                }
                else if (IsUsable(parentTarget) && parentTarget != topLevel.Rectangle)
                {
                    // Keep the nearest interactive ancestor (for example the
                    // Button around a TextBlock). When there is no such ancestor,
                    // fall back to this element's own panel instead of the whole
                    // window, which matches ShareX 21's child-window granularity.
                    target = parentTarget;
                }
                else
                {
                    target = own;
                }

                if (!ReferenceEquals(element, root) &&
                    !titleBar &&
                    !offscreen &&
                    IsUsable(own) &&
                    IsUsable(target))
                {
                    DrawingRectangle clippedBounds = Clip(own, topLevel.Rectangle);
                    DrawingRectangle clippedTarget = Clip(target, topLevel.Rectangle);

                    if (IsUsable(clippedBounds) &&
                        IsUsable(clippedTarget) &&
                        clippedTarget.Width >= RegionCaptureOptions.MinimumSize &&
                        clippedTarget.Height >= RegionCaptureOptions.MinimumSize &&
                        clippedTarget != topLevel.Rectangle)
                    {
                        entries.Add(new UiAutomationControlEntry(clippedBounds, clippedTarget, depth));
                    }
                }

                if (titleBar || depth >= MaxDepth)
                {
                    if (depth >= MaxDepth)
                    {
                        depthLimitHit = true;
                    }

                    continue;
                }

                List<AutomationElement> children = [];

                try
                {
                    AutomationElement? child = walker.GetFirstChild(element);

                    while (child != null)
                    {
                        cancellationToken.ThrowIfCancellationRequested();
                        children.Add(child);
                        child = walker.GetNextSibling(child);
                    }
                }
                catch (OperationCanceledException)
                {
                    throw;
                }
                catch
                {
                }

                for (int i = children.Count - 1; i >= 0; i--)
                {
                    pending.Push((children[i], depth + 1, target, false));
                }
            }

            bool complete = pending.Count == 0 && visited < MaxElements && !depthLimitHit;
            return new UiAutomationControlList(entries, complete);
        }
        catch (OperationCanceledException)
        {
            return null;
        }
        catch (ElementNotAvailableException)
        {
            return null;
        }
        catch (Exception e)
        {
            DebugHelper.WriteException(e);
            return null;
        }
    }

    private static DrawingRectangle ToRectangle(System.Windows.Rect bounds)
    {
        if (!IsValid(bounds))
        {
            return DrawingRectangle.Empty;
        }

        return DrawingRectangle.FromLTRB(
            (int)Math.Floor(bounds.Left),
            (int)Math.Floor(bounds.Top),
            (int)Math.Ceiling(bounds.Right),
            (int)Math.Ceiling(bounds.Bottom));
    }

    private static DrawingRectangle Clip(DrawingRectangle rectangle, DrawingRectangle bounds)
    {
        return DrawingRectangle.Intersect(rectangle, bounds);
    }

    private static bool IsUsable(DrawingRectangle rectangle)
    {
        return rectangle.Width > 0 && rectangle.Height > 0;
    }

    public static SimpleWindowInfo? FindControl(SimpleWindowInfo topLevel, Point screenPoint, CancellationToken cancellationToken)
    {
        try
        {
            cancellationToken.ThrowIfCancellationRequested();

            AutomationElement root = AutomationElement.FromHandle(topLevel.Handle);

            if (root == null)
            {
                return null;
            }

            AutomationElement current = root;
            TreeWalker walker = TreeWalker.ControlViewWalker;
            int depth = 0;

            while (depth++ < MaxDepth)
            {
                cancellationToken.ThrowIfCancellationRequested();

                AutomationElement? child = walker.GetFirstChild(current);
                AutomationElement? next = null;
                double smallestArea = double.MaxValue;

                // Pick the smallest containing sibling instead of the first one.
                // UIA siblings can overlap (a pane and the control inside it), and
                // the smaller rectangle is the more specific component.
                while (child != null)
                {
                    cancellationToken.ThrowIfCancellationRequested();

                    if (IsPointInside(child, screenPoint))
                    {
                        System.Windows.Rect childRectangle = child.Current.BoundingRectangle;
                        double area = childRectangle.Width * childRectangle.Height;

                        if (area < smallestArea)
                        {
                            smallestArea = area;
                            next = child;
                        }
                    }

                    child = walker.GetNextSibling(child);
                }

                if (next == null)
                {
                    break;
                }

                current = next;
            }

            cancellationToken.ThrowIfCancellationRequested();

            if (ReferenceEquals(current, root))
            {
                return null;
            }

            AutomationElement selected = PreferInteractiveAncestor(current, root, walker);

            // Caption buttons can be exposed as Buttons under a TitleBar. The
            // region overlay must keep the whole-window behavior for the
            // non-client area, so reject anything with a title-bar ancestor.
            if (HasTitleBarAncestor(selected, root, walker))
            {
                return null;
            }

            ControlType selectedType = selected.Current.ControlType;

            // The title bar and the window itself are not useful "components" and
            // would make the hover feel like the old whole-window highlight.
            if (selectedType == ControlType.TitleBar || selectedType == ControlType.Window)
            {
                return null;
            }

            System.Windows.Rect bounds = selected.Current.BoundingRectangle;

            if (!IsValid(bounds))
            {
                return null;
            }

            Rectangle rectangle = Rectangle.FromLTRB(
                (int)Math.Floor(bounds.Left),
                (int)Math.Floor(bounds.Top),
                (int)Math.Ceiling(bounds.Right),
                (int)Math.Ceiling(bounds.Bottom));
            rectangle = Rectangle.Intersect(rectangle, topLevel.Rectangle);

            if (!rectangle.IsValid() ||
                rectangle.Width < RegionCaptureOptions.MinimumSize ||
                rectangle.Height < RegionCaptureOptions.MinimumSize)
            {
                return null;
            }

            // If UIA only gives us the window-sized element, keep the native
            // top-level candidate instead of duplicating it.
            if (rectangle.Width >= topLevel.Rectangle.Width && rectangle.Height >= topLevel.Rectangle.Height)
            {
                return null;
            }

            return new SimpleWindowInfo(topLevel.Handle, rectangle);
        }
        catch (OperationCanceledException)
        {
            return null;
        }
        catch (ElementNotAvailableException)
        {
            return null;
        }
        catch (Exception e)
        {
            DebugHelper.WriteException(e);
            return null;
        }
    }

    private static bool IsPointInside(AutomationElement element, Point point)
    {
        try
        {
            if (element.Current.IsOffscreen)
            {
                return false;
            }

            System.Windows.Rect rectangle = element.Current.BoundingRectangle;

            return IsValid(rectangle) &&
                rectangle.Contains(new System.Windows.Point(point.X, point.Y));
        }
        catch (ElementNotAvailableException)
        {
            return false;
        }
        catch
        {
            return false;
        }
    }

    private static bool HasTitleBarAncestor(AutomationElement element, AutomationElement root, TreeWalker walker)
    {
        AutomationElement? current = element;

        try
        {
            while (current != null && !ReferenceEquals(current, root))
            {
                if (current.Current.ControlType == ControlType.TitleBar)
                {
                    return true;
                }

                current = walker.GetParent(current);
            }
        }
        catch (ElementNotAvailableException)
        {
        }

        return false;
    }

    private static AutomationElement PreferInteractiveAncestor(AutomationElement element, AutomationElement root, TreeWalker walker)
    {
        AutomationElement current = element;

        while (current != null && !ReferenceEquals(current, root))
        {
            if (IsInteractive(current.Current.ControlType))
            {
                return current;
            }

            current = walker.GetParent(current);
        }

        return element;
    }

    private static bool IsInteractive(ControlType type)
    {
        return type == ControlType.Button ||
            type == ControlType.MenuItem ||
            type == ControlType.ListItem ||
            type == ControlType.TabItem ||
            type == ControlType.TreeItem ||
            type == ControlType.DataItem ||
            type == ControlType.HeaderItem ||
            type == ControlType.CheckBox ||
            type == ControlType.RadioButton ||
            type == ControlType.ComboBox ||
            type == ControlType.Edit ||
            type == ControlType.Slider ||
            type == ControlType.ScrollBar ||
            type == ControlType.Hyperlink ||
            type == ControlType.ToolBar ||
            type == ControlType.Menu ||
            type == ControlType.Tab ||
            type == ControlType.Tree ||
            type == ControlType.List ||
            type == ControlType.DataGrid ||
            type == ControlType.Table;
    }

    private static bool IsValid(System.Windows.Rect rectangle)
    {
        return !rectangle.IsEmpty &&
            rectangle.Width > 0 &&
            rectangle.Height > 0 &&
            !double.IsNaN(rectangle.X) &&
            !double.IsNaN(rectangle.Y) &&
            !double.IsNaN(rectangle.Width) &&
            !double.IsNaN(rectangle.Height) &&
            !double.IsInfinity(rectangle.X) &&
            !double.IsInfinity(rectangle.Y) &&
            !double.IsInfinity(rectangle.Width) &&
            !double.IsInfinity(rectangle.Height);
    }
}

internal readonly record struct UiAutomationControlEntry(
    DrawingRectangle Bounds,
    DrawingRectangle Target,
    int Depth);

/// <summary>
/// Immutable hit-test list built by <see cref="UiAutomationControlDetector.BuildControlList"/>.
/// </summary>
internal sealed class UiAutomationControlList
{
    private readonly UiAutomationControlEntry[] _entries;

    public UiAutomationControlList(IReadOnlyList<UiAutomationControlEntry> entries, bool isComplete = true)
    {
        _entries = [.. entries];
        IsComplete = isComplete;
    }

    public int Count => _entries.Length;

    /// <summary>
    /// False when the tree walk hit MaxElements/MaxDepth. A miss on an
    /// incomplete list can fall back to the press-time point query.
    /// </summary>
    public bool IsComplete { get; }

    public SimpleWindowInfo? FindControl(SimpleWindowInfo topLevel, DrawingPoint point)
    {
        UiAutomationControlEntry? best = null;
        long bestArea = long.MaxValue;
        int bestDepth = -1;

        foreach (UiAutomationControlEntry entry in _entries)
        {
            if (!entry.Bounds.Contains(point) || !entry.Target.Contains(point))
            {
                continue;
            }

            long area = (long)entry.Target.Width * entry.Target.Height;
            bool better = best == null ||
                area < bestArea ||
                (area == bestArea && entry.Depth > bestDepth) ||
                (area == bestArea && entry.Depth == bestDepth);

            if (!better)
            {
                continue;
            }

            best = entry;
            bestArea = area;
            bestDepth = entry.Depth;
        }

        if (best == null ||
            best.Value.Target.Width <= 0 ||
            best.Value.Target.Height <= 0 ||
            best.Value.Target == topLevel.Rectangle)
        {
            return null;
        }

        return new SimpleWindowInfo(topLevel.Handle, best.Value.Target);
    }
}
