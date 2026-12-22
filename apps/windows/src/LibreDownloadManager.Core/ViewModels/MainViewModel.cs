using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public enum Filter
{
    All,
    Active,
    Finished,
}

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

/// <summary>The list of downloads and the state of the engine. Used on the UI thread only.</summary>
public sealed class MainViewModel(IEngine engine, IShell shell) : Observable
{
    /// <summary>Progress of all downloads is drawn together, at the rate the engine reports it.</summary>
    private static readonly TimeSpan ProgressInterval = TimeSpan.FromMilliseconds(250);
    private static readonly TimeSpan SpinnerDelay = TimeSpan.FromMilliseconds(500);

    private enum Connection
    {
        /// <summary>No answer yet, and none refused either.</summary>
        Starting,
        Connected,
        Lost,
    }

    /// <summary>Newest first.</summary>
    private readonly List<DownloadViewModel> downloads = [];
    private readonly Dictionary<ulong, DownloadViewModel> byId = [];
    /// <summary>Newest progress per download that is not drawn yet.</summary>
    private readonly Dictionary<ulong, DownloadInfo> progress = [];
    private bool progressScheduled;
    private bool isVisible = true;

    private Connection connection;
    private bool slowStart;
    private AddViewModel? add;
    /// <summary>Links to offer once the settings are known.</summary>
    private IReadOnlyList<string>? waitingLinks;
    private ulong? toReveal;

    private Filter filter;
    private string search = "";
    private Settings? settings;
    private MainContent content;
    private string lostTitle = "";
    private string lostText = "";
    private string lostAction = "";
    private bool isLostWithDownloads;
    private bool canAdd;
    private bool hasDownloads;
    private bool canPauseAll;
    private bool canResumeAll;
    private bool canClearFinished;

    /// <summary>What passes the filter and the search, newest first.</summary>
    public ObservableCollection<DownloadViewModel> Visible { get; } = [];

    /// <summary>A download that was just added is on top of the list.</summary>
    public event Action? RevealFirst;

    public Filter Filter
    {
        get => filter;
        set
        {
            if (Set(ref filter, value))
            {
                Refilter();
            }
        }
    }

    public string Search
    {
        get => search;
        set
        {
            if (Set(ref search, value))
            {
                Refilter();
            }
        }
    }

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
    public bool IsLostWithDownloads { get => isLostWithDownloads; private set => Set(ref isLostWithDownloads, value); }

    public string NoMatchTitle => (Search.Trim(), Filter) switch
    {
        ({ Length: > 0 }, _) => "No results found",
        (_, Filter.Active) => "No active downloads",
        _ => "No finished downloads",
    };
    public string NoMatchText => Search.Trim().Length > 0 ? "Try a different search" : "";

    public bool CanAdd { get => canAdd; private set => Set(ref canAdd, value); }
    public bool HasDownloads { get => hasDownloads; private set => Set(ref hasDownloads, value); }
    public bool CanPauseAll { get => canPauseAll; private set => Set(ref canPauseAll, value); }
    public bool CanResumeAll { get => canResumeAll; private set => Set(ref canResumeAll, value); }
    public bool CanClearFinished { get => canClearFinished; private set => Set(ref canClearFinished, value); }

    /// <summary>While nobody sees the window, progress is collected but not drawn.</summary>
    public bool IsVisible
    {
        get => isVisible;
        set
        {
            isVisible = value;
            DrawProgress();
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
                progress.Clear();
                connection = Connection.Connected;
                ReplaceAll(snapshot.Downloads);
                Settings = snapshot.Settings;
                Refilter();
                if (waitingLinks is { } links)
                {
                    waitingLinks = null;
                    _ = OpenAddDialogAsync(links);
                }
                break;
            case EngineMessage.Updated(var info) when byId.TryGetValue(info.Id, out var known) && known.IsMereProgress(info):
                progress[info.Id] = info;
                _ = DrawProgressSoonAsync();
                break;
            case EngineMessage.Updated(var info):
                Upsert(info);
                break;
            case EngineMessage.Added(var info):
                Upsert(info);
                break;
            case EngineMessage.Removed(var id):
                progress.Remove(id);
                if (byId.Remove(id, out var removed))
                {
                    downloads.Remove(removed);
                    Visible.Remove(removed);
                    Refresh();
                }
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
        if (!IsVisible)
        {
            return;
        }
        foreach (var (id, info) in progress)
        {
            byId[id].Update(info);
        }
        progress.Clear();
    }

    // The list

    private void Upsert(DownloadInfo info)
    {
        progress.Remove(info.Id);
        if (byId.TryGetValue(info.Id, out var known))
        {
            known.Update(info);
        }
        else
        {
            var download = new DownloadViewModel(info);
            byId.Add(info.Id, download);
            var position = downloads.FindIndex(other => other.Id < info.Id);
            downloads.Insert(position < 0 ? downloads.Count : position, download);
        }
        Refilter();
        RevealAdded();
    }

    /// <summary>
    /// Entries that stay keep their object, so that the list keeps its rows, focus and scroll position.
    /// </summary>
    private void ReplaceAll(IReadOnlyList<DownloadInfo> snapshot)
    {
        downloads.Clear();
        foreach (var info in snapshot.OrderByDescending(info => info.Id))
        {
            if (byId.TryGetValue(info.Id, out var known))
            {
                known.Update(info);
            }
            else
            {
                known = new DownloadViewModel(info);
            }
            downloads.Add(known);
        }
        byId.Clear();
        foreach (var download in downloads)
        {
            byId.Add(download.Id, download);
        }
        for (var position = Visible.Count - 1; position >= 0; position--)
        {
            if (!byId.ContainsKey(Visible[position].Id))
            {
                Visible.RemoveAt(position);
            }
        }
    }

    private void Refilter()
    {
        var wanted = Search.Trim();
        var position = 0;
        // Both lists have the same order, so one pass finds every difference.
        foreach (var download in downloads)
        {
            var isShown = position < Visible.Count && Visible[position] == download;
            if (Accepts(download))
            {
                if (!isShown)
                {
                    Visible.Insert(position, download);
                }
                position++;
            }
            else if (isShown)
            {
                Visible.RemoveAt(position);
            }
        }
        Refresh();

        bool Accepts(DownloadViewModel download) =>
            Filter switch
            {
                Filter.Active => !download.Info.State.IsFinished,
                Filter.Finished => download.Info.State.IsFinished,
                _ => true,
            }
            && download.Filename.Contains(wanted, StringComparison.OrdinalIgnoreCase);
    }

    private void Refresh()
    {
        var isEmpty = downloads.Count == 0;
        Content = connection switch
        {
            Connection.Starting => slowStart ? MainContent.Starting : MainContent.Blank,
            Connection.Lost when isEmpty => MainContent.Failed,
            _ when isEmpty => MainContent.Empty,
            _ when Visible.Count == 0 => MainContent.NoMatch,
            _ => MainContent.List,
        };
        Notify(nameof(NoMatchTitle));
        Notify(nameof(NoMatchText));
        IsLostWithDownloads = connection == Connection.Lost && !isEmpty;
        HasDownloads = !isEmpty;
        CanAdd = connection == Connection.Connected;
        CanPauseAll = downloads.Exists(download => download.Info.State.CanPause);
        CanResumeAll = downloads.Exists(download => download.Info.State == DownloadState.Paused);
        CanClearFinished = downloads.Exists(download => download.Info.State.IsFinished);
        if (isEmpty)
        {
            Search = "";
            Filter = Filter.All;
        }
    }

    /// <summary>
    /// Brings a download that was just added on screen. Its event comes over another connection than
    /// the answer to the request, so it may not be in the list yet.
    /// </summary>
    private void Reveal(ulong id)
    {
        Search = "";
        if (Filter == Filter.Finished)
        {
            Filter = Filter.All;
        }
        toReveal = id;
        RevealAdded();
    }

    private void RevealAdded()
    {
        if (toReveal is { } id && byId.ContainsKey(id))
        {
            toReveal = null;
            RevealFirst?.Invoke();
        }
    }

    // Commands

    /// <summary>Offers the links in some text, or says why there is nothing to offer.</summary>
    public void Offer(string text, string otherwise)
    {
        if (Links.Find(text) is { Count: > 0 } links)
        {
            _ = OpenAddDialogAsync(links);
        }
        else
        {
            shell.ShowMessage(otherwise, isError: false);
        }
    }

    public async Task OpenAddDialogAsync(IReadOnlyList<string> links)
    {
        if (add is not null)
        {
            add.AddLinks(links);
            return;
        }
        if (connection != Connection.Connected || Settings is null)
        {
            waitingLinks = links;
            return;
        }
        var dialog = add = new AddViewModel(engine, Settings);
        dialog.AddLinks(links);
        try
        {
            await shell.ShowAddDialogAsync(dialog);
        }
        finally
        {
            add = null;
        }

        // The user may have closed the dialog while a slow server was still being asked.
        if (await dialog.CloseAsync() is { } failure)
        {
            shell.ShowMessage(failure);
        }
        if (dialog.Added is { } id)
        {
            Reveal(id);
        }
    }

    public Task PauseAllAsync() => SendAsync(Methods.PauseAll, new Empty());

    public Task ResumeAllAsync() => SendAsync(Methods.ResumeAll, new Empty());

    public async Task ClearFinishedAsync()
    {
        if (!downloads.Exists(download => download.Info.HasPartialData)
            || await shell.ConfirmAsync(new Question(
                "Clear failed downloads too?",
                "Some failed downloads could still be continued. The parts downloaded so far will be deleted.",
                "Clear")))
        {
            await SendAsync(Methods.ClearFinished, new Empty());
        }
    }

    public async Task QuitAndStopAsync()
    {
        try
        {
            await engine.ShutDownAsync();
        }
        catch (EngineException error)
        {
            shell.ShowMessage(error.Message);
            return;
        }
        shell.Close();
    }

    public async Task RunAsync(DownloadViewModel download, DownloadCommand command)
    {
        // The state may have changed since the menu was opened.
        if (!download.Allows(command))
        {
            return;
        }
        var info = download.Info;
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
            case DownloadCommand.CopyLink:
                shell.CopyText(info.Url);
                shell.ShowMessage("Link copied", isError: false);
                break;
            case DownloadCommand.Cancel:
                if (info.Downloaded == 0 || await shell.ConfirmAsync(new Question(
                    "Cancel download?",
                    $"The part of “{info.Filename}” downloaded so far will be deleted.",
                    "Cancel download")))
                {
                    await SendAsync(Methods.Cancel, new IdParams(info.Id));
                }
                break;
            case DownloadCommand.Remove:
                if ((info.State.IsFinished && !info.HasPartialData) || await shell.ConfirmAsync(new Question(
                    "Remove download?",
                    $"“{info.Filename}” is not finished. The part downloaded so far will be deleted.",
                    "Remove")))
                {
                    await SendAsync(Methods.Remove, new RemoveParams(info.Id, DeleteFile: false));
                }
                break;
            case DownloadCommand.DeleteFile:
                if (await shell.ConfirmAsync(new Question(
                    "Delete file?",
                    $"“{info.Filename}” will be permanently deleted from “{info.Directory}”.",
                    "Delete")))
                {
                    await SendAsync(Methods.Remove, new RemoveParams(info.Id, DeleteFile: true));
                }
                break;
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
            shell.ShowMessage($"“{info.Filename}” has been moved or deleted");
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
            shell.OpenFolder(info.Directory);
        }
    }

    /// <summary>In the background, because a network drive can take its time.</summary>
    private static Task<bool> ExistsAsync(string path) => Task.Run(() => File.Exists(path));

    private async Task SendAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        try
        {
            await engine.CallAsync(method, parameters);
        }
        catch (EngineException error)
        {
            shell.ShowMessage(error.Message);
        }
    }
}
