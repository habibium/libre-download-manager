using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;

namespace LibreDownloadManager.Core.Tests;

/// <summary>Against the real engine and a real server.</summary>
public sealed class EngineSessionTests : IClassFixture<TestServer>, IDisposable
{
    private readonly TestServer server;
    private readonly IsolatedEngine engine = new();
    private readonly EngineSession session;

    public EngineSessionTests(TestServer server)
    {
        this.server = server;
        session = EngineSession.Start(engine.Paths, engine.Launcher);
    }

    public void Dispose()
    {
        session.Dispose();
        engine.Dispose();
    }

    /// <summary>Skips messages until one is what the test waits for.</summary>
    private async Task<T> ReceiveAsync<T>(Func<T, bool>? condition = null) where T : EngineMessage
    {
        using var patience = CancellationTokenSource.CreateLinkedTokenSource(TestContext.Current.CancellationToken);
        patience.CancelAfter(TimeSpan.FromSeconds(30));
        await foreach (var message in session.Messages.ReadAllAsync(patience.Token))
        {
            if (message is T wanted && condition?.Invoke(wanted) != false)
            {
                return wanted;
            }
        }
        throw new InvalidOperationException("The session has ended");
    }

    /// <summary>Like the app, which cannot add anything before the first snapshot.</summary>
    private async Task<DownloadInfo> ConnectAndAddAsync(string path, bool startPaused = false)
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        return await AddAsync(path, startPaused);
    }

    private Task<DownloadInfo> AddAsync(string path, bool startPaused = false) => session.AddAsync(
        new AddRequest { Url = server.Url(path), Directory = engine.Downloads, StartPaused = startPaused });

    private async Task<DownloadInfo> UntilAsync(ulong id, DownloadState state) => (await ReceiveAsync<EngineMessage.Updated>(
        message => message.Download.Id == id && message.Download.State == state)).Download;

    [Fact]
    public async Task Starts_the_engine_and_downloads_a_file()
    {
        var first = await ReceiveAsync<EngineMessage.Snapshot>();
        Assert.Empty(first.Value.Downloads);
        Assert.Equal(8U, first.Value.Settings.Connections);

        var added = await AddAsync("/plain.bin");
        Assert.Equal(added.Id, (await ReceiveAsync<EngineMessage.Added>()).Download.Id);
        var done = await UntilAsync(added.Id, DownloadState.Completed);
        Assert.Equal((50_000_000UL, "50.0 MB", 1.0), (done.Downloaded, done.Text.Summary, done.Fraction));
        Assert.Equal(50_000_000, new FileInfo(Path.Combine(engine.Downloads, "plain.bin")).Length);

        await session.CallAsync(Methods.Remove, new RemoveParams(added.Id, DeleteFile: true));
        await ReceiveAsync<EngineMessage.Removed>(message => message.Id == added.Id);
        Assert.Empty(Directory.GetFiles(engine.Downloads));
    }

    [Fact]
    public async Task Controls_a_download()
    {
        var id = (await ConnectAndAddAsync("/slow.bin")).Id;
        await UntilAsync(id, DownloadState.Downloading);
        Assert.Equal(DownloadState.Paused, (await session.CallAsync(Methods.Pause, new IdParams(id))).State);
        var limited = await session.CallAsync(Methods.SetSpeedLimit, new SpeedLimitParams(id, 200_000));
        Assert.Equal(200_000UL, limited.SpeedLimit);
        await session.CallAsync(Methods.ResumeAll, new Empty());
        await UntilAsync(id, DownloadState.Downloading);
        await session.CallAsync(Methods.PauseAll, new Empty());
        await UntilAsync(id, DownloadState.Paused);
        Assert.Equal(DownloadState.Cancelled, (await session.CallAsync(Methods.Cancel, new IdParams(id))).State);
        await session.CallAsync(Methods.ClearFinished, new Empty());
        await ReceiveAsync<EngineMessage.Removed>(message => message.Id == id);
    }

    [Fact]
    public async Task Can_add_without_starting()
    {
        var added = await ConnectAndAddAsync("/slow.bin", startPaused: true);
        Assert.Equal((DownloadState.Paused, 0UL), (added.State, added.Downloaded));
    }

    [Fact]
    public async Task Updates_settings_and_hears_about_it()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        var updated = await session.CallAsync(
            Methods.UpdateSettings, new SettingsPatch { MaxConcurrent = 5, DownloadDir = engine.Downloads });
        Assert.Equal((5U, 8U, engine.Downloads), (updated.MaxConcurrent, updated.Connections, updated.DownloadDir));
        Assert.Equal(updated, (await ReceiveAsync<EngineMessage.SettingsChanged>()).Settings);
    }

    [Fact]
    public async Task Refusals_leave_the_connection_usable()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        var unknown = await Assert.ThrowsAsync<EngineException>(() => session.CallAsync(Methods.Pause, new IdParams(99)));
        Assert.Equal(EngineFailure.Refused, unknown.Failure);
        Assert.True(char.IsUpper(unknown.Message[0]), unknown.Message);
        await Assert.ThrowsAsync<EngineException>(() => session.AddAsync(new AddRequest { Url = "ftp://a.test/1" }));
        Assert.Equal(1U, (await session.CallAsync(Methods.Info, new Empty())).Protocol);
    }

    [Fact]
    public async Task Failed_downloads_say_why()
    {
        var failed = await UntilAsync((await ConnectAndAddAsync("/error-404.bin")).Id, DownloadState.Failed);
        Assert.Contains("404", failed.Text.Status, StringComparison.Ordinal);
    }

    [Fact]
    public async Task Restarts_a_crashed_engine_and_continues()
    {
        var id = (await ConnectAndAddAsync("/slow.bin")).Id;
        await UntilAsync(id, DownloadState.Downloading);
        using (var process = await engine.ProcessAsync())
        {
            process.Kill();
        }
        Assert.Equal("Reconnecting to the download engine…", (await ReceiveAsync<EngineMessage.Lost>()).Reason);
        var restored = await ReceiveAsync<EngineMessage.Snapshot>();
        Assert.Equal(id, Assert.Single(restored.Value.Downloads).Id);
        // This connection still belongs to the engine that crashed.
        Assert.Equal(DownloadState.Paused, (await session.CallAsync(Methods.Pause, new IdParams(id))).State);
    }

    [Fact]
    public async Task Leaves_an_engine_alone_that_was_stopped_elsewhere()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        await using (var other = await EngineClient.ConnectAsync(engine.Paths.Pipe, TestContext.Current.CancellationToken))
        {
            await other.CallAsync(Methods.Shutdown, new Empty(), TestContext.Current.CancellationToken);
        }
        await ReceiveAsync<EngineMessage.Stopped>();
        await Task.Delay(1000, TestContext.Current.CancellationToken);
        var gone = await Assert.ThrowsAsync<EngineException>(() => session.CallAsync(Methods.Info, new Empty()));
        Assert.Equal("The download engine is not running", gone.Message);

        session.RetryNow();
        await ReceiveAsync<EngineMessage.Snapshot>();
    }

    [Fact]
    public async Task Notices_when_somebody_else_starts_the_engine_again()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        await using (var other = await EngineClient.ConnectAsync(engine.Paths.Pipe, TestContext.Current.CancellationToken))
        {
            await other.CallAsync(Methods.Shutdown, new Empty(), TestContext.Current.CancellationToken);
        }
        await ReceiveAsync<EngineMessage.Stopped>();
        await using var starter = await EngineStarter.ConnectOrStartAsync(
            engine.Paths, engine.Launcher, TestContext.Current.CancellationToken);
        await ReceiveAsync<EngineMessage.Snapshot>();
    }

    [Fact]
    public async Task Stays_silent_after_stopping_the_engine_itself()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        await session.ShutDownAsync();
        await Task.Delay(1000, TestContext.Current.CancellationToken);
        Assert.False(session.Messages.TryRead(out _));
        await Assert.ThrowsAsync<EngineException>(engine.ProcessAsync);
    }

    [Fact]
    public async Task Sends_the_last_command_before_exiting()
    {
        var id = (await ConnectAndAddAsync("/slow.bin")).Id;
        await UntilAsync(id, DownloadState.Downloading);
        var pausing = session.CallAsync(Methods.Pause, new IdParams(id));
        session.Finish();
        Assert.True(pausing.IsCompletedSuccessfully);
    }

    [Fact]
    public async Task Clients_start_exactly_one_engine()
    {
        await ReceiveAsync<EngineMessage.Snapshot>();
        await session.ShutDownAsync();
        for (var round = 0; round < 3; round++)
        {
            // Starts while the previous engine is still shutting down.
            var clients = await Task.WhenAll(Enumerable.Range(0, 8).Select(_ => Task.Run(() =>
                EngineStarter.ConnectOrStartAsync(engine.Paths, engine.Launcher, TestContext.Current.CancellationToken))));
            var pids = new HashSet<uint>();
            foreach (var client in clients)
            {
                pids.Add((await client.CallAsync(Methods.Info, new Empty(), TestContext.Current.CancellationToken)).Pid);
            }
            Assert.Single(pids);
            await clients[0].CallAsync(Methods.Shutdown, new Empty(), TestContext.Current.CancellationToken);
            foreach (var client in clients)
            {
                await client.DisposeAsync();
            }
        }
        // Engines that lost the race must not take over once the user has quit.
        await Task.Delay(1500, TestContext.Current.CancellationToken);
        await Assert.ThrowsAsync<EngineException>(engine.ProcessAsync);
    }
}

public sealed class EngineFailureTests : IDisposable
{
    private readonly IsolatedEngine engine = new();

    public void Dispose() => engine.Dispose();

    private async Task<string> LossAsync(EnginePaths paths)
    {
        using var session = EngineSession.Start(paths, engine.Launcher);
        var message = await session.Messages.ReadAsync(TestContext.Current.CancellationToken);
        return Assert.IsType<EngineMessage.Lost>(message).Reason;
    }

    [Fact]
    public async Task Says_why_the_engine_cannot_start()
    {
        var blocked = Path.Combine(engine.Downloads, "file");
        await File.WriteAllTextAsync(blocked, "", TestContext.Current.CancellationToken);
        Assert.StartsWith(
            "Cannot start the download engine:", await LossAsync(engine.Paths with { StateDirectory = blocked }),
            StringComparison.Ordinal);
    }

    [Fact]
    public void Refuses_an_engine_with_another_protocol()
    {
        EngineSession.CheckProtocol(new EngineInfo("0.1.0", Methods.ProtocolVersion, 1));
        var error = Assert.Throws<EngineException>(
            () => EngineSession.CheckProtocol(new EngineInfo("9.9", Methods.ProtocolVersion + 1, 1)));
        Assert.Contains("version 9.9 is still running", error.Message, StringComparison.Ordinal);
    }
}
