using Stohs;
using Stohs.HelpersLib;

const string Contents = "Stohs audit test data";
DirectoryInfo directory = Directory.CreateTempSubdirectory("stohs-audit-worker-");
string logPath = Path.Combine(directory.FullName, "worker.log");

try
{
    DebugHelper.Init(logPath);
    string unlockedPath = Path.Combine(directory.FullName, "unlocked.bin");
    File.WriteAllText(unlockedPath, Contents);
    WorkerTask unlockedTask = await RunCleanupAsync(unlockedPath);
    Require(unlockedTask.Status == Stohs.TaskStatus.Completed, "Unlocked cleanup did not complete successfully.");
    Require(!File.Exists(unlockedPath), "Unlocked cleanup did not delete the file.");
    Console.WriteLine("PASS: Unlocked file deleted and worker completed.");

    string lockedPath = Path.Combine(directory.FullName, "locked.bin");
    File.WriteAllText(lockedPath, Contents);
    using (FileStream reader = File.Open(lockedPath, FileMode.Open, FileAccess.Read, FileShare.Read))
    {
        Console.WriteLine("Starting cleanup while a shared reader denies deletion.");
        WorkerTask lockedTask = await RunCleanupAsync(lockedPath);
        Require(!lockedTask.IsBusy && lockedTask.Info.TaskEndTime != default, "Locked cleanup left the worker active.");
        Require(File.ReadAllText(lockedPath) == Contents, "The locked file did not retain its contents.");
        DebugHelper.Flush();
        string errors = lockedTask.Info.Result.ErrorsToString();
        string log = File.Exists(logPath) ? File.ReadAllText(logPath) : string.Empty;
        Require((errors + log).Contains(lockedPath, StringComparison.OrdinalIgnoreCase),
            "The cleanup failure did not identify the locked file in the worker result or log.");
    }

    Console.WriteLine("PASS: Locked file retained, failure reported and worker ended normally.");
}
finally
{
    DebugHelper.Flush();
    File.Delete(Path.Combine(directory.FullName, "unlocked.bin"));
    File.Delete(Path.Combine(directory.FullName, "locked.bin"));
    File.Delete(logPath);
    directory.Delete();
}

await AuditChecks.RunAsync();

static async Task<WorkerTask> RunCleanupAsync(string path)
{
    TaskSettings settings = new()
    {
        UseDefaultAfterCaptureJob = false,
        AfterCaptureJob = AfterCaptureTasks.DeleteFile
    };
    WorkerTask task = WorkerTask.CreateFileJobTask(path, new TaskMetadata(), settings);
    TaskCompletionSource<WorkerTask> completion = new(TaskCreationOptions.RunContinuationsAsynchronously);
    task.TaskCompleted += finished => completion.TrySetResult(finished);
    task.Start();
    return await completion.Task.WaitAsync(TimeSpan.FromSeconds(10));
}

static void Require(bool condition, string message)
{
    if (!condition)
    {
        throw new InvalidOperationException(message);
    }
}
