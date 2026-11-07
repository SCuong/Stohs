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

using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Media.Imaging;
using Stohs.AvaloniaUI.Theming;
using Stohs.HelpersLib;
using Stohs.Localization;
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using DrawingBitmap = SkiaSharp.SKBitmap;
using DrawingImageFormat = SkiaSharp.SKEncodedImageFormat;

namespace Stohs;

public readonly record struct AfterCaptureWindowResult(bool Accepted, string? FileName);

public partial class AfterCaptureWindow : Window
{
    private readonly DrawingBitmap? _sourceImage;
    private readonly DrawingBitmap? _ownedSourceImage;
    private Bitmap? _previewBitmap;

    public TaskSettings TaskSettings { get; }
    public IReadOnlyList<AfterCaptureTaskOption> AfterCaptureOptions { get; }
    public AfterCaptureWindowResult Result { get; private set; }

    public AfterCaptureWindow() : this(global::Stohs.TaskSettings.GetDefaultTaskSettings(), null, null)
    {
    }

    public AfterCaptureWindow(TaskSettings taskSettings, TaskMetadata? metadata, string? filePath)
    {
        TaskSettings = taskSettings;
        AfterCaptureOptions = CreateAfterCaptureOptions(GetEffectiveAfterCaptureJob(taskSettings));

        InitializeComponent();
        DataContext = this;
        RequestedThemeVariant = ThemeManager.GetCurrentTheme();

        string fileName;
        if (!string.IsNullOrEmpty(filePath))
        {
            fileName = Path.GetFileNameWithoutExtension(filePath);
            if (FileHelpers.IsImageFile(filePath))
            {
                _ownedSourceImage = SkiaImageHelpers.LoadImage(filePath);
                _sourceImage = _ownedSourceImage;
            }
        }
        else
        {
            _sourceImage = metadata?.Image;
            fileName = TaskHelpers.GetFileName(taskSettings, null, metadata);
        }

        FileNameTextBox.Text = fileName;
        CopyButton.IsEnabled = metadata?.Image != null;
        LoadPreview(filePath);

        Opened += OnOpened;
        Closed += OnClosed;
    }

    private void OnOpened(object? sender, EventArgs e)
    {
        Activate();
        FileNameTextBox.Focus();
        FileNameTextBox.SelectAll();
    }

    private void LoadPreview(string? filePath)
    {
        if (_sourceImage != null)
        {
            using MemoryStream stream = new();
            _sourceImage.Save(stream, DrawingImageFormat.Png);
            stream.Position = 0;
            _previewBitmap = new Bitmap(stream);
            PreviewImage.Source = _previewBitmap;
            PreviewImage.IsVisible = true;
            EmptyPreview.IsVisible = false;
            ImageSizeText.Text = $"{_sourceImage.Width} × {_sourceImage.Height}";
            ImageSizeBadge.IsVisible = true;
            return;
        }

        PreviewImage.IsVisible = false;
        ImageSizeBadge.IsVisible = false;
        EmptyPreview.IsVisible = true;
        EmptyPreviewText.Text = string.IsNullOrEmpty(filePath)
            ? Strings.AfterCaptureWindow_NoPreview
            : Path.GetFileName(filePath);
    }

    private static AfterCaptureTasks GetEffectiveAfterCaptureJob(TaskSettings taskSettings)
    {
        // Safe task settings already contain the effective flags (including a
        // quick-task preset selection). Raw settings that still inherit the
        // default must resolve the current default instead of a stale copy.
        if (!taskSettings.IsSafeTaskSettings && taskSettings.UseDefaultAfterCaptureJob && ApplicationState.DefaultTaskSettings != null)
        {
            return ApplicationState.DefaultTaskSettings.AfterCaptureJob;
        }

        return taskSettings.AfterCaptureJob;
    }

    private static IReadOnlyList<AfterCaptureTaskOption> CreateAfterCaptureOptions(AfterCaptureTasks selected)
    {
        AfterCaptureTasks[] ignored =
        [
            AfterCaptureTasks.ShowQuickTaskMenu,
            AfterCaptureTasks.ShowAfterCaptureWindow
        ];

        return AfterCaptureTaskHelper.GetSelectableTasks()
            .Where(task => !ignored.Contains(task))
            .Select(task => new AfterCaptureTaskOption(task, task.GetLocalizedDescription(), selected.HasFlag(task)))
            .ToArray();
    }

    private void OnContinueClick(object? sender, RoutedEventArgs e)
    {
        AfterCaptureTasks afterCaptureTasks = AfterCaptureTasks.None;
        foreach (AfterCaptureTaskOption option in AfterCaptureOptions.Where(option => option.IsChecked))
        {
            afterCaptureTasks |= (AfterCaptureTasks)option.Value;
        }

        ApplyAfterCaptureSelection(afterCaptureTasks);
        AcceptAndClose();
    }

    private void OnCopyClick(object? sender, RoutedEventArgs e)
    {
        ApplyAfterCaptureSelection(AfterCaptureTasks.CopyImageToClipboard);
        AcceptAndClose();
    }

    private void ApplyAfterCaptureSelection(AfterCaptureTasks afterCaptureTasks)
    {
        bool isDefaultTaskSettings = ReferenceEquals(TaskSettings, ApplicationState.DefaultTaskSettings);
        AfterCaptureTasks inheritedAfterCaptureJob = ApplicationState.DefaultTaskSettings?.AfterCaptureJob ?? afterCaptureTasks;

        // If the user changed the inherited flags, record an explicit override
        // before writing the new value so a later default-resolution pass cannot
        // discard their choice. Leaving the selection identical to the default
        // keeps inheritance intact. The default task settings itself must never
        // be marked as inheriting from itself.
        if (!isDefaultTaskSettings &&
            TaskSettings.UseDefaultAfterCaptureJob &&
            afterCaptureTasks != inheritedAfterCaptureJob)
        {
            TaskSettings.UseDefaultAfterCaptureJob = false;
        }

        TaskSettings.AfterCaptureJob = afterCaptureTasks;
    }

    private void AcceptAndClose()
    {
        Result = new AfterCaptureWindowResult(true, FileNameTextBox.Text ?? string.Empty);
        Close();
    }

    private void OnCancelClick(object? sender, RoutedEventArgs e) => Close();

    private void OnPreviewPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (_sourceImage != null &&
            e.GetCurrentPoint(PreviewSurface).Properties.PointerUpdateKind == PointerUpdateKind.LeftButtonPressed)
        {
            ImageViewerWindowIntegration.ShowImage(_sourceImage);
            e.Handled = true;
        }
    }

    private void OnCopyPreviewClick(object? sender, RoutedEventArgs e)
    {
        if (_sourceImage != null)
        {
            ClipboardHelpers.CopyImage(_sourceImage);
        }
    }

    private void OnClosed(object? sender, EventArgs e)
    {
        _previewBitmap?.Dispose();
        _previewBitmap = null;
        _ownedSourceImage?.Dispose();
    }
}

public sealed class AfterCaptureTaskOption
{
    public Enum Value { get; }
    public string Label { get; }
    public bool IsChecked { get; set; }

    public AfterCaptureTaskOption(Enum value, string label, bool isChecked)
    {
        Value = value;
        Label = label;
        IsChecked = isChecked;
    }
}
