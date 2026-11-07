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

using Avalonia.Media.Imaging;
using Avalonia.Threading;
using Stohs.AvaloniaUI.Imaging;
using Stohs.HelpersLib;
using Stohs.Icons;
using Stohs.Localization;
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Threading.Tasks;
using DrawingBitmap = SkiaSharp.SKBitmap;

namespace Stohs;

internal sealed class ThumbnailItemViewModel : INotifyPropertyChanged, IDisposable
{
    private int _refreshVersion;
    private Bitmap? _thumbnail;
    private string? _thumbnailSourcePath;
    private DateTime _thumbnailSourceWriteTimeUtc;
    private long _thumbnailSourceLength;
    private int _thumbnailWidth;
    private int _thumbnailHeight;
    private string? _pendingThumbnailSourcePath;
    private int _pendingThumbnailWidth;
    private int _pendingThumbnailHeight;
    private bool _isSelected;
    private string _title = string.Empty;
    private string _status = string.Empty;
    private string _details = string.Empty;
    private string _placeholderIcon = AppIcons.File;
    private double _progress;
    private bool _isProgressVisible;
    private bool _isFailed;
    private bool _isCombineTarget;

    public WorkerTask Task { get; }
    public int Width => Math.Max(96, ApplicationState.Settings.ThumbnailSize.Width);
    public int Height => Math.Max(72, ApplicationState.Settings.ThumbnailSize.Height);
    public bool ShowTitle => ApplicationState.Settings.ShowThumbnailTitle;
    public bool ShowTitleAbove => ShowTitle && ApplicationState.Settings.ThumbnailTitleLocation == ThumbnailTitleLocation.Top;
    public bool ShowTitleBelow => ShowTitle && ApplicationState.Settings.ThumbnailTitleLocation == ThumbnailTitleLocation.Bottom;

    public Bitmap? Thumbnail
    {
        get => _thumbnail;
        private set
        {
            if (ReferenceEquals(_thumbnail, value))
            {
                return;
            }

            Bitmap? old = _thumbnail;
            _thumbnail = value;
            OnPropertyChanged();
            OnPropertyChanged(nameof(HasThumbnail));
            OnPropertyChanged(nameof(HasNoThumbnail));
            OnPropertyChanged(nameof(ShowPlayIcon));
            old?.Dispose();
        }
    }

    public bool HasThumbnail => Thumbnail != null;
    public bool HasNoThumbnail => Thumbnail == null;
    public bool IsVideo => FileHelpers.IsVideoFile(Task.Info?.FilePath ?? Task.Info?.FileName);
    public bool ShowPlayIcon => HasThumbnail && IsVideo;
    public bool IsClickable
    {
        get
        {
            TaskInfo? info = Task.Info;
            string? filePath = info?.FilePath;

            return ApplicationState.Settings.ThumbnailClickAction switch
            {
                ThumbnailViewClickAction.Default => !string.IsNullOrEmpty(filePath) && File.Exists(filePath),
                ThumbnailViewClickAction.OpenImageViewer => !string.IsNullOrEmpty(filePath) &&
                    File.Exists(filePath) && FileHelpers.IsImageFile(filePath),
                ThumbnailViewClickAction.OpenFile => !string.IsNullOrEmpty(filePath) && File.Exists(filePath),
                ThumbnailViewClickAction.OpenFolder => !string.IsNullOrEmpty(filePath),
                ThumbnailViewClickAction.OpenURL => !string.IsNullOrWhiteSpace(info?.Result?.ToString()),
                ThumbnailViewClickAction.EditImage => !string.IsNullOrEmpty(filePath) &&
                    File.Exists(filePath) && FileHelpers.IsImageFile(filePath),
                _ => false
            };
        }
    }

    public bool IsSelected
    {
        get => _isSelected;
        set
        {
            if (_isSelected != value)
            {
                _isSelected = value;
                OnPropertyChanged();
            }
        }
    }

    public string Title
    {
        get => _title;
        private set => SetField(ref _title, value);
    }

    public string Status
    {
        get => _status;
        private set => SetField(ref _status, value);
    }

    public string Details
    {
        get => _details;
        private set => SetField(ref _details, value);
    }

    public string PlaceholderIcon
    {
        get => _placeholderIcon;
        private set => SetField(ref _placeholderIcon, value);
    }

    public double Progress
    {
        get => _progress;
        private set => SetField(ref _progress, value);
    }

    public bool IsProgressVisible
    {
        get => _isProgressVisible;
        private set => SetField(ref _isProgressVisible, value);
    }

    public bool IsFailed
    {
        get => _isFailed;
        private set => SetField(ref _isFailed, value);
    }

    public bool IsCombineTarget
    {
        get => _isCombineTarget;
        set => SetField(ref _isCombineTarget, value);
    }

    public ThumbnailItemViewModel(WorkerTask task)
    {
        Task = task;
        Refresh();
    }

    public void Refresh()
    {
        RefreshMetadata();

        string? filePath = Task.Info?.FilePath;

        if (!string.IsNullOrEmpty(filePath) && File.Exists(filePath) &&
            (FileHelpers.IsImageFile(filePath) || FileHelpers.IsVideoFile(filePath)))
        {
            StartThumbnailRefresh(filePath, null);
        }
    }

    public void RefreshFromOwnedImage(DrawingBitmap image)
    {
        RefreshMetadata();
        StartThumbnailRefresh(null, image);
    }

    /// <summary>
    /// Creates the small Avalonia preview while the source bitmap is still owned by the
    /// ImageReady event. This avoids a second full-resolution copy in the main window.
    /// </summary>
    public static Bitmap CreateThumbnailPreview(DrawingBitmap image)
    {
        return BitmapConversionHelpers.CreatePreview(image,
            new Avalonia.PixelSize(Math.Max(96, ApplicationState.Settings.ThumbnailSize.Width),
                Math.Max(72, ApplicationState.Settings.ThumbnailSize.Height)));
    }

    /// <summary>
    /// Takes ownership of an already-created preview and invalidates any pending file decode.
    /// </summary>
    public void RefreshFromPreview(Bitmap preview)
    {
        RefreshMetadata();

        _refreshVersion++;
        _pendingThumbnailSourcePath = null;
        _pendingThumbnailWidth = 0;
        _pendingThumbnailHeight = 0;
        _thumbnailSourcePath = null;
        _thumbnailSourceWriteTimeUtc = default;
        _thumbnailSourceLength = 0;
        _thumbnailWidth = Width;
        _thumbnailHeight = Height;

        Thumbnail = preview;
    }

    private void RefreshMetadata()
    {
        TaskInfo? info = Task.Info;

        Title = !string.IsNullOrEmpty(info?.FileName) ? info.FileName : Path.GetFileName(info?.FilePath) ?? Strings.ThumbnailItemViewModel_UntitledTask;
        Status = !string.IsNullOrEmpty(info?.Status) ? info.Status : Task.Status.ToString();
        Details = info?.ToString() ?? string.Empty;
        Progress = info?.Progress?.Percentage ?? 0;
        IsProgressVisible = Task.IsWorking && info?.Progress != null;
        IsFailed = Task.Status == TaskStatus.Failed;
        PlaceholderIcon = GetPlaceholderIcon(info?.FilePath ?? info?.FileName);
        OnPropertyChanged(nameof(IsVideo));
        OnPropertyChanged(nameof(ShowPlayIcon));
        OnPropertyChanged(nameof(IsClickable));
    }

    public void RefreshSettings()
    {
        OnPropertyChanged(nameof(Width));
        OnPropertyChanged(nameof(Height));
        OnPropertyChanged(nameof(ShowTitle));
        OnPropertyChanged(nameof(ShowTitleAbove));
        OnPropertyChanged(nameof(ShowTitleBelow));
        RefreshMetadata();

        // Settings refreshes happen for theme/menu updates too. StartThumbnailRefresh only
        // stats the file and reuses the existing preview when path, size and timestamp match.
        string? filePath = Task.Info?.FilePath;
        if (!string.IsNullOrEmpty(filePath) && File.Exists(filePath) &&
            (FileHelpers.IsImageFile(filePath) || FileHelpers.IsVideoFile(filePath)))
        {
            StartThumbnailRefresh(filePath, null);
        }
    }

    private void StartThumbnailRefresh(string? filePath, DrawingBitmap? image)
    {
        int width = Width;
        int height = Height;

        // TaskChanged fires repeatedly while a task runs. Keep the existing preview when the
        // source file and thumbnail size have not changed instead of decoding it again, and
        // coalesce requests while a decode for the same file/size is still in flight.
        if (image == null && (HasCurrentFileThumbnail(filePath, width, height) ||
            HasPendingFileThumbnail(filePath, width, height)))
        {
            return;
        }

        int version = ++_refreshVersion;
        _thumbnailWidth = width;
        _thumbnailHeight = height;

        if (image == null)
        {
            _pendingThumbnailSourcePath = filePath;
            _pendingThumbnailWidth = width;
            _pendingThumbnailHeight = height;
        }
        else
        {
            _pendingThumbnailSourcePath = null;
        }

        _ = RefreshThumbnailAsync(version, width, height, filePath, image);
    }

    private bool HasCurrentFileThumbnail(string? filePath, int width, int height)
    {
        if (_thumbnail == null || string.IsNullOrEmpty(filePath) ||
            _thumbnailWidth != width || _thumbnailHeight != height ||
            !string.Equals(_thumbnailSourcePath, filePath, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        try
        {
            FileInfo fileInfo = new(filePath);
            return fileInfo.LastWriteTimeUtc == _thumbnailSourceWriteTimeUtc &&
                fileInfo.Length == _thumbnailSourceLength;
        }
        catch
        {
            return false;
        }
    }

    private bool HasPendingFileThumbnail(string? filePath, int width, int height) =>
        !string.IsNullOrEmpty(filePath) &&
        string.Equals(_pendingThumbnailSourcePath, filePath, StringComparison.OrdinalIgnoreCase) &&
        _pendingThumbnailWidth == width &&
        _pendingThumbnailHeight == height;

    private async Task RefreshThumbnailAsync(int version, int width, int height, string? filePath, DrawingBitmap? image)
    {
        DateTime sourceWriteTimeUtc = default;
        long sourceLength = 0;

        if (!string.IsNullOrEmpty(filePath))
        {
            try
            {
                FileInfo fileInfo = new(filePath);
                sourceWriteTimeUtc = fileInfo.LastWriteTimeUtc;
                sourceLength = fileInfo.Length;
            }
            catch
            {
                // The thumbnail decode below will handle missing/unreadable files.
            }
        }

        Bitmap? bitmap = null;

        try
        {
            bitmap = await System.Threading.Tasks.Task.Run(() => CreateThumbnail(width, height, filePath, image));
        }
        catch (Exception e)
        {
            // CreateThumbnail disposes the owned bitmap; keep the item retryable on the next
            // TaskChanged instead of leaving a permanently pending request.
            DebugHelper.WriteException(e);
            image?.Dispose();
        }

        await Dispatcher.UIThread.InvokeAsync(() =>
        {
            if (version == _refreshVersion)
            {
                _pendingThumbnailSourcePath = null;

                if (bitmap != null)
                {
                    Thumbnail = bitmap;

                    if (string.IsNullOrEmpty(filePath))
                    {
                        _thumbnailSourcePath = null;
                        _thumbnailSourceWriteTimeUtc = default;
                        _thumbnailSourceLength = 0;
                    }
                    else
                    {
                        _thumbnailSourcePath = filePath;
                        _thumbnailSourceWriteTimeUtc = sourceWriteTimeUtc;
                        _thumbnailSourceLength = sourceLength;
                    }
                }
            }
            else
            {
                bitmap?.Dispose();
            }
        });
    }

    private static Bitmap? CreateThumbnail(int width, int height, string? filePath, DrawingBitmap? image)
    {
        try
        {
            if (image != null)
            {
                return BitmapConversionHelpers.CreatePreview(image, new Avalonia.PixelSize(width, height));
            }

            if (!string.IsNullOrEmpty(filePath) && File.Exists(filePath) && FileHelpers.IsImageFile(filePath))
            {
                using FileStream stream = File.Open(filePath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                Bitmap decoded = Bitmap.DecodeToWidth(stream, width, BitmapInterpolationMode.HighQuality);

                // DecodeToWidth only bounds the width. Tall captures would otherwise retain a
                // very large preview; fall back to height-bounded decoding for those.
                if (decoded.PixelSize.Height <= height)
                {
                    return decoded;
                }

                decoded.Dispose();
                stream.Position = 0;
                return Bitmap.DecodeToHeight(stream, height, BitmapInterpolationMode.HighQuality);
            }

            if (!string.IsNullOrEmpty(filePath) && File.Exists(filePath) && FileHelpers.IsVideoFile(filePath))
            {
                using DrawingBitmap? shellThumbnail = NativeMethods.GetFileThumbnail(filePath, new System.Drawing.Size(width, height));

                if (shellThumbnail != null)
                {
                    return BitmapConversionHelpers.CreatePreview(shellThumbnail, new Avalonia.PixelSize(width, height));
                }
            }
        }
        catch (Exception e)
        {
            DebugHelper.WriteException(e);
        }
        finally
        {
            image?.Dispose();
        }

        return null;
    }

    private static string GetPlaceholderIcon(string? filePath)
    {
        if (string.IsNullOrEmpty(filePath)) return AppIcons.File;
        if (FileHelpers.IsVideoFile(filePath)) return AppIcons.FileVideo;
        if (FileHelpers.IsTextFile(filePath)) return AppIcons.FileText;
        if (FileHelpers.IsImageFile(filePath)) return AppIcons.FileImage;
        return AppIcons.File;
    }

    public void Dispose()
    {
        _refreshVersion++;
        Thumbnail?.Dispose();
        _thumbnail = null;
        _thumbnailSourcePath = null;
        _thumbnailSourceWriteTimeUtc = default;
        _thumbnailSourceLength = 0;
        _thumbnailWidth = 0;
        _thumbnailHeight = 0;
        _pendingThumbnailSourcePath = null;
        _pendingThumbnailWidth = 0;
        _pendingThumbnailHeight = 0;

        // Drop binding/event subscribers so a removed item cannot be kept alive by its view.
        PropertyChanged = null;
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    private void SetField<T>(ref T field, T value, [CallerMemberName] string? propertyName = null)
    {
        if (!EqualityComparer<T>.Default.Equals(field, value))
        {
            field = value;
            OnPropertyChanged(propertyName);
        }
    }

    private void OnPropertyChanged([CallerMemberName] string? propertyName = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(propertyName));
}

internal sealed class HotkeyTipViewModel
{
    public bool IsRegistered { get; }
    public string Hotkey { get; }
    public string Description { get; }

    public HotkeyTipViewModel(HotkeySettings hotkey)
    {
        IsRegistered = hotkey.HotkeyInfo.Status == HotkeyStatus.Registered;
        Hotkey = hotkey.HotkeyInfo.ToString();
        Description = hotkey.TaskSettings.ToString();
    }
}
