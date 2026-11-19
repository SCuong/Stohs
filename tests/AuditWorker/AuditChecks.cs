using System.IO.Compression;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Text;
using SkiaSharp;
using Stohs;
using Stohs.HelpersLib;
using Stohs.HistoryLib;
using Stohs.ImageEditor.Core.Editor;
using Stohs.ImageEffectsLib;

internal static class AuditChecks
{
    public static async Task RunAsync()
    {
        DirectoryInfo root = Directory.CreateTempSubdirectory("stohs-audit-checks-");
        try
        {
            VerifyHistoryRestore(root.FullName);
            VerifyRejectedCutout();
            VerifyEffectOwnership();
            await VerifyRejectedDownloadAsync(root.FullName);
        }
        finally
        {
            root.Delete(recursive: true);
        }
    }

    private static void VerifyHistoryRestore(string root)
    {
        var flags = BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic;
        Assembly host = typeof(WorkerTask).Assembly;
        Type settings = host.GetType("Stohs.SettingManager", throwOnError: true)!;
        Type personalPath = host.GetType("Stohs.PersonalPathManager", throwOnError: true)!;
        string profile = Path.Combine(root, "profile");
        Directory.CreateDirectory(profile);
        personalPath.GetProperty("CustomPersonalPath", flags)!.SetValue(null, profile);
        string backupDb = Path.Combine(root, "backup.db");
        using (HistoryManagerSQLite backup = new(backupDb))
        {
            Require(backup.AppendHistoryItem(new HistoryItem
            {
                FileName = "keep.png", FilePath = @"C:\fixture\keep.png", DateTime = DateTime.Now
            }), "Could not seed History.db.");
        }

        string archivePath = Path.Combine(root, "history.zip");
        using (ZipArchive archive = ZipFile.Open(archivePath, ZipArchiveMode.Create))
        {
            archive.CreateEntryFromFile(backupDb, "History.db");
        }

        try
        {
            Require((bool)settings.GetMethod("Import", flags)!.Invoke(null, [archivePath])!, "Import returned false.");
            using HistoryManagerSQLite restored = new(Path.Combine(profile, "History.db"));
            Require(restored.GetHistoryItems().Single().FileName == "keep.png", "History-only ZIP did not restore its row.");
            string corruptDb = Path.Combine(root, "invalid.db");
            File.WriteAllText(corruptDb, "not a database");
            bool rejected = false;
            try { restored.RestoreFromBackup(corruptDb); }
            catch (Microsoft.Data.Sqlite.SqliteException) { rejected = true; }
            Require(rejected && restored.GetHistoryItems().Single().FileName == "keep.png", "Invalid SQLite data changed the existing history.");
            Console.WriteLine("PASS: History-only ZIP restored; invalid database left existing rows intact.");
        }
        finally
        {
            settings.GetMethod("HistoryClose", flags)!.Invoke(null, null);
        }
    }

    private static void VerifyRejectedCutout()
    {
        using EditorCore editor = new();
        using SKBitmap image = new(8, 8);
        editor.LoadImage(image);
        Require(!editor.CanUndo, "Fresh image unexpectedly has history.");
        Require(!editor.CutOut(0, 8, true), "Full-width cutout was accepted.");
        Require(!editor.CanUndo, "Rejected cutout still changed history.");
        Console.WriteLine("PASS: Full-width cutout did not add undo history.");
    }

    private static void VerifyEffectOwnership()
    {
        using SKBitmap source = new(8, 8);
        TrackingEffect replace = new();
        ImageEffectPreset preset = new() { Effects = [replace] };
        using SKBitmap result = preset.ApplyEffects(source);
        Require(replace.Input?.Handle == IntPtr.Zero, "Replaced intermediate bitmap was not disposed.");
        Require(source.Handle != IntPtr.Zero && result.Handle != IntPtr.Zero, "An externally owned bitmap was disposed.");
        Console.WriteLine("PASS: Effect replacement disposed its intermediate bitmap only.");
    }

    private static async Task VerifyRejectedDownloadAsync(string root)
    {
        TcpListener listener = new(IPAddress.Loopback, 0);
        listener.Start();
        try
        {
            using CancellationTokenSource deadline = new(TimeSpan.FromSeconds(10));
            int port = ((IPEndPoint)listener.LocalEndpoint).Port;
            Task serve = Task.Run(async () =>
            {
                using TcpClient client = await listener.AcceptTcpClientAsync(deadline.Token);
                using NetworkStream network = client.GetStream();
                await network.ReadAsync(new byte[1024], deadline.Token);
                await network.WriteAsync(Encoding.ASCII.GetBytes("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"), deadline.Token);
            });
            string destination = Path.Combine(root, "existing.txt");
            await File.WriteAllTextAsync(destination, "existing data", deadline.Token);
            bool rejected = false;
            try { await WebHelpers.DownloadFileAsync($"http://127.0.0.1:{port}/existing.txt", destination).WaitAsync(deadline.Token); }
            catch (HttpRequestException e) when (e.StatusCode == HttpStatusCode.NotFound) { rejected = true; }
            await serve;
            Require(rejected && File.ReadAllText(destination) == "existing data", "404 was treated as success or changed the previous file.");
            Console.WriteLine("PASS: 404 failed explicitly and retained the pre-existing destination.");
        }
        finally
        {
            listener.Stop();
        }
    }

    private static void Require(bool condition, string message)
    {
        if (!condition) throw new InvalidOperationException(message);
    }

    private sealed class TrackingEffect : ImageEffect
    {
        public SKBitmap? Input { get; private set; }

        public override SKBitmap Apply(SKBitmap bitmap)
        {
            Input = bitmap;
            return bitmap.Copy();
        }
    }
}