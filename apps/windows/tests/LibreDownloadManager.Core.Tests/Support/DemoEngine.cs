using System.Diagnostics;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>A running <c>ldm-demo</c>, with torrents, mirrors and errors that are made up.</summary>
internal sealed class DemoEngine : IDisposable
{
    // The path of a Unix socket can only have about 100 characters.
    private readonly string home = Directory.CreateTempSubdirectory("ldm-").FullName;
    private readonly Process process;

    public DemoEngine(string scene)
    {
        Paths = new EnginePaths(
            OperatingSystem.IsWindows() ? $@"\\.\pipe\{Path.GetFileName(home)}" : Path.Combine(home, "engine.sock"),
            Path.Combine(home, "state"),
            IsolatedEngine.Program("ldm-demo"),
            IsIsolated: true);
        process = Process.Start(new ProcessStartInfo(Paths.Program, [scene])
        {
            Environment = { ["LDM_SOCKET"] = Paths.Pipe, ["LDM_STATE_DIR"] = Paths.StateDirectory },
            RedirectStandardOutput = true,
        })!;
    }

    public EnginePaths Paths { get; }

    public async Task<EngineClient> ConnectAsync()
    {
        while (true)
        {
            Assert.False(process.HasExited, "the demo engine has stopped");
            try
            {
                return await EngineClient.ConnectAsync(Paths.Pipe, TestContext.Current.CancellationToken);
            }
            catch (EngineException)
            {
                // It has just been started.
                await Task.Delay(10, TestContext.Current.CancellationToken);
            }
        }
    }

    public async Task<IReadOnlyList<DownloadInfo>> DownloadsAsync()
    {
        await using var client = await ConnectAsync();
        await foreach (var message in client.SubscribeAsync(TestContext.Current.CancellationToken))
        {
            if (message is EngineMessage.Snapshot(var snapshot))
            {
                return snapshot.Downloads;
            }
        }
        throw new InvalidOperationException("the demo engine sends no snapshot");
    }

    public void Dispose()
    {
        process.Kill();
        process.WaitForExit();
        process.Dispose();
        Directory.Delete(home, recursive: true);
    }
}
