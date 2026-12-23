using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public enum MainContent
{
    /// <summary>Starting the engine usually takes a moment only, and a spinner would flash.</summary>
    Blank,
    Starting,
    Failed,
    Empty,
    NoMatch,
    List,
}

/// <summary>The downloads and the state of the engine. Used on the UI thread only.</summary>
public sealed class MainViewModel : Observable
{
    /// <summary>Progress of all downloads is drawn together, because every drawing costs the same.</summary>
    private static readonly TimeSpan ProgressInterval = TimeSpan.FromMilliseconds(500);
    private static readonly TimeSpan SpinnerDelay = TimeSpan.FromMilliseconds(500);
    /// <summary>In seconds.</summary>
    private const int SpaceCheckInterval = 5;

    private enum Connection
    {
        /// <summary>No answer yet, and none refused either.</summary>
        Starting,
        Connected,
        Lost,
    }

    private readonly IEngine engine;
    private readonly IShell shell;
    private readonly AppMemory memory;
    private readonly Func<string, Drive?> driveOf;
    private readonly Removals removals;
    private readonly Poll poll;
    private readonly HashSet<ulong> ownDownloads = [];
    private int adding;
    private int ticks;
    private bool progressScheduled;
    private bool isVisible = true;
    private bool isListVisible = true;

    private Connection connection;
    private bool slowStart;
    private AddViewModel? add;
    /// <summary>What to offer once the settings are known.</summary>
    private Offer? waitingOffer;
    private ulong? toReveal;

    private IReadOnlyList<DownloadViewModel> chosen = [];
    private Settings? settings;
    private MainContent content;
    private string lostTitle = "";
    private string lostText = "";
    private string lostAction = "";
    private string spaceWarning = "";

    public MainViewModel(IEngine engine, IShell shell, AppMemory memory, Func<string, Drive?>? driveOf = null)
    {
        this.engine = engine;
        this.shell = shell;
        this.memory = memory;
        this.driveOf = driveOf ?? SpaceCheck.DriveOf;
        removals = new Removals(engine, shell, List);
        poll = new Poll(AskForTotalsAsync);
        Details = new DetailsViewModel(engine, shell);
        Statistics = new StatisticsViewModel(engine, () => List.Infos);
        List.Changed += Refresh;
    }

    public DownloadList List { get; } = new();
    public TotalViewModel Total { get; } = new();
    public DetailsViewModel Details { get; }
    public StatisticsViewModel Statistics { get; }

    /// <summary>A download that was just added is on top of the list.</summary>
    public event Action<DownloadViewModel>? Reveal;

    public Settings? Settings
    {
        get => settings;
        private set => Set(ref settings, value);
    }

    public MainContent Content
    {
        get => content;
        private set => Set(ref content, value);
    }

    public string LostTitle { get => lostTitle; private set => Set(ref lostTitle, value); }
    public string LostText { get => lostText; private set => Set(ref lostText, value); }
    public string LostAction { get => lostAction; private set => Set(ref lostAction, value); }

    /// <summary>The list stays in view, so the loss is told above it.</summary>
    public bool IsLostWithDownloads => connection == Connection.Lost && !List.IsEmpty;

    public string NoMatchTitle => NoMatch.Title;
    public string NoMatchText => NoMatch.Text;

    private (string Title, string Text) NoMatch => (List.Search.Trim(), List.Filter) switch
    {
        ({ Length: > 0 }, _) => ("No results found", "Try a different search or show all downloads"),
        (_, Filter.Active) => ("Nothing is running", "Add a link, or resume a paused download"),
        _ => ("Nothing finished yet", "Finished and failed downloads are listed here until you clear them"),
    };

    public bool CanAdd => connection == Connection.Connected;
    public bool HasDownloads => !List.IsEmpty;
    public bool CanPauseAll => List.Infos.Any(info => info.State.CanPause);
    public bool CanResumeAll => List.Infos.Any(info => info.State == DownloadState.Paused);
    public bool CanClearFinished => List.Infos.Any(info => info.State.IsFinished);
    public bool IsRunning => List.Infos.Any(info => info.State.IsActive || info.State == DownloadState.Seeding);

    /// <summary>Empty as long as everything in the queue fits.</summary>
    public string SpaceWarning
    {
        get => spaceWarning;
        private set
        {
            if (Set(ref spaceWarning, value))
            {
                Notify(nameof(IsShortOfSpace));
            }
        }
    }

    public bool IsShortOfSpace => SpaceWarning.Length > 0;

    /// <summary>Until downloads have come from the browser, or the user has declined.</summary>
    public bool ShowsBrowserHint => !memory.Memories.KnowsBrowser;
    public bool ShowsBrowserHintWithDownloads => ShowsBrowserHint && HasDownloads;

    /// <summary>What the user has chosen in the list, the latest first.</summary>
    public IReadOnlyList<DownloadViewModel> Chosen
    {
        get => chosen;
        set
        {
            chosen = value;
            Notify(nameof(HasSeveralChosen));
            Notify(nameof(ChosenLabel));
            Details.Show(value.Count > 0 ? value[0] : null);
        }
    }

    public bool HasSeveralChosen => Chosen.Count > 1;
    public string ChosenLabel => $"{Chosen.Count} selected";

    /// <summary>While nobody sees the window, progress is collected but not drawn.</summary>
    public bool IsVisible
    {
        get => isVisible;
        set
        {
            isVisible = value;
            Details.IsVisible = value && IsListVisible;
            Statistics.IsWindowVisible = value;
            UpdatePolling();
            DrawProgress();
        }
    }

    /// <summary>Another page may be in front of the list.</summary>
    public bool IsListVisible
    {
        get => isListVisible;
        set
        {
            isListVisible = value;
            Details.IsVisible = value && IsVisible;
            UpdatePolling();
        }
    }

    // Engine

    /// <summary>Runs until the app ends.</summary>
    public async Task ListenAsync()
    {
        _ = ShowSpinnerIfSlowAsync();
        await foreach (var message in engine.Messages.ReadAllAsync())
        {
            Receive(message);
        }
    }

    public void Receive(EngineMessage message)
    {
        switch (message)
        {
            case EngineMessage.Snapshot(var snapshot):
                connection = Connection.Connected;
                Settings = snapshot.Settings;
                List.ReplaceAll(snapshot.Downloads);
                LearnFromSnapshot();
                if (waitingOffer is { } offer)
                {
                    waitingOffer = null;
                    _ = OpenAddDialogAsync(offer);
                }
                break;
            case EngineMessage.Updated(var info):
                if (List.Update(info))
                {
                    _ = DrawProgressSoonAsync();
                }
                break;
            case EngineMessage.Added(var info):
                List.Upsert(info);
                LearnFrom(info);
                RevealAdded();
                break;
            case EngineMessage.Removed(var id):
                List.Remove(id);
                break;
            case EngineMessage.SettingsChanged(var changed):
                Settings = changed;
                break;
            case EngineMessage.Lost(var reason):
                Disconnected("Cannot reach the download engine", reason, "Try again");
                break;
            case EngineMessage.Stopped:
                Disconnected("Download engine stopped", "The download engine was stopped", "Start again");
                break;
        }
    }

    public void RetryNow() => engine.RetryNow();

    /// <summary>Opening the app again is a request to have the engine back.</summary>
    public void ReconnectIfLost()
    {
        if (connection == Connection.Lost)
        {
            engine.RetryNow();
        }
    }

    private async Task ShowSpinnerIfSlowAsync()
    {
        await Task.Delay(SpinnerDelay);
        slowStart = true;
        Refresh();
    }

    private void Disconnected(string title, string text, string action)
    {
        LostTitle = title;
        LostText = text;
        LostAction = action;
        connection = Connection.Lost;
        Refresh();
    }

    private async Task DrawProgressSoonAsync()
    {
        if (progressScheduled)
        {
            return;
        }
        progressScheduled = true;
        await Task.Delay(ProgressInterval);
        progressScheduled = false;
        DrawProgress();
    }

    private void DrawProgress()
    {
        if (IsVisible)
        {
            List.DrawProgress();
        }
    }

    private void Refresh()
    {
        Content = connection switch
        {
            Connection.Starting => slowStart ? MainContent.Starting : MainContent.Blank,
            Connection.Lost when List.IsEmpty => MainContent.Failed,
            _ when List.IsEmpty => MainContent.Empty,
            _ when List.Visible.Count == 0 => MainContent.NoMatch,
            _ => MainContent.List,
        };
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(NoMatchTitle), nameof(NoMatchText), nameof(IsLostWithDownloads), nameof(CanAdd), nameof(HasDownloads), nameof(CanPauseAll),
            nameof(CanResumeAll), nameof(CanClearFinished), nameof(IsRunning), nameof(ShowsBrowserHintWithDownloads),
        ])
        {
            Notify(name);
        }
        UpdatePolling();
    }

    // Totals and free space

    private void UpdatePolling() =>
        poll.IsActive = IsVisible && IsListVisible && IsRunning && connection == Connection.Connected;

    private async Task AskForTotalsAsync()
    {
        if (ticks++ % SpaceCheckInterval == 0)
        {
            await CheckSpaceAsync();
        }
        Total.Show(await engine.QueryAsync(Methods.Stats, new Empty()), List.Infos);
    }

    public async Task CheckSpaceAsync()
    {
        var needs = SpaceCheck.NeedsOf(List.Infos);
        // In the background, because a drive may have to wake up first.
        SpaceWarning = await Task.Run(() => SpaceCheck.Find(needs, driveOf)) is { } shortage
            ? Format.Unbroken($"The queue needs {Format.Size(shortage.Missing)} more than there is on the drive of “{shortage.Folder}”.")
            : "";
    }

    public void FreeSpace() => shell.OpenLink("ms-settings:storagesense");

    // Downloads from the browser

    private void LearnFromSnapshot()
    {
        // Something has arrived while the app was closed.
        if (memory.Memories.NewestDownload < List.Newest)
        {
            ForgetBrowserHint();
        }
        memory.Change(memories => memories with { NewestDownload = List.Newest ?? 0 });
    }

    private void LearnFrom(DownloadInfo added)
    {
        if (add is null && adding == 0 && !ownDownloads.Contains(added.Id))
        {
            ForgetBrowserHint();
        }
        memory.Change(memories => memories with { NewestDownload = List.Newest });
    }

    public void ForgetBrowserHint()
    {
        memory.Change(memories => memories with { KnowsBrowser = true });
        Notify(nameof(ShowsBrowserHint));
        Notify(nameof(ShowsBrowserHintWithDownloads));
    }

    // Adding

    /// <summary>Opens the dialog with what there is to add, or says why there is nothing.</summary>
    public void Take(Offer offer, string otherwise)
    {
        if (offer.IsEmpty)
        {
            shell.Show(new Notice(otherwise));
        }
        else
        {
            _ = OpenAddDialogAsync(offer);
        }
    }

    public async Task OpenAddDialogAsync(Offer offer)
    {
        if (add is not null)
        {
            await add.TakeAsync(offer);
            return;
        }
        if (connection != Connection.Connected || Settings is null)
        {
            waitingOffer = offer;
            return;
        }
        var dialog = add = new AddViewModel(engine, shell, Settings, driveOf);
        try
        {
            await dialog.TakeAsync(offer);
            await shell.ShowAddDialogAsync(dialog);
        }
        finally
        {
            add = null;
        }

        adding++;
        try
        {
            // The user may have closed the dialog while a slow server was still being asked.
            if (await dialog.CloseAsync() is { } failure)
            {
                shell.Show(new Notice(failure, IsError: true));
            }
        }
        finally
        {
            adding--;
        }
        ownDownloads.UnionWith(dialog.Added);
        if (dialog.Added.Count > 0)
        {
            RevealSoon(dialog.Added[^1]);
        }
    }

    /// <summary>
    /// Its event comes over another connection than the answer to the request, so it may not be in the
    /// list yet.
    /// </summary>
    private void RevealSoon(ulong id)
    {
        List.Search = "";
        if (List.Filter == Filter.Finished)
        {
            List.Filter = Filter.All;
        }
        toReveal = id;
        RevealAdded();
    }

    private void RevealAdded()
    {
        if (toReveal is { } id && List.Find(id) is { } download)
        {
            toReveal = null;
            Reveal?.Invoke(download);
        }
    }

    // Commands

    public Task PauseAllAsync() => SendAsync(Methods.PauseAll, new Empty());

    public Task ResumeAllAsync() => SendAsync(Methods.ResumeAll, new Empty());

    /// <summary>Only what is in view, so that nothing goes that the user cannot see.</summary>
    public void ClearFinished() => removals.Remove(
        [.. List.Visible.Select(download => download.Info).Where(info => info.State.IsFinished)]);

    public bool CanUndo => removals.CanUndo;

    public void Undo() => removals.Undo();

    /// <summary>For the end of the app.</summary>
    public Task CommitRemovalAsync() => removals.CommitAsync();

    public async Task QuitAndStopAsync()
    {
        await removals.CommitAsync();
        try
        {
            await engine.ShutDownAsync();
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
            return;
        }
        shell.Close();
    }

    public async Task SetPriorityAsync(IReadOnlyList<DownloadViewModel> downloads, Priority priority)
    {
        foreach (var download in downloads.Where(download => download.Info.Priority != priority).ToList())
        {
            await SendAsync(Methods.SetPriority, new PriorityParams(download.Id, priority));
        }
    }

    /// <summary>One step up or down for each of them.</summary>
    public async Task ShiftPriorityAsync(IReadOnlyList<DownloadViewModel> downloads, int steps)
    {
        foreach (var download in downloads.Where(download => !download.Info.State.HasFile).ToList())
        {
            var priority = (Priority)Math.Clamp((int)download.Info.Priority + steps, (int)Priority.Low, (int)Priority.High);
            await SetPriorityAsync([download], priority);
        }
    }

    public async Task RunAsync(IReadOnlyList<DownloadViewModel> downloads, DownloadCommand command)
    {
        // The state may have changed since the menu was opened.
        var able = downloads.Where(download => download.Allows(command)).ToList();
        switch (command)
        {
            case DownloadCommand.Remove:
                removals.Remove([.. able.Select(download => download.Info)]);
                break;
            case DownloadCommand.CopyLink when able.Count > 0:
                shell.Copy(
                    string.Join('\n', able.Select(download => download.Info.Url)),
                    able.Count == 1 ? "Link copied" : $"{able.Count} links copied");
                break;
            default:
                foreach (var download in able)
                {
                    await RunAsync(download.Info, command);
                }
                break;
        }
    }

    private async Task RunAsync(DownloadInfo info, DownloadCommand command)
    {
        switch (command)
        {
            case DownloadCommand.Open:
                await OpenAsync(info);
                break;
            case DownloadCommand.ShowInExplorer:
                await ShowInExplorerAsync(info);
                break;
            case DownloadCommand.Pause:
                await SendAsync(Methods.Pause, new IdParams(info.Id));
                break;
            case DownloadCommand.Resume:
                await SendAsync(Methods.Resume, new IdParams(info.Id));
                break;
            case DownloadCommand.LimitSpeed:
                if (await shell.AskSpeedLimitAsync(info.Filename, info.SpeedLimit) is { } limit)
                {
                    await SendAsync(Methods.SetSpeedLimit, new SpeedLimitParams(info.Id, limit));
                }
                break;
            case DownloadCommand.Cancel:
                if (info.Downloaded == 0 || await AskToDropPartAsync(info, "Cancel download"))
                {
                    await SendAsync(Methods.Cancel, new IdParams(info.Id));
                }
                break;
            case DownloadCommand.StartOver:
                if ((info.Downloaded == 0 || await AskToDropPartAsync(info, "Start over"))
                    && await SendAsync(Methods.Cancel, new IdParams(info.Id)))
                {
                    await SendAsync(Methods.Resume, new IdParams(info.Id));
                }
                break;
            case DownloadCommand.DeleteFile:
                await DeleteFileAsync(info);
                break;
            case DownloadCommand.ChooseFolder:
                await MoveToAnotherFolderAsync(info);
                break;
            case DownloadCommand.FreeSpace:
                FreeSpace();
                break;
            case DownloadCommand.OpenPage:
                shell.OpenLink(info.Url);
                break;
        }
    }

    private async Task DeleteFileAsync(DownloadInfo info)
    {
        if (!await ExistsAsync(info.FilePath))
        {
            shell.Show(new Notice($"“{info.Filename}” has been moved or deleted already"));
        }
        else if (await shell.HasRecycleBinAsync(info.Directory))
        {
            removals.Remove([info], withFile: true);
        }
        else if (await shell.ConfirmAsync(new Question(
            "Delete file for good?",
            $"There is no Recycle Bin on the drive of “{info.Directory}”, so “{info.Filename}” cannot be brought back.",
            "Delete")))
        {
            await SendAsync(Methods.Remove, new RemoveParams(info.Id, DeleteFile: true));
        }
    }

    private Task<bool> AskToDropPartAsync(DownloadInfo info, string action) => shell.ConfirmAsync(
        new Question($"{action}?", $"The part of “{info.Filename}” downloaded so far will be deleted.", action));

    /// <summary>The engine cannot move a download, so this adds it again and drops the failed one.</summary>
    private async Task MoveToAnotherFolderAsync(DownloadInfo info)
    {
        if (await shell.PickFolderAsync(info.Directory) is not { } folder)
        {
            return;
        }
        adding++;
        try
        {
            var added = await engine.AddAsync(new AddRequest
            {
                Url = info.Url,
                Directory = folder,
                Filename = info.Filename,
                SpeedLimit = info.SpeedLimit,
                Priority = info.Priority,
            });
            ownDownloads.Add(added.Id);
            RevealSoon(added.Id);
            await SendAsync(Methods.Remove, new RemoveParams(info.Id, DeleteFile: false));
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
        }
        finally
        {
            adding--;
        }
    }

    private async Task OpenAsync(DownloadInfo info)
    {
        if (await ExistsAsync(info.FilePath))
        {
            shell.OpenFile(info.FilePath);
        }
        else
        {
            shell.Show(new Notice($"“{info.Filename}” has been moved or deleted", IsError: true));
        }
    }

    private async Task ShowInExplorerAsync(DownloadInfo info)
    {
        if (await ExistsAsync(info.FilePath))
        {
            shell.SelectInExplorer(info.FilePath);
        }
        else
        {
            shell.OpenFile(info.Directory);
        }
    }

    /// <summary>In the background, because a network drive can take its time. Torrents can be folders.</summary>
    private static Task<bool> ExistsAsync(string path) => Task.Run(() => Path.Exists(path));

    private async Task<bool> SendAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        try
        {
            await engine.CallAsync(method, parameters);
            return true;
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
            return false;
        }
    }
}
