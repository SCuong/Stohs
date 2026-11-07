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

using Stohs.HistoryLib;
using Stohs.UploadersLib;
using System;

namespace Stohs;

internal static class ApplicationState
{
    private static ApplicationConfig? _settings;
    private static volatile UploadersConfig? _uploadersConfig;
    private static HotkeysConfig? _hotkeysConfig;
    private static volatile HistoryManagerSQLite? _historyManager;

    internal static ApplicationConfig Settings
    {
        get => _settings ?? throw new InvalidOperationException("Application settings have not been loaded.");
        set => _settings = value;
    }

    internal static ApplicationConfig? SettingsOrNull => _settings;
    internal static TaskSettings DefaultTaskSettings { get; set; } = null!;

    internal static UploadersConfig UploadersConfig
    {
        // Uploader settings are only required by upload flows. Loading them on
        // first use keeps the potentially large JSON file and its DPAPI setup
        // out of the startup path.
        get => SettingManager.EnsureUploadersConfigLoaded();
        set => _uploadersConfig = value;
    }

    /// <summary>
    /// Uploader settings when they have already been loaded. Shutdown and save
    /// paths use this so they never force a lazy load just to write defaults.
    /// </summary>
    internal static UploadersConfig? UploadersConfigIfLoaded => _uploadersConfig;

    /// <summary>
    /// Uploader settings for callers that treat a missing config as "not ready".
    /// Loads on first use once application settings are available so optional
    /// flows such as custom uploader import keep working after startup.
    /// </summary>
    internal static UploadersConfig? UploadersConfigOrNull =>
        _uploadersConfig ?? (SettingsOrNull != null ? SettingManager.EnsureUploadersConfigLoaded() : null);

    internal static HotkeysConfig HotkeysConfig
    {
        get => _hotkeysConfig ?? throw new InvalidOperationException("Hotkey settings have not been loaded.");
        set => _hotkeysConfig = value;
    }

    internal static HotkeysConfig? HotkeysConfigOrNull => _hotkeysConfig;

    /// <summary>
    /// History is only needed when a task result is recorded or a history
    /// window is opened. The SQLite database is opened lazily on first use.
    /// </summary>
    internal static HistoryManagerSQLite HistoryManager
    {
        get => SettingManager.EnsureHistoryManager();
        set => _historyManager = value;
    }

    /// <summary>History manager when it is already open, without opening SQLite.</summary>
    internal static HistoryManagerSQLite? HistoryManagerIfLoaded => _historyManager;

    internal static HotkeyManager? HotkeyManager { get; set; }
    internal static WatchFolderManager? WatchFolderManager { get; set; }
    internal static StohsUpdateManager UpdateManager { get; set; } = null!;
}
