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
/// Filters the after-capture task catalog for the simplified screenshot app.
/// Upload-related tasks remain in the enum and core pipeline for backward
/// compatibility, but must not appear in menus or settings.
/// </summary>
internal static class AfterCaptureTaskHelper
{
    public static bool IsUploadTask(AfterCaptureTasks task) =>
        task is AfterCaptureTasks.UploadImageToHost or AfterCaptureTasks.ShowBeforeUploadWindow;

    public static IReadOnlyList<AfterCaptureTasks> GetSelectableTasks() =>
        Helpers.GetEnums<AfterCaptureTasks>()
            .Where(task => task != AfterCaptureTasks.None && !IsUploadTask(task))
            .ToArray();

    public static AfterCaptureTasks RemoveUploadTasks(AfterCaptureTasks tasks) =>
        tasks & ~(AfterCaptureTasks.UploadImageToHost | AfterCaptureTasks.ShowBeforeUploadWindow);
}
