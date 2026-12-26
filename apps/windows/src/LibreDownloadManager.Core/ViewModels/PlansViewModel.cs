using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Why downloads wait or are slow, and what happens when all of them are done.</summary>
public sealed class PlansViewModel(IEngine engine, IShell shell, TimeProvider? clock = null) : Observable
{
    private readonly TimeProvider clock = clock ?? TimeProvider.System;
    private EngineStatus status = new();
    private Settings settings = new();
    private bool hasWaiting;
    private bool isRunning;
    private int countdown;

    /// <summary>"Downloads wait until 01:00", or empty.</summary>
    public string WaitNote => hasWaiting && status.WaitsUntil is { } until
        ? $"Downloads wait until {Moment.Describe(until)}"
        : "";
    public bool IsWaiting => WaitNote.Length > 0;

    /// <summary>Empty while nothing runs that it could slow down.</summary>
    public string SlowNote => isRunning && status.IsSlow
        ? Format.Unbroken($"Slow mode is on: {Format.Speed(settings.SlowLimit)} at most")
        : "";
    public bool ShowsSlow => SlowNote.Length > 0;
    /// <summary>By the clock, it ends with its hours.</summary>
    public bool IsSlowByHand => settings.SlowNow;

    public WhenDone WhenDone => status.WhenDone;

    /// <summary>"Shuts down in 43 seconds", or empty.</summary>
    public string Countdown
    {
        get
        {
            if (status is not { WhenDoneAt: { } at, WhenDone: not WhenDone.Nothing })
            {
                return "";
            }
            var what = status.WhenDone == WhenDone.Sleep ? "Sleeps" : "Shuts down";
            var left = at - clock.GetUtcNow().ToUnixTimeSeconds();
            return left > 0 ? $"{what} in {Format.Count(left, "second", "seconds")}" : $"{what} now";
        }
    }

    public bool IsCountingDown => Countdown.Length > 0;

    internal void Follow(EngineStatus status, Settings settings)
    {
        (this.status, this.settings) = (status, settings);
        Refresh();
        _ = CountDownAsync(++countdown);
    }

    internal void Follow(IEnumerable<DownloadInfo> downloads)
    {
        var before = (hasWaiting, isRunning);
        (hasWaiting, isRunning) = (false, false);
        foreach (var info in downloads)
        {
            hasWaiting |= info is { State: DownloadState.Queued, StartAt: null };
            isRunning |= info.State.IsActive || info.State == DownloadState.Seeding;
        }
        if (before != (hasWaiting, isRunning))
        {
            Refresh();
        }
    }

    public Task SetSlowAsync(bool isSlow) =>
        SendAsync(Methods.UpdateSettings, new SettingsPatch { SlowNow = isSlow });

    public Task SetWhenDoneAsync(WhenDone action) => SendAsync(Methods.SetWhenDone, new WhenDoneParams(action));

    private async Task CountDownAsync(int run)
    {
        while (run == countdown && IsCountingDown)
        {
            await Task.Delay(TimeSpan.FromSeconds(1), clock);
            Notify(nameof(Countdown));
        }
    }

    private async Task SendAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        try
        {
            await engine.CallAsync(method, parameters);
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
            // Back to what holds, because the menu has a check mark already.
            Refresh();
        }
    }

    private void Refresh()
    {
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(WaitNote), nameof(IsWaiting), nameof(SlowNote), nameof(ShowsSlow), nameof(IsSlowByHand),
            nameof(WhenDone), nameof(Countdown), nameof(IsCountingDown),
        ])
        {
            Notify(name);
        }
    }
}
