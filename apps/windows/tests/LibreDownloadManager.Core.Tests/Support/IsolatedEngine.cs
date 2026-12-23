using System.Diagnostics;
using LibreDownloadManager.Core.Engine;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>
/// A real engine with its own state and address in a temporary folder. Programs are found through
/// <c>LDM_BIN</c>, or else in the build folder of this repository.
/// </summary>
internal sealed class IsolatedEngine : IDisposable
{
    private static readonly string Programs = Environment.GetEnvironmentVariable("LDM_BIN") ?? BuildFolder();

    // The path of a Unix socket can only have about 100 characters.
    private readonly string home = Directory.CreateTempSubdirectory("ldm-").FullName;

    private readonly TrackingLauncher launcher;

    // Torrents of a test ask nobody outside of this computer.
    static IsolatedEngine() => Environment.SetEnvironmentVariable("LDM_TORRENT_NODES", "");

    public IsolatedEngine()
    {
        launcher = new TrackingLauncher(
            OperatingSystem.IsWindows() ? new WindowsEngineLauncher() : new UnixLauncher(home));
        Paths = new EnginePaths(
            OperatingSystem.IsWindows() ? $@"\\.\pipe\{Path.GetFileName(home)}" : Path.Combine(home, "engine.sock"),
            Path.Combine(home, "state"),
            Program("ldmd"),
            IsIsolated: true);
        Directory.CreateDirectory(Downloads);
    }

    public EnginePaths Paths { get; }
    public IEngineLauncher Launcher => launcher;
    public string Downloads => Path.Combine(home, "downloads");

    public static string Program(string name)
    {
        var path = Path.Combine(Programs, OperatingSystem.IsWindows() ? $"{name}.exe" : name);
        Assert.True(File.Exists(path), $"{path} is missing. Run 'cargo build -p ldmd -p ldm-testserver -p ldm-demo' first or set LDM_BIN");
        return path;
    }

    public async Task<Process> ProcessAsync()
    {
        await using var client = await EngineClient.ConnectAsync(Paths.Pipe);
        var info = await client.CallAsync(Protocol.Methods.Info, new Protocol.Empty());
        return Process.GetProcessById((int)info.Pid);
    }

    public void Dispose()
    {
        launcher.KillAll();
        Directory.Delete(home, recursive: true);
    }

    private static string BuildFolder()
    {
        var folder = new DirectoryInfo(AppContext.BaseDirectory);
        while (!File.Exists(Path.Combine(folder.FullName, "Cargo.toml")))
        {
            folder = folder.Parent ?? throw new DirectoryNotFoundException("The tests run outside the repository");
        }
        return Path.Combine(folder.FullName, "target", "debug");
    }

    /// <summary>Remembers every engine, so that none outlives its test.</summary>
    private sealed class TrackingLauncher(IEngineLauncher inner) : IEngineLauncher
    {
        private readonly List<IEngineProcess> started = [];

        public IEngineProcess Start(EnginePaths paths)
        {
            var process = inner.Start(paths);
            lock (started)
            {
                started.Add(process);
            }
            return new Borrowed(process);
        }

        public void KillAll()
        {
            lock (started)
            {
                foreach (var process in started)
                {
                    process.Kill();
                    SpinWait.SpinUntil(() => process.HasExited);
                    process.Dispose();
                }
            }
        }

        private sealed class Borrowed(IEngineProcess process) : IEngineProcess
        {
            public int Id => process.Id;
            public bool HasExited => process.HasExited;
            public void Kill() => process.Kill();
            public void Dispose() { }
        }
    }

    private sealed class UnixLauncher(string home) : IEngineLauncher
    {
        public IEngineProcess Start(EnginePaths paths)
        {
            Directory.CreateDirectory(paths.StateDirectory);
            var start = new ProcessStartInfo("/bin/sh")
            {
                ArgumentList = { "-c", "exec \"$0\" --detach 2>\"$1\" >/dev/null </dev/null", paths.Program, paths.LogFile },
                Environment =
                {
                    ["HOME"] = home,
                    ["LDM_STATE_DIR"] = paths.StateDirectory,
                    ["LDM_SOCKET"] = paths.Pipe,
                },
            };
            return new UnixProcess(Process.Start(start)!);
        }
    }

    private sealed class UnixProcess(Process process) : IEngineProcess
    {
        public int Id => process.Id;
        public bool HasExited => process.HasExited;
        public void Kill() => process.Kill();
        public void Dispose() => process.Dispose();
    }
}
