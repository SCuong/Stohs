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
using System.Drawing;
using System.Threading;
using System.Windows.Automation;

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
            !double.IsInfinity(rectangle.X) &&
            !double.IsInfinity(rectangle.Y);
    }
}
