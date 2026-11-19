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

using Stohs.AvaloniaUI.Theming;
using Stohs.HelpersLib;
using Stohs.HistoryLib;
using Stohs.Localization;
using Stohs.ScreenCaptureLib;
using Stohs.UploadersLib;
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using MessageBox = Stohs.AvaloniaUI.MessageBox;
using MessageBoxButtons = Stohs.AvaloniaUI.MessageBoxButtons;
using MessageBoxIcon = Stohs.AvaloniaUI.MessageBoxIcon;

namespace Stohs
{
    internal static class SettingManager
    {
        private const string ApplicationConfigFileName = "ApplicationConfig.json";

        private static string ApplicationConfigFilePath
        {
            get
            {
                if (StartupOptions.Sandbox) return null;

                return Path.Combine(AppPaths.PersonalFolder, ApplicationConfigFileName);
            }
        }

        private const string UploadersConfigFileNamePrefix = "UploadersConfig";
        private const string UploadersConfigFileNameExtension = "json";
        private const string UploadersConfigFileName = UploadersConfigFileNamePrefix + "." + UploadersConfigFileNameExtension;

        private static string UploadersConfigFilePath
        {
            get
            {
                if (StartupOptions.Sandbox) return null;

                string uploadersConfigFolder;

                if (Settings != null && !string.IsNullOrEmpty(Settings.CustomUploadersConfigPath))
                {
                    uploadersConfigFolder = FileHelpers.ExpandFolderVariables(Settings.CustomUploadersConfigPath);
                }
                else
                {
                    uploadersConfigFolder = AppPaths.PersonalFolder;
                }

                string uploadersConfigFileName = GetUploadersConfigFileName(uploadersConfigFolder);

                return Path.Combine(uploadersConfigFolder, uploadersConfigFileName);
            }
        }

        private const string HotkeysConfigFileName = "HotkeysConfig.json";

        private static string HotkeysConfigFilePath
        {
            get
            {
                if (StartupOptions.Sandbox) return null;

                string hotkeysConfigFolder;

                if (Settings != null && !string.IsNullOrEmpty(Settings.CustomHotkeysConfigPath))
                {
                    hotkeysConfigFolder = FileHelpers.ExpandFolderVariables(Settings.CustomHotkeysConfigPath);
                }
                else
                {
                    hotkeysConfigFolder = AppPaths.PersonalFolder;
                }

                return Path.Combine(hotkeysConfigFolder, HotkeysConfigFileName);
            }
        }

        public static string BackupFolder => Path.Combine(AppPaths.PersonalFolder, "Backup");

        private static ApplicationConfig Settings { get => ApplicationState.SettingsOrNull; set => ApplicationState.Settings = value; }
        private static TaskSettings DefaultTaskSettings { get => ApplicationState.DefaultTaskSettings; set => ApplicationState.DefaultTaskSettings = value; }
        private static UploadersConfig UploadersConfigIfLoaded => ApplicationState.UploadersConfigIfLoaded;
        private static HotkeysConfig HotkeysConfig { get => ApplicationState.HotkeysConfigOrNull; set => ApplicationState.HotkeysConfig = value; }

        private static readonly object uploadersConfigLock = new object();
        private static readonly object historyLock = new object();
        private static ManualResetEvent hotkeysConfigResetEvent = new ManualResetEvent(false);

        public static void LoadInitialSettings()
        {
            LoadApplicationConfig();

            Task.Run(() =>
            {
                // Uploader settings are intentionally not loaded here. They are
                // only needed by upload flows and are loaded lazily by
                // EnsureUploadersConfigLoaded/WaitUploadersConfig.
                LoadHotkeysConfig();
                hotkeysConfigResetEvent.Set();
            });
        }

        public static void WaitUploadersConfig()
        {
            EnsureUploadersConfigLoaded();
        }

        internal static UploadersConfig EnsureUploadersConfigLoaded()
        {
            UploadersConfig uploadersConfig = ApplicationState.UploadersConfigIfLoaded;

            if (uploadersConfig != null)
            {
                return uploadersConfig;
            }

            lock (uploadersConfigLock)
            {
                uploadersConfig = ApplicationState.UploadersConfigIfLoaded;

                if (uploadersConfig != null)
                {
                    return uploadersConfig;
                }

                if (ApplicationState.SettingsOrNull == null)
                {
                    throw new InvalidOperationException("Application settings must be loaded before uploader settings.");
                }

                LoadUploadersConfigCore(true);
                DebugHelper.WriteLine("Uploader settings loaded on first use.");
                return ApplicationState.UploadersConfigIfLoaded ??
                    throw new InvalidOperationException("Uploader settings could not be loaded.");
            }
        }

        public static void WaitHotkeysConfig()
        {
            if (HotkeysConfig == null)
            {
                hotkeysConfigResetEvent.WaitOne();
            }
        }

        public static void LoadApplicationConfig(bool fallbackSupport = true)
        {
            Settings = ApplicationConfig.Load(ApplicationConfigFilePath, BackupFolder, fallbackSupport);
            Settings.CreateBackup = true;
            Settings.CreateWeeklyBackup = true;
            Settings.SettingsSaveFailed += Settings_SettingsSaveFailed;
            DefaultTaskSettings = Settings.DefaultTaskSettings;
            ApplicationConfigBackwardCompatibilityTasks();
            Settings.ThemeOptions ??= new ApplicationThemeOptions();
            ThemeManager.Configure(Settings.ThemeOptions);

            // History is opened lazily on first use (recording a task result,
            // opening History/Stats, exporting, or importing). This keeps the
            // SQLite database open and its schema checks out of startup.
        }

        private static void Settings_SettingsSaveFailed(Exception e)
        {
            string message;

            if (e is UnauthorizedAccessException || e is FileNotFoundException)
            {
                message = Strings.YourAntiVirusSoftwareOrTheControlledFolderAccessFeatureInWindowsCouldBeBlockingStohs;
            }
            else
            {
                message = e.Message;
            }

            TaskHelpers.ShowNotificationTip(message, "Stohs - " + Strings.FailedToSaveSettings, 5000);
        }

        public static void LoadUploadersConfig(bool fallbackSupport = true)
        {
            lock (uploadersConfigLock)
            {
                LoadUploadersConfigCore(fallbackSupport);
            }
        }

        private static void LoadUploadersConfigCore(bool fallbackSupport)
        {
            UploadersConfig uploadersConfig = UploadersConfig.Load(UploadersConfigFilePath, BackupFolder, fallbackSupport);
            uploadersConfig.CreateBackup = true;
            uploadersConfig.CreateWeeklyBackup = true;
            uploadersConfig.SupportDPAPIEncryption = true;
            UploadersConfigBackwardCompatibilityTasks(uploadersConfig);
            ApplicationState.UploadersConfig = uploadersConfig;
        }

        public static void LoadHotkeysConfig(bool fallbackSupport = true)
        {
            HotkeysConfig = HotkeysConfig.Load(HotkeysConfigFilePath, BackupFolder, fallbackSupport);
            HotkeysConfig.CreateBackup = true;
            HotkeysConfig.CreateWeeklyBackup = true;
            HotkeysConfigBackwardCompatibilityTasks();
        }

        public static void LoadAllSettings()
        {
            LoadApplicationConfig();
            LoadUploadersConfig();
            LoadHotkeysConfig();
        }

        private static string GetUploadersConfigFileName(string destinationFolder)
        {
            if (string.IsNullOrEmpty(destinationFolder))
            {
                return UploadersConfigFileName;
            }

            if (Settings != null && Settings.UseMachineSpecificUploadersConfig)
            {
                string sanitizedMachineName = FileHelpers.SanitizeFileName(Environment.MachineName.ToLowerInvariant());

                if (!string.IsNullOrEmpty(sanitizedMachineName))
                {
                    string machineSpecificFileName = $"{UploadersConfigFileNamePrefix}-{sanitizedMachineName}.{UploadersConfigFileNameExtension}";
                    string machineSpecificPath = Path.Combine(destinationFolder, machineSpecificFileName);

                    if (!File.Exists(machineSpecificPath))
                    {
                        string defaultFilePath = Path.Combine(destinationFolder, UploadersConfigFileName);

                        if (File.Exists(defaultFilePath))
                        {
                            try
                            {
                                File.Copy(defaultFilePath, machineSpecificPath, false);
                            }
                            catch (IOException)
                            {
                                // Ignore copy issues; file may have been created in the meantime.
                            }
                        }
                    }

                    return machineSpecificFileName;
                }
            }

            return UploadersConfigFileName;
        }

        private static void ApplicationConfigBackwardCompatibilityTasks()
        {
            bool removedUnsupportedHotkeyTypes = false;

            Settings.ActionsToolbarList ??= [];
            removedUnsupportedHotkeyTypes |= HotkeyTypeHelper.RemoveUnsupportedActions(Settings.ActionsToolbarList) > 0;

            if (HotkeyTypeHelper.IsHidden(Settings.TrayLeftClickAction))
            {
                Settings.TrayLeftClickAction = HotkeyType.RectangleRegion;
                removedUnsupportedHotkeyTypes = true;
            }

            if (HotkeyTypeHelper.IsHidden(Settings.TrayLeftDoubleClickAction))
            {
                Settings.TrayLeftDoubleClickAction = HotkeyType.OpenMainWindow;
                removedUnsupportedHotkeyTypes = true;
            }

            if (HotkeyTypeHelper.IsHidden(Settings.TrayMiddleClickAction))
            {
                Settings.TrayMiddleClickAction = HotkeyType.None;
                removedUnsupportedHotkeyTypes = true;
            }

            if (DefaultTaskSettings != null && HotkeyTypeHelper.IsHidden(DefaultTaskSettings.Job))
            {
                DefaultTaskSettings.Job = HotkeyType.None;
                removedUnsupportedHotkeyTypes = true;
            }

            if (DefaultTaskSettings != null)
            {
                AfterCaptureTasks cleanedAfterCapture = AfterCaptureTaskHelper.RemoveUploadTasks(DefaultTaskSettings.AfterCaptureJob);
                if (cleanedAfterCapture != DefaultTaskSettings.AfterCaptureJob)
                {
                    DefaultTaskSettings.AfterCaptureJob = cleanedAfterCapture;
                    removedUnsupportedHotkeyTypes = true;
                }
            }

            if (removedUnsupportedHotkeyTypes)
            {
                SaveApplicationConfigAsync();
            }

            if (SystemOptions.DisableUpload)
            {
                DefaultTaskSettings.AfterCaptureJob = DefaultTaskSettings.AfterCaptureJob.Remove(AfterCaptureTasks.UploadImageToHost);
            }

            if (Settings.IsUpgradeFrom("14.1.2"))
            {
                if (!Environment.Is64BitOperatingSystem && !string.IsNullOrEmpty(DefaultTaskSettings.CaptureSettings.FFmpegOptions.CLIPath))
                {
                    DefaultTaskSettings.CaptureSettings.FFmpegOptions.OverrideCLIPath = true;
                }
            }

            if (Settings.IsUpgradeFrom("15.0.1"))
            {
                DefaultTaskSettings.CaptureSettings.ScrollingCaptureOptions = new ScrollingCaptureOptions();
                DefaultTaskSettings.CaptureSettings.FFmpegOptions.FixSources();
            }

            if (Settings.IsUpgradeFrom("16.0.2"))
            {
                if (Settings.CheckPreReleaseUpdates)
                {
                    Settings.UpdateChannel = UpdateChannel.PreRelease;
                }
            }
        }

        public static void HistoryConnect()
        {
            lock (historyLock)
            {
                HistoryCloseCore();
                MigrateHistoryFile();
                ApplicationState.HistoryManager = new HistoryManagerSQLite(AppPaths.HistoryFilePath);
            }
        }

        /// <summary>
        /// Returns the history manager, opening the SQLite database on first
        /// use. Called from the lazy <see cref="ApplicationState.HistoryManager"/>
        /// property so history keeps working without being opened at startup.
        /// </summary>
        internal static HistoryManagerSQLite EnsureHistoryManager()
        {
            HistoryManagerSQLite historyManager = ApplicationState.HistoryManagerIfLoaded;

            if (historyManager != null)
            {
                return historyManager;
            }

            lock (historyLock)
            {
                historyManager = ApplicationState.HistoryManagerIfLoaded;

                if (historyManager != null)
                {
                    return historyManager;
                }

                MigrateHistoryFile();
                historyManager = new HistoryManagerSQLite(AppPaths.HistoryFilePath);
                ApplicationState.HistoryManager = historyManager;
                DebugHelper.WriteLine("History database opened on first use.");
                return historyManager;
            }
        }

        public static void HistoryClose()
        {
            lock (historyLock)
            {
                HistoryCloseCore();
            }
        }

        private static void HistoryCloseCore()
        {
            HistoryManagerSQLite historyManager = ApplicationState.HistoryManagerIfLoaded;

            if (historyManager != null)
            {
                historyManager.Dispose();
                ApplicationState.HistoryManager = null;
            }
        }

        private static void MigrateHistoryFile()
        {
            if (File.Exists(AppPaths.HistoryFilePathOld))
            {
                try
                {
                    if (!File.Exists(AppPaths.HistoryFilePath))
                    {
                        DebugHelper.WriteLine($"Migrating JSON history file \"{AppPaths.HistoryFilePathOld}\" to SQLite history file \"{AppPaths.HistoryFilePath}\"");

                        using (HistoryManagerSQLite historyManager = new HistoryManagerSQLite(AppPaths.HistoryFilePath))
                        {
                            historyManager.MigrateFromJSON(AppPaths.HistoryFilePathOld);
                        }
                    }

                    FileHelpers.MoveFile(AppPaths.HistoryFilePathOld, BackupFolder);
                }
                catch (Exception e)
                {
                    DebugHelper.WriteException(e);
                    e.ShowError();
                }
            }
        }

        private static void UploadersConfigBackwardCompatibilityTasks(UploadersConfig uploadersConfig)
        {
            if (uploadersConfig.CustomUploadersList != null)
            {
                foreach (CustomUploaderItem cui in uploadersConfig.CustomUploadersList)
                {
                    try
                    {
                        cui.CheckBackwardCompatibility();
                    }
                    catch
                    {
                    }
                }
            }
        }

        private static void HotkeysConfigBackwardCompatibilityTasks()
        {
            int removedUnsupportedHotkeys = HotkeyTypeHelper.RemoveUnsupportedHotkeys(HotkeysConfig.Hotkeys);
            bool changed = removedUnsupportedHotkeys > 0;

            foreach (TaskSettings taskSettings in HotkeysConfig.Hotkeys
                .Select(x => x?.TaskSettings)
                .OfType<TaskSettings>())
            {
                // A hotkey that inherits the default after-capture job must not
                // keep using a stale copy of the default's flags. Sync it now so
                // older configs are repaired on load.
                AfterCaptureTasks afterCaptureJob = taskSettings.UseDefaultAfterCaptureJob && DefaultTaskSettings != null
                    ? DefaultTaskSettings.AfterCaptureJob
                    : taskSettings.AfterCaptureJob;

                AfterCaptureTasks cleanedAfterCapture = AfterCaptureTaskHelper.RemoveUploadTasks(afterCaptureJob);
                if (cleanedAfterCapture != taskSettings.AfterCaptureJob)
                {
                    taskSettings.AfterCaptureJob = cleanedAfterCapture;
                    changed = true;
                }
            }

            if (changed)
            {
                // Old HotkeysConfig.json files may still contain removed capture
                // jobs or upload after-capture tasks. Remove and persist them so
                // they are never registered or executed again.
                SaveHotkeysConfigAsync();
            }

            if (SystemOptions.DisableUpload)
            {
                foreach (TaskSettings taskSettings in HotkeysConfig.Hotkeys.Select(x => x.TaskSettings))
                {
                    if (taskSettings != null)
                    {
                        taskSettings.AfterCaptureJob = taskSettings.AfterCaptureJob.Remove(AfterCaptureTasks.UploadImageToHost);
                    }
                }
            }

            if (Settings.IsUpgradeFrom("15.0.1"))
            {
                foreach (TaskSettings taskSettings in HotkeysConfig.Hotkeys.Select(x => x.TaskSettings))
                {
                    if (taskSettings != null && taskSettings.CaptureSettings != null)
                    {
                        taskSettings.CaptureSettings.ScrollingCaptureOptions = new ScrollingCaptureOptions();
                        taskSettings.CaptureSettings.FFmpegOptions.FixSources();
                    }
                }
            }
        }

        public static void CleanupHotkeysConfig()
        {
            foreach (TaskSettings taskSettings in HotkeysConfig.Hotkeys.Select(x => x.TaskSettings))
            {
                taskSettings.Cleanup();
            }
        }

        public static void SaveAllSettings()
        {
            if (Settings != null)
            {
                Settings.Save(ApplicationConfigFilePath);
            }

            UploadersConfig uploadersConfig = UploadersConfigIfLoaded;
            if (uploadersConfig != null)
            {
                uploadersConfig.Save(UploadersConfigFilePath);
            }

            if (HotkeysConfig != null)
            {
                CleanupHotkeysConfig();
                HotkeysConfig.Save(HotkeysConfigFilePath);
            }
        }

        public static void SaveApplicationConfigAsync()
        {
            if (Settings != null)
            {
                Settings.SaveAsync(ApplicationConfigFilePath);
            }
        }

        public static void SaveUploadersConfigAsync()
        {
            UploadersConfig uploadersConfig = UploadersConfigIfLoaded;
            if (uploadersConfig != null)
            {
                uploadersConfig.SaveAsync(UploadersConfigFilePath);
            }
        }

        public static void SaveHotkeysConfigAsync()
        {
            if (HotkeysConfig != null)
            {
                CleanupHotkeysConfig();
                HotkeysConfig.SaveAsync(HotkeysConfigFilePath);
            }
        }

        public static void SaveAllSettingsAsync()
        {
            SaveApplicationConfigAsync();
            SaveUploadersConfigAsync();
            SaveHotkeysConfigAsync();
        }

        public static void ResetSettings()
        {
            if (File.Exists(ApplicationConfigFilePath)) File.Delete(ApplicationConfigFilePath);
            LoadApplicationConfig(false);

            if (File.Exists(UploadersConfigFilePath)) File.Delete(UploadersConfigFilePath);
            LoadUploadersConfig(false);

            if (File.Exists(HotkeysConfigFilePath)) File.Delete(HotkeysConfigFilePath);
            LoadHotkeysConfig(false);
        }

        public static bool Export(string archivePath, bool settings, bool history)
        {
            MemoryStream msApplicationConfig = null, msUploadersConfig = null, msHotkeysConfig = null;

            try
            {
                List<ZipEntryInfo> entries = new List<ZipEntryInfo>();

                if (settings)
                {
                    msApplicationConfig = Settings.SaveToMemoryStream(false);
                    entries.Add(new ZipEntryInfo(msApplicationConfig, ApplicationConfigFileName));

                    msUploadersConfig = EnsureUploadersConfigLoaded().SaveToMemoryStream(false);
                    entries.Add(new ZipEntryInfo(msUploadersConfig, UploadersConfigFileName));

                    msHotkeysConfig = HotkeysConfig.SaveToMemoryStream(false);
                    entries.Add(new ZipEntryInfo(msHotkeysConfig, HotkeysConfigFileName));
                }

                if (history)
                {
                    // Make sure a legacy JSON history has been migrated and the
                    // SQLite file exists before archiving it.
                    EnsureHistoryManager();
                    entries.Add(new ZipEntryInfo(AppPaths.HistoryFilePath));
                    HistoryClose();
                }

                ZipManager.Compress(archivePath, entries);
                return true;
            }
            catch (Exception e)
            {
                DebugHelper.WriteException(e);
                MessageBox.Show(string.Format(Strings.SettingManager_ExportBackupError, e), Strings.SettingManager_ErrorTitle, MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
            finally
            {
                msApplicationConfig?.Dispose();
                msUploadersConfig?.Dispose();
                msHotkeysConfig?.Dispose();

                if (history)
                {
                    HistoryConnect();
                }
            }

            return false;
        }

        public static bool Import(string archivePath)
        {
            try
            {
                DirectoryInfo staging = Directory.CreateTempSubdirectory("stohs-history-");
                try
                {
                    string historyBackup = Path.Combine(staging.FullName, AppPaths.HistoryFileName);
                    if (AppPaths.HistoryFilePath != null)
                    {
                        ZipManager.Extract(archivePath, staging.FullName, true,
                            entry => entry.FullName == AppPaths.HistoryFileName, 1_000_000_000);
                    }

                    lock (historyLock)
                    {
                        HistoryCloseCore();
                        try
                        {
                            ZipManager.Extract(archivePath, AppPaths.PersonalFolder, true,
                                entry => FileHelpers.CheckExtension(entry.Name, new string[] { "json", "xml" }), 1_000_000_000);
                        }
                        finally
                        {
                            HistoryConnect();
                        }

                        if (File.Exists(historyBackup))
                        {
                            EnsureHistoryManager().RestoreFromBackup(historyBackup);
                        }
                    }
                }
                finally
                {
                    try { staging.Delete(recursive: true); }
                    catch (Exception e) when (e is IOException or UnauthorizedAccessException) { DebugHelper.WriteException(e); }
                }

                return true;
            }
            catch (Exception e)
            {
                DebugHelper.WriteException(e);
                MessageBox.Show(string.Format(Strings.SettingManager_ImportBackupError, e), Strings.SettingManager_ErrorTitle, MessageBoxButtons.OK, MessageBoxIcon.Error);
            }

            return false;
        }
    }
}
