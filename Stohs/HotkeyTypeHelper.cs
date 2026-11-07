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
using System.Collections.Generic;
using System.Linq;

namespace Stohs;

/// <summary>
/// Keeps only the screenshot-focused jobs in menus, task pickers, the actions
/// toolbar and the hotkey list. Upload, unrelated tools and previously removed
/// capture jobs remain in the enum/core for compatibility and CLI use.
/// </summary>
internal static class HotkeyTypeHelper
{
    public static bool IsRemoved(HotkeyType type) =>
        type is HotkeyType.PrintScreen
            or HotkeyType.ActiveWindow
            or HotkeyType.RectangleTransparent
            or HotkeyType.LastRegion;

    public static bool IsUploadJob(HotkeyType type) =>
        type is HotkeyType.FileUpload
            or HotkeyType.FolderUpload
            or HotkeyType.ClipboardUpload
            or HotkeyType.ClipboardUploadWithContentViewer
            or HotkeyType.UploadText
            or HotkeyType.UploadURL
            or HotkeyType.DragDropUpload
            or HotkeyType.ShortenURL
            or HotkeyType.StopUploads;

    // Only the screenshot-focused jobs remain selectable. The enum values and
    // core implementations stay for compatibility and CLI use.
    private static readonly HashSet<HotkeyType> AllowedHotkeyTypes =
    [
        HotkeyType.None,
        HotkeyType.RectangleRegion,
        HotkeyType.ScrollingCapture,
        HotkeyType.ScreenRecorder,
        HotkeyType.ScreenRecorderGIF,
        HotkeyType.ImageEditor,
        HotkeyType.PhotoEditor,
        HotkeyType.OpenMainWindow,
        HotkeyType.DisableHotkeys
    ];

    public static bool IsHidden(HotkeyType type) => !AllowedHotkeyTypes.Contains(type);

    public static IReadOnlyList<HotkeyType> GetSelectableHotkeyTypes() =>
        Helpers.GetEnums<HotkeyType>()
            .Where(type => !IsHidden(type))
            .ToArray();

    public static int RemoveUnsupportedHotkeys(List<HotkeySettings>? hotkeys)
    {
        if (hotkeys == null)
        {
            return 0;
        }

        return hotkeys.RemoveAll(hotkey =>
            hotkey?.TaskSettings != null && IsHidden(hotkey.TaskSettings.Job));
    }

    public static int RemoveUnsupportedActions(List<HotkeyType>? actions)
    {
        if (actions == null)
        {
            return 0;
        }

        return actions.RemoveAll(IsHidden);
    }
}
