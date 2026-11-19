using System.Reflection;
using Avalonia.Controls;
using Avalonia.Threading;
using Stohs.HelpersLib;
using SkiaSharp;
using Stohs.AvaloniaUI.Integration;
using Stohs.PhotoEditor.Core;
using Stohs.PhotoEditor.Imaging;
using Stohs.PhotoEditor.Integration;
using Stohs.PhotoEditor.UI;
using Stohs.PhotoEditor.UI.Commands;

internal static class Program
{
    private static readonly TimeSpan Timeout = TimeSpan.FromSeconds(10);

    [STAThread]
    private static int Main(string[] args)
    {
        (string Name, Func<Task> Test)[] tests =
        [
            ("duplicate-masks", DuplicateMasksAsync),
            ("disabled-preview", DisabledPreviewAsync),
            ("clipboard-dib-fallback", VerifyClipboardFallback),
            ("overwrite-dialog-cancel", VerifyOverwriteDialogCancel),
            ("ffmpeg-abort-overwrite", VerifyFfmpegAbortAsync)
        ];
        if (args.Length > 1 || args.Length == 1 && !tests.Any(test => test.Name == args[0]))
        {
            Console.Error.WriteLine("Expected zero arguments or one of: duplicate-masks, disabled-preview, clipboard-dib-fallback, overwrite-dialog-cancel.");
            return 2;
        }

        AvaloniaBootstrapper.EnsureInitialized();
        DispatcherFrame frame = new();
        int exitCode = 0;
        Dispatcher.UIThread.Post(async () =>
        {
            try
            {
                foreach (var test in tests.Where(test => args.Length == 0 || test.Name == args[0]))
                {
                    try
                    {
                        await test.Test();
                        Console.WriteLine($"PASS {test.Name}");
                    }
                    catch (Exception ex)
                    {
                        Console.Error.WriteLine($"FAIL {test.Name}: {ex}");
                        exitCode = 1;
                    }
                }
            }
            finally
            {
                frame.Continue = false;
            }
        });
        Dispatcher.UIThread.PushFrame(frame);
        return exitCode;
    }

    private static async Task DuplicateMasksAsync()
    {
        PhotoEditorWindow window = new(new PhotoEditorServices());
        string project = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N") + ImageIO.ProjectExtension);
        try
        {
            PhotoDocument source = new(8, 8);
            source.SetSelection(MaskOps.FromRect(source.Bounds, source.Width, source.Height));
            source.Channels.Add(new AlphaChannel("Saved selection", PixelSurface.CreateMask(8, 8, 71)));
            window.OpenDocument(source);
            DocumentView sourceView = Require(window.View, "Source did not open.");

            window.Execute("image.duplicate");
            PhotoDocument duplicate = Require(window.Document, "Duplicate did not open.");
            if (ReferenceEquals(source, duplicate) || window.Views.Count != 2)
                throw new InvalidOperationException("Image > Duplicate did not add a separate tab.");

            PixelSurface selection = Require(duplicate.Selection, "Duplicate lost its selection.");
            PixelSurface channel = duplicate.Channels.Single().Mask;
            if (MaskOps.Get(selection, 1, 1) != 255 || MaskOps.Get(channel, 1, 1) != 71)
                throw new InvalidOperationException("Duplicate had incorrect masks before closing the source.");

            if (!await window.CloseViewAsync(sourceView))
                throw new InvalidOperationException("Source tab did not close.");
            Console.WriteLine($"Duplicate after source close: selection disposed={selection.IsDisposed}, channel disposed={channel.IsDisposed}");

            ImageIO.Save(duplicate, project);
            using PhotoDocument reloaded = ImageIO.Open(project);
            if (MaskOps.Get(Require(reloaded.Selection, "Saved project lost its selection."), 1, 1) < 254 ||
                Math.Abs(MaskOps.Get(reloaded.Channels.Single().Mask, 1, 1) - 71) > 1)
            {
                throw new InvalidOperationException("Saved project mask pixels did not survive the round trip.");
            }
        }
        finally
        {
            window.Close();
            File.Delete(project);
        }
    }

    private static async Task DisabledPreviewAsync()
    {
        PhotoEditorWindow window = new(new PhotoEditorServices());
        try
        {
            PhotoDocument doc = new(8, 8, background: SKColors.White);
            window.OpenDocument(doc);
            RasterLayer layer = Require(doc.ActiveLayer as RasterLayer, "Raster layer did not open.");
            PreviewSession preview = new(window, layer, 0);
            try
            {
                TaskCompletionSource started = new(TaskCreationOptions.RunContinuationsAsynchronously);
                using ManualResetEventSlim release = new();
                SKBitmap Red(SKBitmap input)
                {
                    SKBitmap output = ImageOps.CreateBitmap(input.Width, input.Height);
                    output.Erase(SKColors.Red);
                    return output;
                }
                SKBitmap Filter(SKBitmap input)
                {
                    started.TrySetResult();
                    if (!release.Wait(Timeout))
                        throw new TimeoutException("Filter did not receive the release signal.");
                    return Red(input);
                }

                preview.Preview(Red);
                using CancellationTokenSource deadline = new(Timeout);
                while (layer.Surface.Bitmap.GetPixel(1, 1) != SKColors.Red)
                    await Task.Delay(20, deadline.Token);
                preview.Restore();
                if (layer.Surface.Bitmap.GetPixel(1, 1) != SKColors.White)
                    throw new InvalidOperationException("Preview control could not restore the original pixel.");

                // Start the same worker the debounce tick starts and hold it through the checkbox handler.
                MethodInfo run = Require(typeof(PreviewSession).GetMethod("RunAsync", BindingFlags.NonPublic | BindingFlags.Instance),
                    "PreviewSession.RunAsync was not found.");
                Task worker = Require((Task?)run.Invoke(preview, [(Func<SKBitmap, SKBitmap>)Filter]), "Preview worker did not return a task.");
                try
                {
                    await started.Task.WaitAsync(Timeout);
                    preview.PreviewEnabled = false;
                    preview.Preview(Filter);
                }
                finally
                {
                    release.Set();
                    await worker.WaitAsync(Timeout);
                }

                SKColor actual = layer.Surface.Bitmap.GetPixel(1, 1);
                if (actual != SKColors.White)
                    throw new InvalidOperationException($"Preview was unchecked but the raster changed from {SKColors.White} to {actual}.");
            }
            finally
            {
                preview.Cancel();
            }
        }
        finally
        {
            window.Close();
        }
    }

    private static Task VerifyClipboardFallback()
    {
        using SKBitmap bitmap = new(16, 12);
        bitmap.Erase(SKColors.Lime);
        Assembly helpers = typeof(ClipboardHelpers).Assembly;
        byte[] dib = (byte[])helpers.GetType("Stohs.HelpersLib.ClipboardHelpersEx")!
            .GetMethod("ConvertToDib")!.Invoke(null, [bitmap])!;
        MethodInfo setImage = helpers.GetType("Stohs.HelpersLib.AvaloniaClipboard")!.GetMethod("SetImage")!;
        try
        {
            setImage.Invoke(null, [new byte[] { 1, 2, 3, 4 }, dib, null]);
            using SKBitmap read = Require(ClipboardHelpers.GetImage(), "Invalid PNG prevented reading the valid DIB.");
            if (read.Width != 16 || read.Height != 12 || read.GetPixel(5, 5) != SKColors.Lime)
                throw new InvalidOperationException("The fallback returned incorrect DIB data.");
        }
        finally
        {
            ClipboardHelpers.Clear();
        }
        return Task.CompletedTask;
    }

    private static Task VerifyOverwriteDialogCancel()
    {
        DirectoryInfo directory = Directory.CreateTempSubdirectory("stohs-audit-overwrite-");
        try
        {
            string existing = Path.Combine(directory.FullName, "original.png");
            File.WriteAllText(existing, "do not overwrite");
            File.WriteAllText(Path.Combine(directory.FullName, "other.png"), "do not overwrite either");
            Stohs.FileExistWindow window = new(existing);
            try
            {
                window.Show();
                window.FindControl<TextBox>("NewNameTextBox")!.Text = "other";
                typeof(Stohs.FileExistWindow).GetMethod("UseNewFileName", BindingFlags.NonPublic | BindingFlags.Instance)!
                    .Invoke(window, null);
                if (window.FilePath.Length != 0 || !window.IsVisible)
                    throw new InvalidOperationException("An existing alternate filename was accepted.");
            }
            finally
            {
                window.Close();
            }

            if (window.FilePath.Length != 0)
                throw new InvalidOperationException("Closing the dialog authorized overwriting an existing file.");
        }
        finally
        {
            directory.Delete(recursive: true);
        }
        return Task.CompletedTask;
    }

    private static async Task VerifyFfmpegAbortAsync()
    {
        var flags = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
        Assembly host = typeof(Stohs.ScreenRecordManager).Assembly;
        Stohs.ApplicationConfig config = new();
        Type state = host.GetType("Stohs.ApplicationState", throwOnError: true)!;
        state.GetProperty("Settings", flags)!.SetValue(null, config);
        state.GetProperty("DefaultTaskSettings", flags)!.SetValue(null, config.DefaultTaskSettings);
        DirectoryInfo directory = Directory.CreateTempSubdirectory("stohs-audit-recorder-");
        string destination = Path.Combine(directory.FullName, "preserve.mp4");
        string stub = Path.Combine(directory.FullName, "ffmpeg.exe");
        try
        {
            File.WriteAllText(destination, "existing recording");
            File.WriteAllBytes(stub, []);
            Stohs.TaskSettings settings = new()
            {
                OverrideScreenshotsFolder = true,
                ScreenshotsFolder = directory.FullName,
                UseDefaultGeneralSettings = false,
                UseDefaultImageSettings = false,
                UseDefaultCaptureSettings = false,
                UseDefaultUploadSettings = false
            };
            settings.GeneralSettings.ToastWindowAutoHide = false;
            settings.ImageSettings.FileExistAction = Stohs.FileExistAction.Overwrite;
            settings.UploadSettings.NameFormatPattern = "preserve";
            settings.CaptureSettings.CaptureCustomRegion = new System.Drawing.Rectangle(80, 80, 200, 120);
            settings.CaptureSettings.ScreenRecordUseNative = false;
            settings.CaptureSettings.ScreenRecordStartDelayEnabled = true;
            settings.CaptureSettings.ScreenRecordStartDelay = 90;
            settings.CaptureSettings.ScreenRecordAskConfirmationOnAbort = false;
            settings.CaptureSettings.FFmpegOptions.OverrideCLIPath = true;
            settings.CaptureSettings.FFmpegOptions.CLIPath = stub;
            Stohs.ScreenRecordManager.StartStopRecording(
                Stohs.ScreenCaptureLib.ScreenRecordOutput.FFmpeg, Stohs.ScreenRecordStartMethod.CustomRegion, settings);
            FieldInfo recorder = typeof(Stohs.ScreenRecordManager).GetField("recordForm", flags)!;
            using CancellationTokenSource deadline = new(Timeout);
            try
            {
                while (recorder.GetValue(null) is not Stohs.ScreenCaptureLib.ScreenRecordWindow { IsCountdown: true })
                    await Task.Delay(30, deadline.Token);
            }
            finally
            {
                Stohs.ScreenRecordManager.AbortRecording();
            }

            while (Stohs.ScreenRecordManager.IsRecording)
                await Task.Delay(30, deadline.Token);
            if (!File.Exists(destination) || File.ReadAllText(destination) != "existing recording")
                throw new InvalidOperationException("Aborting during countdown damaged the existing recording.");
        }
        finally
        {
            directory.Delete(recursive: true);
        }
    }

    private static T Require<T>(T? value, string message) where T : class =>
        value ?? throw new InvalidOperationException(message);
}
