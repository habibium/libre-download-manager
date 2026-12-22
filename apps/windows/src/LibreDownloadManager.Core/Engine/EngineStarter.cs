using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

public interface IEngineLauncher
{
    IEngineProcess Start(EnginePaths paths);
}

public interface IEngineProcess : IDisposable
{
    int Id { get; }
    bool HasExited { get; }
    /// <summary>Does nothing if the process has exited.</summary>
    void Kill();
}

/// <summary>Follows <c>Client::connect_or_start</c> in <c>crates/ldm-ipc</c>.</summary>
internal static class EngineStarter
{
    // Longer than the 5 s on Linux: a virus scanner may check the program before its first start.
    private static readonly TimeSpan StartTimeout = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan StartPoll = TimeSpan.FromMilliseconds(20);
    private static readonly TimeSpan RestartPause = TimeSpan.FromMilliseconds(300);

    public static async Task<EngineClient> ConnectOrStartAsync(
        EnginePaths paths, IEngineLauncher launcher, CancellationToken cancellation = default)
    {
        if (await TryConnectAsync(paths, cancellation).ConfigureAwait(false) is { } running)
        {
            return running;
        }
        var started = TimeProvider.System.GetTimestamp();
        var process = Start(paths, launcher);
        try
        {
            while (true)
            {
                await Task.Delay(StartPoll, cancellation).ConfigureAwait(false);
                if (await TryConnectAsync(paths, cancellation).ConfigureAwait(false) is { } client)
                {
                    await StopIfSurplusAsync(process, client, cancellation).ConfigureAwait(false);
                    return client;
                }
                if (TimeProvider.System.GetElapsedTime(started) >= StartTimeout)
                {
                    process.Kill();
                    throw new EngineException(
                        EngineFailure.CannotStart, $"cannot start the download engine: {LastWords(paths)}");
                }
                // The previous engine may still be shutting down and hold the lock.
                if (process.HasExited)
                {
                    await Task.Delay(RestartPause, cancellation).ConfigureAwait(false);
                    process.Dispose();
                    process = Start(paths, launcher);
                }
            }
        }
        finally
        {
            process.Dispose();
        }
    }

    /// <summary>
    /// Another client was faster. Our engine would wait for the lock and take over as soon as the
    /// user stops the other one.
    /// </summary>
    private static async Task StopIfSurplusAsync(
        IEngineProcess process, EngineClient client, CancellationToken cancellation)
    {
        try
        {
            var info = await client.CallAsync(Methods.Info, new Empty(), cancellation).ConfigureAwait(false);
            if (info.Pid != process.Id)
            {
                process.Kill();
            }
        }
        catch (EngineException)
        {
            // Whoever uses the client next finds out.
        }
    }

    private static async Task<EngineClient?> TryConnectAsync(EnginePaths paths, CancellationToken cancellation)
    {
        try
        {
            return await EngineClient.ConnectAsync(paths.Pipe, cancellation).ConfigureAwait(false);
        }
        catch (EngineException error) when (error.IsGone)
        {
            return null;
        }
    }

    private static IEngineProcess Start(EnginePaths paths, IEngineLauncher launcher)
    {
        try
        {
            Directory.CreateDirectory(paths.StateDirectory);
            return launcher.Start(paths);
        }
        catch (Exception error) when (error is not EngineException)
        {
            throw new EngineException(
                EngineFailure.CannotStart, $"cannot start the download engine: {paths.Program}: {error.Message}", error);
        }
    }

    /// <summary>The last thing the engine said before it gave up.</summary>
    private static string LastWords(EnginePaths paths)
    {
        try
        {
            using var log = new StreamReader(new FileStream(
                paths.LogFile, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete));
            var line = log.ReadToEnd().Split('\n').LastOrDefault(line => !string.IsNullOrWhiteSpace(line));
            if (line is not null)
            {
                return line.Trim().Replace("ldmd: ", "", StringComparison.Ordinal);
            }
        }
        catch (IOException)
        {
        }
        return $"no answer within {StartTimeout.TotalSeconds} s";
    }
}
