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

using Stohs.HelpersLib;
using System;
using System.Threading;

namespace Stohs
{
    internal class StohsUpdateManager : GitHubUpdateManager
    {
        private static readonly TimeSpan AutoUpdateStartupDelay = TimeSpan.FromSeconds(30);
        private readonly object autoUpdateDeferLock = new object();
        private Timer autoUpdateDeferTimer;
        private bool autoUpdateStarted;
        private bool autoUpdateDisposed;

        public UpdateChannel UpdateChannel { get; set; }

        /// <summary>
        /// Defers the first automatic update check until after the startup path
        /// has completed. GitHubUpdateManager.ConfigureAutoUpdate starts its
        /// timer immediately, which performs a network request (and can show an
        /// update window) while the main window is still being created.
        /// Update checking itself stays available in Application Settings and
        /// from the About window; only the startup timing changes.
        /// </summary>
        public void ConfigureAutoUpdateDeferred()
        {
            lock (autoUpdateDeferLock)
            {
                if (autoUpdateDisposed)
                {
                    return;
                }

                if (!AllowAutoUpdate)
                {
                    CancelDeferredAutoUpdate();
                    ConfigureAutoUpdate();
                    return;
                }

                if (autoUpdateStarted || autoUpdateDeferTimer != null)
                {
                    return;
                }

                autoUpdateDeferTimer = new Timer(StartDeferredAutoUpdate, null,
                    AutoUpdateStartupDelay, Timeout.InfiniteTimeSpan);
            }
        }

        private void StartDeferredAutoUpdate(object state)
        {
            lock (autoUpdateDeferLock)
            {
                autoUpdateDeferTimer?.Dispose();
                autoUpdateDeferTimer = null;

                if (!AllowAutoUpdate || autoUpdateStarted || autoUpdateDisposed)
                {
                    return;
                }

                ConfigureAutoUpdate();

                // If the setting was disabled while the timer started, leave the
                // flag unset so a later enable can schedule another attempt.
                autoUpdateStarted = AllowAutoUpdate;
            }
        }

        private void CancelDeferredAutoUpdate()
        {
            autoUpdateDeferTimer?.Dispose();
            autoUpdateDeferTimer = null;
            autoUpdateStarted = false;
        }

        public new void Dispose()
        {
            lock (autoUpdateDeferLock)
            {
                autoUpdateDisposed = true;
                CancelDeferredAutoUpdate();
            }

            base.Dispose();
        }

        public override GitHubUpdateChecker CreateUpdateChecker()
        {
            if (UpdateChannel == UpdateChannel.Dev)
            {
                return new GitHubUpdateChecker("SCuong", "Stohs")
                {
                    IsDev = true,
                    IsPortable = StartupOptions.Portable,
                    IncludePreRelease = true,
                    IgnoreRevision = true
                };
            }
            else
            {
                return new GitHubUpdateChecker("SCuong", "Stohs")
                {
                    IsPortable = StartupOptions.Portable,
                    IncludePreRelease = UpdateChannel == UpdateChannel.PreRelease,
                    IgnoreRevision = true
                };
            }
        }
    }
}