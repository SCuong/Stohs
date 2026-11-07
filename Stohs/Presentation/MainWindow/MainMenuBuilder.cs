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
using Stohs.Icons;
using Stohs.Localization;
using Stohs.ScreenCaptureLib;
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using Bitmap = SkiaSharp.SKBitmap;
using ImageFormat = SkiaSharp.SKEncodedImageFormat;

namespace Stohs;

internal sealed class MainMenuBuilder
{
    /// <summary>
    /// Marker inserted into the main navigation to request a visual separator
    /// without relying on fragile item indexes.
    /// </summary>
    internal static readonly MainNavigationSection NavigationSeparator =
        new(string.Empty, string.Empty, () => { });

    private static readonly AfterCaptureTasks[] ScreenshotAfterCaptureTasks =
    [
        AfterCaptureTasks.SaveImageToFile,
        AfterCaptureTasks.SaveImageToFileWithDialog,
        AfterCaptureTasks.SaveThumbnailImageToFile,
        AfterCaptureTasks.CopyImageToClipboard,
        AfterCaptureTasks.CopyFileToClipboard,
        AfterCaptureTasks.CopyFilePathToClipboard,
        AfterCaptureTasks.AnnotateImage,
        AfterCaptureTasks.OpenInPhotoEditor,
        AfterCaptureTasks.AddImageEffects,
        AfterCaptureTasks.BeautifyImage
    ];

    private static readonly AfterCaptureTasks[] SaveCopyAfterCaptureTasks =
    [
        AfterCaptureTasks.SaveImageToFile,
        AfterCaptureTasks.SaveImageToFileWithDialog,
        AfterCaptureTasks.SaveThumbnailImageToFile,
        AfterCaptureTasks.CopyImageToClipboard,
        AfterCaptureTasks.CopyFileToClipboard,
        AfterCaptureTasks.CopyFilePathToClipboard
    ];

    private readonly bool _trayMenu;

    public MainMenuBuilder(bool trayMenu = false)
    {
        _trayMenu = trayMenu;
    }

    public IReadOnlyList<MainNavigationSection> BuildNavigation()
    {
        return new List<MainNavigationSection>
        {
            new(Strings.MainMenuBuilder_Capture, AppIcons.Camera, BuildCaptureMenu),
            new(Strings.MainMenuBuilder_AfterCaptureTasks, AppIcons.AfterCaptureTasks, BuildAfterCaptureMenu),
            new(Strings.MainMenuBuilder_Tools, AppIcons.Wrench, BuildToolsMenu,
                createCategories: BuildToolCategories),
            new(Strings.MainMenuBuilder_History, AppIcons.History, () => Run(MainFormCommand.History)),
            new(Strings.MainMenuBuilder_ScreenshotsFolder, AppIcons.ScreenshotsFolder, () => Run(MainFormCommand.ScreenshotsFolder)),
            NavigationSeparator,
            new(Strings.MainMenuBuilder_ApplicationSettings, AppIcons.Settings, () => Run(MainFormCommand.ApplicationSettings)),
            new(Strings.MainMenuBuilder_TaskSettings, AppIcons.Sliders, () => Run(MainFormCommand.TaskSettings)),
            new(Strings.MainMenuBuilder_HotkeySettings, AppIcons.Keyboard, () => Run(MainFormCommand.HotkeySettings)),
            NavigationSeparator,
            new(Strings.MainMenuBuilder_About, AppIcons.Info, () => Run(MainFormCommand.About))
        };
    }

    public IReadOnlyList<MainMenuEntry> BuildTrayMenu()
    {
        List<MainMenuEntry> items = new()
        {
            Parent(Strings.MainMenuBuilder_Capture, AppIcons.Camera, BuildCaptureMenu),
            Parent(Strings.MainMenuBuilder_AfterCaptureTasks, AppIcons.AfterCaptureTasks, BuildTrayAfterCaptureMenu),
            CategoryParent(Strings.MainMenuBuilder_Tools, AppIcons.Wrench, BuildToolCategories),
            MainMenuEntry.Separator(),
            Item(Strings.MainMenuBuilder_History, AppIcons.History, () => Run(MainFormCommand.History)),
            Item(Strings.MainMenuBuilder_ScreenshotsFolder, AppIcons.ScreenshotsFolder, () => Run(MainFormCommand.ScreenshotsFolder)),
            MainMenuEntry.Separator(),
            Item(Strings.MainMenuBuilder_ApplicationSettings, AppIcons.Settings, () => Run(MainFormCommand.ApplicationSettings)),
            Item(Strings.MainMenuBuilder_TaskSettings, AppIcons.Sliders, () => Run(MainFormCommand.TaskSettings)),
            Item(Strings.MainMenuBuilder_HotkeySettings, AppIcons.Keyboard, () => Run(MainFormCommand.HotkeySettings)),
            Item(ApplicationState.Settings.DisableHotkeys ? Strings.MainMenuBuilder_EnableHotkeys : Strings.MainMenuBuilder_DisableHotkeys,
                ApplicationState.Settings.DisableHotkeys ? AppIcons.Keyboard : AppIcons.KeyboardOff,
                () => TaskHelpers.ToggleHotkeys()),
            MainMenuEntry.Separator(),
            Parent(Strings.MainMenuBuilder_RecentItems, AppIcons.RecentItems, BuildRecentItemsMenu,
                ApplicationState.Settings.RecentTasksSave && ApplicationState.Settings.RecentTasksShowInTrayMenu && TaskManager.RecentManager.Tasks.Count > 0),
            Item(Strings.MainMenuBuilder_ShowStohs, AppIcons.Window, MainWindowIntegration.Activate),
            Item(Strings.MainMenuBuilder_Exit, AppIcons.Exit, ApplicationLifecycle.ForceClose)
        };

        return items;
    }

    private IReadOnlyList<MainMenuEntry> BuildCaptureMenu()
    {
        bool autoHide = !_trayMenu;
        return new List<MainMenuEntry>
        {
            Parent(Strings.MainMenuBuilder_Window, AppIcons.Window, BuildWindowMenu),
            Parent(Strings.MainMenuBuilder_Monitor, AppIcons.Monitor, BuildMonitorMenu),
            Item(Strings.MainMenuBuilder_Region, AppIcons.Region, () => new CaptureRegion().Capture(autoHide)),
            Item(Strings.MainMenuBuilder_ScreenRecording, AppIcons.ScreenRecording,
                () => TaskHelpers.StartScreenRecording(ScreenRecordOutput.FFmpeg, ScreenRecordStartMethod.Region)),
            Item(Strings.MainMenuBuilder_ScreenRecordingGif, AppIcons.Film,
                () => TaskHelpers.StartScreenRecording(ScreenRecordOutput.GIF, ScreenRecordStartMethod.Region)),
            Item(Strings.MainMenuBuilder_ScrollingCapture, AppIcons.ScrollingCapture, async () => await TaskHelpers.OpenScrollingCapture()),
            MainMenuEntry.Separator(),
            new MainMenuEntry(Strings.MainMenuBuilder_ShowCursor, AppIcons.Pointer,
                () => ApplicationState.DefaultTaskSettings.CaptureSettings.ShowCursor = !ApplicationState.DefaultTaskSettings.CaptureSettings.ShowCursor,
                isChecked: ApplicationState.DefaultTaskSettings.CaptureSettings.ShowCursor,
                toggleType: MainMenuToggleType.CheckBox),
            Parent(string.Format(Strings.ScreenshotDelay0S, ApplicationState.DefaultTaskSettings.CaptureSettings.ScreenshotDelay.ToString("0.#")),
                AppIcons.Timer, BuildScreenshotDelayMenu)
        };
    }

    internal IReadOnlyList<MainMenuEntry> BuildWindowMenu()
    {
        List<MainMenuEntry> items = new();

        try
        {
            foreach (WindowInfo window in new WindowsList().GetVisibleWindowsList())
            {
                WindowInfo selectedWindow = window;
                string title = selectedWindow.Text.Truncate(50, "...");
                items.Add(Item(title, string.Empty,
                    () => new CaptureWindow(selectedWindow.Handle).Capture(!_trayMenu),
                    bitmapIcon: GetWindowIcon(selectedWindow)));
            }
        }
        catch (Exception e)
        {
            DebugHelper.WriteException(e);
        }

        if (items.Count == 0)
        {
            items.Add(new MainMenuEntry(Strings.MainMenuBuilder_NoWindowsFound, AppIcons.Window, isEnabled: false));
        }

        return items;
    }

    private static byte[]? GetWindowIcon(WindowInfo window)
    {
        using Icon? icon = window.Icon;
        if (icon == null)
        {
            return null;
        }

        using Bitmap bitmap = WindowsImageInterop.FromIcon(icon.Handle);
        using MemoryStream stream = new();
        bitmap.Save(stream, ImageFormat.Png);
        return stream.ToArray();
    }

    internal IReadOnlyList<MainMenuEntry> BuildMonitorMenu()
    {
        List<MainMenuEntry> items = new();
        DesktopScreen[] screens = DesktopScreen.AllScreens;

        for (int i = 0; i < screens.Length; i++)
        {
            Rectangle bounds = screens[i].Bounds;
            string label = $"{i + 1}. {bounds.Width}x{bounds.Height}";
            items.Add(Item(label, i == 0 ? AppIcons.Monitor : AppIcons.Monitor,
                () => new CaptureMonitor(bounds).Capture(!_trayMenu)));
        }

        return items;
    }

    private IReadOnlyList<MainMenuEntry> BuildScreenshotDelayMenu()
    {
        decimal current = ApplicationState.DefaultTaskSettings.CaptureSettings.ScreenshotDelay;
        return Enumerable.Range(0, 6)
            .Select(delay => new MainMenuEntry(
                string.Format(Strings.ScreenshotDelay0S, delay),
                delay == 0 ? AppIcons.TimerOff : AppIcons.Timer,
                () => MainWindowIntegration.SetScreenshotDelay(delay),
                isChecked: Math.Abs(current - delay) < 0.01m,
                toggleType: MainMenuToggleType.Radio))
            .ToArray();
    }

    private static IReadOnlyList<MainMenuEntry> BuildToolsMenu()
    {
        List<MainMenuEntry> items = new();

        foreach (MainMenuCategory category in BuildToolCategories())
        {
            if (items.Count > 0)
            {
                items.Add(MainMenuEntry.Separator());
            }

            items.AddRange(category.Entries);
        }

        return items;
    }

    private static IReadOnlyList<MainMenuCategory> BuildToolCategories() =>
    [
        new(Strings.MainMenuBuilder_ToolCategoryImages,
        [
            Tool(nameof(Strings.MainMenuBuilder_ImageEditor), Strings.MainMenuBuilder_ImageEditor, AppIcons.ImageEditor, () => TaskHelpers.OpenImageEditor()),
            Tool(nameof(Strings.MainMenuBuilder_PhotoEditor), Strings.MainMenuBuilder_PhotoEditor, AppIcons.Layers, () => TaskHelpers.OpenPhotoEditor(),
                badgeText: Strings.MainMenuBuilder_NewBadge),
            Tool(nameof(Strings.MainMenuBuilder_ImageEffects), Strings.MainMenuBuilder_ImageEffects, AppIcons.MagicWand, () => TaskHelpers.OpenImageEffects()),
            Tool(nameof(Strings.MainMenuBuilder_ColorPicker), Strings.MainMenuBuilder_ColorPicker, AppIcons.Palette, () => TaskHelpers.ShowColorPickerDialog()),
            Tool(nameof(Strings.MainMenuBuilder_ScreenColorPicker), Strings.MainMenuBuilder_ScreenColorPicker, AppIcons.ScreenColorPicker, () => TaskHelpers.OpenScreenColorPicker())
        ])
    ];

    private IReadOnlyList<MainMenuEntry> BuildAfterCaptureMenu() => BuildAfterCaptureMenuCore(saveCopyOnly: false);

    private IReadOnlyList<MainMenuEntry> BuildTrayAfterCaptureMenu() => BuildAfterCaptureMenuCore(saveCopyOnly: true);

    private IReadOnlyList<MainMenuEntry> BuildAfterCaptureMenuCore(bool saveCopyOnly)
    {
        AfterCaptureTasks value = ApplicationState.DefaultTaskSettings.GetEffectiveAfterCaptureJob();
        HashSet<AfterCaptureTasks> allowedTasks = (saveCopyOnly ? SaveCopyAfterCaptureTasks : ScreenshotAfterCaptureTasks).ToHashSet();

        return AfterCaptureTaskHelper.GetSelectableTasks()
            .Where(allowedTasks.Contains)
            .Select(task => new MainMenuEntry(
                task.GetLocalizedDescription(),
                GetAfterCaptureTaskIcon(task),
                () => SetDefaultAfterCaptureTask(task, !ApplicationState.DefaultTaskSettings.AfterCaptureJob.HasFlag(task)),
                createChildren: task == AfterCaptureTasks.AddImageEffects ? BuildImageEffectPresetMenu : null,
                isChecked: value.HasFlag(task),
                toggleType: MainMenuToggleType.CheckBox,
                staysOpenOnClick: true,
                boldWhenChecked: true,
                setChecked: enabled => SetDefaultAfterCaptureTask(task, enabled)))
            .ToArray();
    }

    internal static void SetDefaultAfterCaptureTask(AfterCaptureTasks task, bool enabled)
    {
        TaskSettings defaultTaskSettings = ApplicationState.DefaultTaskSettings;

        // The default task always owns its after-capture flags; it must never be
        // treated as inheriting from itself.
        bool wasUsingDefault = defaultTaskSettings.UseDefaultAfterCaptureJob;
        defaultTaskSettings.UseDefaultAfterCaptureJob = true;

        bool currentlyEnabled = defaultTaskSettings.AfterCaptureJob.HasFlag(task);
        bool flagChanged = currentlyEnabled != enabled;

        if (flagChanged)
        {
            defaultTaskSettings.AfterCaptureJob = enabled
                ? defaultTaskSettings.AfterCaptureJob.Add(task)
                : defaultTaskSettings.AfterCaptureJob.Remove(task);
        }

        if (flagChanged || !wasUsingDefault)
        {
            SettingManager.SaveApplicationConfigAsync();
        }

        // Keep inheriting hotkeys in sync in memory so any code path that reads
        // their TaskSettings directly cannot observe the old flags. They remain
        // marked as inheriting, so execution still resolves the current default.
        if (ApplicationState.HotkeysConfigOrNull is { } hotkeysConfig)
        {
            foreach (HotkeySettings hotkey in hotkeysConfig.Hotkeys)
            {
                TaskSettings? taskSettings = hotkey?.TaskSettings;

                if (taskSettings != null && taskSettings.UseDefaultAfterCaptureJob)
                {
                    taskSettings.AfterCaptureJob = defaultTaskSettings.AfterCaptureJob;
                }
            }
        }
    }

    internal static IReadOnlyList<(AfterCaptureTasks Task, string Header, string Icon)> GetAfterCaptureTaskMenuOptions(bool includeUploadTasks = true)
    {
        IEnumerable<AfterCaptureTasks> tasks = Helpers.GetEnums<AfterCaptureTasks>().Skip(1);
        if (!includeUploadTasks)
        {
            tasks = tasks.Except(new[] { AfterCaptureTasks.ShowBeforeUploadWindow, AfterCaptureTasks.UploadImageToHost });
        }

        return tasks.Select(task => (task, task.GetLocalizedDescription(), GetAfterCaptureTaskIcon(task))).ToArray();
    }

    private IReadOnlyList<MainMenuEntry> BuildImageEffectPresetMenu()
    {
        List<MainMenuEntry> items = new();
        List<ImageEffectsLib.ImageEffectPreset>? presets = ApplicationState.DefaultTaskSettings.ImageSettings.ImageEffectPresets;

        if (presets != null)
        {
            for (int i = 0; i < presets.Count; i++)
            {
                int index = i;
                ImageEffectsLib.ImageEffectPreset? preset = presets[i];
                if (preset != null)
                {
                    items.Add(new MainMenuEntry(preset.ToString(), string.Empty,
                        () => ApplicationState.DefaultTaskSettings.ImageSettings.SelectedImageEffectPreset = index,
                        isChecked: index == ApplicationState.DefaultTaskSettings.ImageSettings.SelectedImageEffectPreset,
                        toggleType: MainMenuToggleType.Radio,
                        staysOpenOnClick: true,
                        boldWhenChecked: true));
                }
            }
        }

        if (items.Count == 0)
        {
            items.Add(new MainMenuEntry(Strings.MainMenuBuilder_NoImageEffectPresets, string.Empty, isEnabled: false));
        }

        return items;
    }

    internal static string GetAfterCaptureTaskIcon(AfterCaptureTasks task) => task switch
    {
        AfterCaptureTasks.ShowQuickTaskMenu => AppIcons.Menu,
        AfterCaptureTasks.ShowAfterCaptureWindow => AppIcons.Window,
        AfterCaptureTasks.BeautifyImage => AppIcons.ImageBeautifier,
        AfterCaptureTasks.AddImageEffects => AppIcons.MagicWand,
        AfterCaptureTasks.AnnotateImage => AppIcons.ImageEditor,
        AfterCaptureTasks.OpenInPhotoEditor => AppIcons.Layers,
        AfterCaptureTasks.CopyImageToClipboard => AppIcons.ClipboardImage,
        AfterCaptureTasks.PinToScreen => AppIcons.Pin,
        AfterCaptureTasks.SendImageToPrinter => AppIcons.Printer,
        AfterCaptureTasks.SaveImageToFile => AppIcons.Save,
        AfterCaptureTasks.SaveImageToFileWithDialog => AppIcons.SaveAs,
        AfterCaptureTasks.SaveThumbnailImageToFile => AppIcons.ImageDownload,
        AfterCaptureTasks.PerformActions => AppIcons.Terminal,
        AfterCaptureTasks.CopyFileToClipboard => AppIcons.ClipboardCopy,
        AfterCaptureTasks.CopyFilePathToClipboard => AppIcons.ClipboardList,
        AfterCaptureTasks.CopyFolderPathToClipboard => AppIcons.FolderBookmark,
        AfterCaptureTasks.ShowInExplorer => AppIcons.FolderOpen,
        AfterCaptureTasks.AnalyzeImage => AppIcons.Robot,
        AfterCaptureTasks.ScanQRCode => AppIcons.QrCode,
        AfterCaptureTasks.DoOCR => AppIcons.TextRecognition,
        AfterCaptureTasks.ShowBeforeUploadWindow => AppIcons.Window,
        AfterCaptureTasks.UploadImageToHost => AppIcons.CloudUpload,
        AfterCaptureTasks.DeleteFile => AppIcons.Trash,
        _ => AppIcons.Circle
    };

    private static IReadOnlyList<MainMenuEntry> BuildRecentItemsMenu()
    {
        IEnumerable<RecentTask> tasks = TaskManager.RecentManager.Tasks;
        if (ApplicationState.Settings.RecentTasksTrayMenuMostRecentFirst)
        {
            tasks = tasks.Reverse();
        }

        return tasks.Select(task => Parent(task.TrayMenuText, GetRecentTaskIcon(task), () => new List<MainMenuEntry>
        {
            Item(Strings.MainMenuBuilder_Copy, AppIcons.Copy, task.Copy),
            Item(Strings.MainMenuBuilder_Open, AppIcons.ExternalLink, task.Open)
        })).ToArray();
    }

    private static string GetRecentTaskIcon(RecentTask task)
    {
        if (!string.IsNullOrEmpty(task.ShortenedURL) || !string.IsNullOrEmpty(task.URL)) return AppIcons.Link;
        if (FileHelpers.IsVideoFile(task.FilePath)) return AppIcons.FileVideo;
        if (FileHelpers.IsTextFile(task.FilePath)) return AppIcons.FileText;
        if (FileHelpers.IsImageFile(task.FilePath)) return AppIcons.FileImage;
        return AppIcons.File;
    }

    private static void Run(MainFormCommand command) => MainWindowIntegration.ExecuteCommand(command);

    private static MainMenuEntry Item(string header, string icon, Action execute, bool isVisible = true, byte[]? bitmapIcon = null) =>
        new(header, icon, execute, isVisible: isVisible, bitmapIcon: bitmapIcon);

    private static MainMenuEntry Item(string header, string icon, Func<Task> execute, bool isVisible = true) =>
        new(header, icon, execute, isVisible: isVisible);

    private static MainMenuEntry Tool(string id, string header, string icon, Action execute, string? badgeText = null) =>
        new(header, icon, execute, id: id, badgeText: badgeText);

    private static MainMenuEntry Tool(string id, string header, string icon, Func<Task> execute) =>
        new(header, icon, execute, id: id);

    private static MainMenuEntry Parent(string header, string icon, Func<IReadOnlyList<MainMenuEntry>> children, bool isVisible = true) =>
        new(header, icon, createChildren: children, isVisible: isVisible);

    private static MainMenuEntry CategoryParent(string header, string icon,
        Func<IReadOnlyList<MainMenuCategory>> categories, bool isVisible = true) =>
        new(header, icon, createCategories: categories, isVisible: isVisible);

    private static MainMenuEntry Parent(string headerFormat, Func<string> createAccentText, string icon,
        Func<IReadOnlyList<MainMenuEntry>> children, bool isVisible = true)
    {
        string CreateHeader() => string.Format(headerFormat, createAccentText());
        return new MainMenuEntry(CreateHeader(), icon, createChildren: children, isVisible: isVisible,
            createHeader: CreateHeader, createAccentText: createAccentText);
    }

}
