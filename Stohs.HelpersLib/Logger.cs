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

using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;

namespace Stohs.HelpersLib
{
    public class Logger
    {
        public delegate void MessageAddedEventHandler(string message);

        public event MessageAddedEventHandler MessageAdded;

        public string MessageFormat { get; set; } = "{0:yyyy-MM-dd HH:mm:ss.fff} - {1}";
        public bool AsyncWrite { get; set; } = true;
        public bool DebugWrite { get; set; } = true;
        public bool StringWrite { get; set; } = true;
        public bool FileWrite { get; set; } = false;
        public string LogFilePath { get; private set; }

        // Keep at most 256 KB of UTF-16 text in memory for the debug log window.
        private const int MaxBufferedCharacters = 128 * 1024;

        // Batches async writes; each tick appends every queued line with one file open.
        private const int FlushDelayMilliseconds = 200;

        private readonly object loggerLock = new object();
        private ConcurrentQueue<string> messageQueue = new ConcurrentQueue<string>();
        private StringBuilder sbMessages = new StringBuilder();
        private Timer flushTimer;
        private int flushScheduled;

        public Logger()
        {
        }

        public Logger(string logFilePath)
        {
            if (!string.IsNullOrEmpty(logFilePath))
            {
                FileWrite = true;
                LogFilePath = logFilePath;
                FileHelpers.CreateDirectoryFromFilePath(LogFilePath);
            }
        }

        protected void OnMessageAdded(string message)
        {
            MessageAdded?.Invoke(message);
        }

        public void ProcessMessageQueue()
        {
            try
            {
                lock (loggerLock)
                {
                    StringBuilder fileBatch = null;

                    while (messageQueue.TryDequeue(out string message))
                    {
                        if (DebugWrite)
                        {
                            Debug.Write(message);
                        }

                        if (StringWrite && sbMessages != null)
                        {
                            AppendToMessageBuffer(message);
                        }

                        if (FileWrite && !string.IsNullOrEmpty(LogFilePath))
                        {
                            fileBatch ??= new StringBuilder();
                            fileBatch.Append(message);
                        }

                        OnMessageAdded(message);
                    }

                    if (fileBatch != null && fileBatch.Length > 0)
                    {
                        try
                        {
                            File.AppendAllText(LogFilePath, fileBatch.ToString(), Encoding.UTF8);
                        }
                        catch (Exception e)
                        {
                            Debug.WriteLine(e);
                        }
                    }
                }
            }
            finally
            {
                Interlocked.Exchange(ref flushScheduled, 0);

                if (AsyncWrite && !messageQueue.IsEmpty)
                {
                    ScheduleFlush();
                }
            }
        }

        private void AppendToMessageBuffer(string message)
        {
            sbMessages.Append(message);

            int excess = sbMessages.Length - MaxBufferedCharacters;

            if (excess <= 0)
            {
                return;
            }

            // Drop whole lines from the start when possible so the buffer starts cleanly.
            int remove = excess;

            while (remove < sbMessages.Length && sbMessages[remove] != '\n')
            {
                remove++;
            }

            if (remove < sbMessages.Length)
            {
                remove++;
            }
            else
            {
                // A single line larger than the cap: keep its tail.
                remove = excess;
            }

            sbMessages.Remove(0, remove);
        }

        private void ScheduleFlush()
        {
            if (Interlocked.CompareExchange(ref flushScheduled, 1, 0) != 0)
            {
                return;
            }

            flushTimer ??= new Timer(_ => ProcessMessageQueue(), null, Timeout.Infinite, Timeout.Infinite);
            flushTimer.Change(FlushDelayMilliseconds, Timeout.Infinite);
        }

        public void Write(string message)
        {
            if (message != null)
            {
                message = string.Format(MessageFormat, DateTime.Now, message);
                messageQueue.Enqueue(message);

                if (AsyncWrite)
                {
                    ScheduleFlush();
                }
                else
                {
                    ProcessMessageQueue();
                }
            }
        }

        public void Write(string format, params object[] args)
        {
            Write(string.Format(format, args));
        }

        public void WriteLine(string message)
        {
            Write(message + Environment.NewLine);
        }

        public void WriteLine(string format, params object[] args)
        {
            WriteLine(string.Format(format, args));
        }

        public void WriteException(string exception, string message = "Exception")
        {
            WriteLine($"{message}:{Environment.NewLine}{exception}");
        }

        public void WriteException(Exception exception, string message = "Exception")
        {
            WriteException(exception.ToString(), message);
        }

        public void Clear()
        {
            lock (loggerLock)
            {
                if (sbMessages != null)
                {
                    sbMessages.Clear();
                }
            }
        }

        public override string ToString()
        {
            lock (loggerLock)
            {
                if (sbMessages != null && sbMessages.Length > 0)
                {
                    return sbMessages.ToString();
                }

                return null;
            }
        }
    }
}
