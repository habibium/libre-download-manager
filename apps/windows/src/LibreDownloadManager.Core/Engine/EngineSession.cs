using System.Diagnostics.CodeAnalysis;
using System.Threading.Channels;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

/// <summary>
/// Keeps in touch with the engine for as long as the app runs, over separate connections for events,
/// commands, views and adding downloads.
/// </summary>
public sealed class EngineSession : IEngine, IDisposable
{
    private static readonly TimeSpan FirstRetry = TimeSpan.FromMilliseconds(500);
    private static readonly TimeSpan LastRetry = TimeSpan.FromSeconds(30);
    /// <summary>A connection that lasted this long was healthy, so the backoff starts over.</summary>
    private static readonly TimeSpan Healthy = TimeSpan.FromSeconds(10);
    private static readonly TimeSpan CommandTimeout = TimeSpan.FromSeconds(30);
    /// <summary>How often to look whether somebody else has started the engine again.</summary>
    private static readonly TimeSpan ReturnPoll = TimeSpan.FromSeconds(3);
    private static readonly TimeSpan ExitGrace = TimeSpan.FromSeconds(1);

    private readonly EnginePaths paths;
    private readonly IEngineLauncher launcher;
    private readonly Connection commands;
    private readonly Connection queries;
    private readonly Connection adds;
    private readonly CancellationTokenSource lifetime = new();
    private readonly SemaphoreSlim wake = new(0);
    private volatile bool stopRequested;

    // Bounded: when the UI falls behind, the engine notices and sends a new snapshot.
    private readonly Channel<EngineMessage> messages = Channel.CreateBounded<EngineMessage>(
        new BoundedChannelOptions(256) { SingleReader = true, SingleWriter = true });

    private EngineSession(EnginePaths paths, IEngineLauncher launcher)
    {
        this.paths = paths;
        this.launcher = launcher;
        commands = new Connection(paths.Pipe, CommandTimeout);
        queries = new Connection(paths.Pipe, CommandTimeout);
        adds = new Connection(paths.Pipe, Timeout.InfiniteTimeSpan);
    }

    public ChannelReader<EngineMessage> Messages => messages.Reader;

    /// <summary>Connects in the background, starting the engine if necessary.</summary>
    public static EngineSession Start(EnginePaths paths, IEngineLauncher launcher)
    {
        var session = new EngineSession(paths, launcher);
        _ = Task.Run(session.FollowAsync);
        return session;
    }

    public Task<TResult> CallAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters) =>
        commands.CallAsync(method, parameters);

    public Task<TResult> QueryAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters) =>
        queries.CallAsync(method, parameters);

    public Task<DownloadInfo> AddAsync(AddRequest request) => adds.CallAsync(Methods.Add, request);

    public async Task<TResult> AskAsync<TParams, TResult>(
        Method<TParams, TResult> method, TParams parameters, CancellationToken cancellation)
    {
        await using var client = await EngineClient.ConnectAsync(paths.Pipe, cancellation).ConfigureAwait(false);
        return await client.CallAsync(method, parameters, cancellation).ConfigureAwait(false);
    }

    public async Task ShutDownAsync()
    {
        stopRequested = true;
        try
        {
            await commands.CallAsync(Methods.Shutdown, new Empty()).ConfigureAwait(false);
        }
        catch (EngineException error) when (error.IsGone)
        {
        }
        catch (EngineException)
        {
            stopRequested = false;
            throw;
        }
    }

    public void RetryNow()
    {
        if (wake.CurrentCount == 0)
        {
            wake.Release();
        }
    }

    /// <summary>Gives commands sent just before the app exits a moment to reach the engine.</summary>
    public void Finish() =>
        Task.WaitAll([commands.WhenIdleAsync(ExitGrace), adds.WhenIdleAsync(ExitGrace)], ExitGrace);

    public void Dispose() => lifetime.Cancel();

    private async Task FollowAsync()
    {
        try
        {
            var delay = FirstRetry;
            while (!stopRequested)
            {
                var started = TimeProvider.System.GetTimestamp();
                EngineException error;
                try
                {
                    await ForwardEventsAsync().ConfigureAwait(false);
                    if (stopRequested)
                    {
                        return;
                    }
                    await PublishAsync(new EngineMessage.Stopped()).ConfigureAwait(false);
                    await WaitForReturnAsync().ConfigureAwait(false);
                    delay = FirstRetry;
                    continue;
                }
                catch (EngineException caught)
                {
                    error = caught;
                }
                if (stopRequested)
                {
                    return;
                }
                await PublishAsync(new EngineMessage.Lost(DescribeLoss(error))).ConfigureAwait(false);
                if (TimeProvider.System.GetElapsedTime(started) > Healthy)
                {
                    delay = FirstRetry;
                }
                var asked = await wake.WaitAsync(delay, lifetime.Token).ConfigureAwait(false);
                delay = asked ? FirstRetry : TimeSpan.FromTicks(Math.Min(delay.Ticks * 2, LastRetry.Ticks));
            }
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception error)
        {
            // Hands a bug to the reader of the messages instead of falling silent.
            messages.Writer.TryComplete(error);
        }
    }

    /// <summary>Returns when somebody has stopped the engine on purpose.</summary>
    private async Task ForwardEventsAsync()
    {
        await using var client =
            await EngineStarter.ConnectOrStartAsync(paths, launcher, lifetime.Token).ConfigureAwait(false);
        CheckProtocol(await client.CallAsync(Methods.Info, new Empty(), lifetime.Token).ConfigureAwait(false));
        await foreach (var message in client.SubscribeAsync(lifetime.Token).ConfigureAwait(false))
        {
            if (message is not EngineMessage.Stopped)
            {
                await PublishAsync(message).ConfigureAwait(false);
            }
        }
    }

    private async Task WaitForReturnAsync()
    {
        while (!await wake.WaitAsync(ReturnPoll, lifetime.Token).ConfigureAwait(false))
        {
            try
            {
                await using var client =
                    await EngineClient.ConnectAsync(paths.Pipe, lifetime.Token).ConfigureAwait(false);
                return;
            }
            catch (EngineException)
            {
            }
        }
    }

    private ValueTask PublishAsync(EngineMessage message) => messages.Writer.WriteAsync(message, lifetime.Token);

    internal static void CheckProtocol(EngineInfo engine)
    {
        if (engine.Protocol != Methods.ProtocolVersion)
        {
            throw EngineException.Protocol(
                $"version {engine.Version} is still running and does not match this app. "
                + "Choose “Quit and stop downloads” and start the app again");
        }
    }

    internal static string DescribeLoss(EngineException error) =>
        error.IsGone ? "Reconnecting to the download engine…" : error.Message;

    [SuppressMessage("Design", "CA1001", Justification = "The semaphore holds no handle until its AvailableWaitHandle is used.")]
    private sealed class Connection(string pipe, TimeSpan timeout)
    {
        private readonly SemaphoreSlim gate = new(1);
        private EngineClient? client;

        public async Task<TResult> CallAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
        {
            await gate.WaitAsync().ConfigureAwait(false);
            try
            {
                // An idle connection only turns out to be dead when it is used. The engine was
                // restarted since then, so ask the new one.
                if (client is not null)
                {
                    try
                    {
                        return await CallOnceAsync(method, parameters).ConfigureAwait(false);
                    }
                    catch (EngineException error) when (error.IsGone)
                    {
                    }
                }
                return await CallOnceAsync(method, parameters).ConfigureAwait(false);
            }
            finally
            {
                gate.Release();
            }
        }

        public async Task WhenIdleAsync(TimeSpan patience)
        {
            if (await gate.WaitAsync(patience).ConfigureAwait(false))
            {
                gate.Release();
            }
        }

        private async Task<TResult> CallOnceAsync<TParams, TResult>(
            Method<TParams, TResult> method, TParams parameters)
        {
            using var deadline = new CancellationTokenSource(timeout);
            var usable = false;
            try
            {
                client ??= await EngineClient.ConnectAsync(pipe, deadline.Token).ConfigureAwait(false);
                var result = await client.CallAsync(method, parameters, deadline.Token).ConfigureAwait(false);
                usable = true;
                return result;
            }
            catch (EngineException error) when (error.Failure == EngineFailure.Refused)
            {
                usable = true;
                throw;
            }
            catch (OperationCanceledException error)
            {
                throw new EngineException(EngineFailure.TimedOut, "the download engine does not answer", error);
            }
            finally
            {
                // A late answer would be mistaken for the answer to the next call.
                if (!usable && client is not null)
                {
                    await client.DisposeAsync().ConfigureAwait(false);
                    client = null;
                }
            }
        }
    }
}
