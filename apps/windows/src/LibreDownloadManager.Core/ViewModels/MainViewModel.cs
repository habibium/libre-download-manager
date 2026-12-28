using System.Security.Cryptography;
using System.Text;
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
    /// <summary>In letters. A longer text is hardly a link that somebody wants to load.</summary>
    private const int LongestClipboard = 20_000;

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
    /// <summary>The form that is open, if any.</summary>
    private AddingViewModel? form;
    /// <summary>What to offer once the settings are known.</summary>
    private Offer? waitingOffer;
    private ulong? toReveal;

    private IReadOnlyList<DownloadViewModel> chosen = [];
    private Settings? settings;
    private EngineStatus status = new();
    private Offer? clipboard;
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
        Plans = new PlansViewModel(engine, shell);
        Details = new DetailsViewModel(engine, shell);
        Statistics = new StatisticsViewModel(engine, () => List.Infos);
        List.Changed += Refresh;
    }

    public DownloadList List { get; } = new();
    public TotalViewModel Total { get; } = new();
    public PlansViewModel Plans { get; }
    public DetailsViewModel Details { get; }
    public StatisticsViewModel Statistics { get; }

    /// <summary>A download that was just added is on top of the list.</summary>
    public event Action<DownloadViewModel>? Reveal;

    public Settings? Settings
    {
        get => settings;
        private set
        {
            if (value is null || !Set(ref settings, value))
            {
                return;
            }
            List.Know(value.Categories);
            Plans.Follow(status, value);
        }
    }

    private void Take(EngineStatus changed)
    {
        status = changed;
        List.IsClosed = changed.WaitsUntil is not null;
        Plans.Follow(changed, settings ?? new Settings());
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

    private (string Title, string Text) NoMatch => (List.Search.Trim(), List.Category, List.Filter) switch
    {
        ({ Length: > 0 }, _, _) => ("No results found", "Try a different search or show all downloads"),
        (_, not null, _) => ($"No {List.CategoryLabel.ToLowerInvariant()} here", "Choose all types to see the other downloads"),
        (_, _, Filter.Active) => ("Nothing is running", "Add a link, or resume a paused download"),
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
                Take(snapshot.Status);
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
            case EngineMessage.StatusChanged(var changed):
                Take(changed);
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
        Plans.Follow(List.Infos);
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
        if (form is null && adding == 0 && !ownDownloads.Contains(added.Id))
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
        TakeClipboardOffer();
        if (form is AddViewModel open)
        {
            await open.TakeAsync(offer);
            return;
        }
        if (connection != Connection.Connected || Settings is null || form is not null)
        {
            waitingOffer = offer.IsEmpty ? waitingOffer : waitingOffer?.And(offer) ?? offer;
            return;
        }
        var dialog = new AddViewModel(engine, shell, Settings, driveOf);
        await FillAsync(dialog, async () =>
        {
            await dialog.TakeAsync(offer);
            await shell.ShowAddDialogAsync(dialog);
        });
    }

    public async Task OpenPageLinksAsync()
    {
        if (connection == Connection.Connected && Settings is not null && form is null)
        {
            var dialog = new PageLinksViewModel(engine, shell, Settings);
            await FillAsync(dialog, () => shell.ShowPageLinksAsync(dialog));
        }
    }

    private async Task FillAsync(AddingViewModel dialog, Func<Task> showAsync)
    {
        form = dialog;
        try
        {
            await showAsync();
        }
        finally
        {
            form = null;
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
        if (waitingOffer is { } offer)
        {
            waitingOffer = null;
            await OpenAddDialogAsync(offer);
        }
    }

    // Clipboard

    /// <summary>"Link in the clipboard: debian.iso", or empty.</summary>
    public string ClipboardNote { get; private set; } = "";
    public bool HasClipboardOffer => clipboard is not null;

    /// <summary>
    /// Offers what somebody has copied elsewhere, once. Called with the text of the clipboard when the
    /// window gets the focus.
    /// </summary>
    public async Task OfferClipboardAsync(string text)
    {
        if (!memory.Memories.OffersClipboard || !CanAdd || form is not null || text.Length is 0 or > LongestClipboard
            || Links.OnlyLinks(text) is not { Count: > 0 } lines || !IgnoreClipboard(text))
        {
            return;
        }
        Link[] found;
        try
        {
            found = await engine.QueryAsync(Methods.ReadLinks, new TextParams(string.Join('\n', lines)));
        }
        catch (EngineException)
        {
            return;
        }
        var known = List.Infos.Select(info => info.Url).ToHashSet();
        var wanted = found.Where(link => link.Kind != LinkKind.Page && !known.Contains(link.Url)).ToList();
        // Something may have been opened while the engine was thinking.
        if (wanted.Count == 0 || form is not null)
        {
            return;
        }
        ShowClipboard(new Offer(lines, []), wanted is [var link]
            ? $"Link in the clipboard: {link.Filename ?? Links.NameOf(link.Url)}"
            : $"{wanted.Count:N0} links in the clipboard");
    }

    /// <summary>For what the app has copied itself. Returns whether the text is another one than before.</summary>
    public bool IgnoreClipboard(string text)
    {
        var hash = Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(text.Trim())));
        var isNew = hash != memory.Memories.ClipboardHash;
        memory.Change(memories => memories with { ClipboardHash = hash });
        return isNew;
    }

    /// <summary>The user takes the offer, or does not want it.</summary>
    public Offer? TakeClipboardOffer()
    {
        var taken = clipboard;
        ShowClipboard(null, "");
        return taken;
    }

    private void ShowClipboard(Offer? offer, string note)
    {
        clipboard = offer;
        ClipboardNote = note;
        Notify(nameof(ClipboardNote));
        Notify(nameof(HasClipboardOffer));
    }

    /// <summary>Whether <see cref="OfferClipboardAsync"/> does anything.</summary>
    public bool OffersClipboard => memory.Memories.OffersClipboard;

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
        List.Category = null;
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
            case DownloadCommand.MoveToFolder when able.Count > 0:
                await MoveToFolderAsync([.. able.Select(download => download.Info)]);
                break;
            case DownloadCommand.MoveToTop or DownloadCommand.MoveUp or DownloadCommand.MoveDown or DownloadCommand.MoveToEnd:
                await MoveInQueueAsync([.. able.Select(download => download.Id)], command);
                break;
            default:
                foreach (var download in able)
                {
                    await RunAsync(download, command);
                }
                break;
        }
    }

    private async Task RunAsync(DownloadViewModel download, DownloadCommand command)
    {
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
            case DownloadCommand.Resume or DownloadCommand.StartNow:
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
                if (await MoveToFolderAsync([info]))
                {
                    await SendAsync(Methods.Resume, new IdParams(info.Id));
                }
                break;
            case DownloadCommand.FreeSpace:
                FreeSpace();
                break;
            case DownloadCommand.OpenPage:
                shell.OpenLink(download.Page);
                break;
            case DownloadCommand.GetNewLink:
                if (await SendAsync(Methods.AwaitLink, new AwaitLinkParams(info.Id, Awaits: true)))
                {
                    shell.OpenLink(info.Page!);
                }
                break;
            case DownloadCommand.StopWaiting:
                await SendAsync(Methods.AwaitLink, new AwaitLinkParams(info.Id, Awaits: false));
                break;
            case DownloadCommand.EnterNewLink:
                await EnterNewLinkAsync(info);
                break;
            case DownloadCommand.ShowVideoPrograms:
                shell.ShowVideoPrograms();
                break;
            case DownloadCommand.ShowProxySettings:
                shell.ShowProxySettings();
                break;
            case DownloadCommand.EnterLogin:
                await EnterLoginAsync(info);
                break;
            case DownloadCommand.ChangeTime:
                await ChangeTimeAsync(info);
                break;
            case DownloadCommand.Rename:
                await RenameAsync(download);
                break;
            case DownloadCommand.Unpack:
                await SendAsync(Methods.Unpack, new IdParams(info.Id));
                break;
            case DownloadCommand.OpenUnpacked:
                shell.OpenFile(info.Unpacked!);
                break;
            case DownloadCommand.LookForVideo:
                await OpenAddDialogAsync(new Offer([info.Url], []) { WantsVideo = true });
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

    /// <summary>Returns whether all of them are there now.</summary>
    private async Task<bool> MoveToFolderAsync(IReadOnlyList<DownloadInfo> infos)
    {
        if (await shell.PickFolderAsync(infos[0].Directory) is not { } folder)
        {
            return false;
        }
        var hasMoved = true;
        foreach (var info in infos.Where(info => info.Directory != folder))
        {
            hasMoved &= await RelocateAsync(new RelocateParams(info.Id, Directory: folder), info.Filename);
        }
        return hasMoved;
    }

    private async Task RenameAsync(DownloadViewModel download)
    {
        var name = await shell.AskTextAsync(new TextQuestion(
            "Rename", "Name", download.Filename, "Rename", text => text.Trim().Length == 0 ? "A file needs a name" : null)
        {
            SelectedLength = download.NameStart.Length,
        });
        if (name is not null && name.Trim() != download.Filename)
        {
            await RelocateAsync(new RelocateParams(download.Id, Filename: name.Trim()), name.Trim());
        }
    }

    /// <summary>To another drive, this takes as long as copying does. Returns whether it is there now.</summary>
    private async Task<bool> RelocateAsync(RelocateParams wanted, string name)
    {
        try
        {
            var now = await engine.AskAsync(Methods.Relocate, wanted, CancellationToken.None);
            // The engine adds an ending that was left out, which needs no words.
            if (now.Filename != name && !now.Filename.StartsWith($"{name}.", StringComparison.Ordinal))
            {
                shell.Show(new Notice($"The name was taken, so the file is called “{now.Filename}” now"));
            }
            return true;
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
            return false;
        }
    }

    private async Task EnterLoginAsync(DownloadInfo info)
    {
        var draft = new LoginDraft { Host = Links.SiteOf(info.Url) };
        if (await shell.EditLoginAsync(draft) && await SendAsync(Methods.SetLogin, draft.Value))
        {
            await SendAsync(Methods.Resume, new IdParams(info.Id));
        }
    }

    private async Task EnterNewLinkAsync(DownloadInfo info)
    {
        var link = await shell.AskTextAsync(new TextQuestion(
            "New link", $"Link for “{info.Filename}”", "", "Go on",
            text => Links.IsFileLink(text.Trim()) ? null : "This is not a link")
        {
            Placeholder = "https://",
            Hint = "The download goes on where it was if the link leads to the same file.",
            IsLink = true,
        });
        if (link is not null)
        {
            await SendAsync(Methods.Renew, new RenewParams(info.Id, link.Trim()), takesLong: true);
        }
    }

    private async Task ChangeTimeAsync(DownloadInfo info)
    {
        var moment = new MomentViewModel(info.StartAt);
        if (await shell.AskMomentAsync(info.Filename, moment))
        {
            await SendAsync(Methods.SetStartAt, new StartAtParams(info.Id, moment.IsOver ? null : moment.Value));
        }
    }

    /// <summary>The order in which they go keeps several of them in the order they have.</summary>
    private async Task MoveInQueueAsync(IReadOnlyList<ulong> ids, DownloadCommand command)
    {
        var (to, isBackwards) = command switch
        {
            DownloadCommand.MoveToTop => (QueueMove.First, true),
            DownloadCommand.MoveUp => (QueueMove.Earlier, false),
            DownloadCommand.MoveDown => (QueueMove.Later, true),
            _ => (QueueMove.Last, false),
        };
        foreach (var id in isBackwards ? ids.OrderDescending() : ids.Order())
        {
            await SendAsync(Methods.Move, new MoveParams(id, to));
        }
    }

    private async Task OpenAsync(DownloadInfo info)
    {
        if (await ExistsAsync(info.FilePath))
        {
            shell.OpenFile(info.FilePath);
        }
        else if (info.Unpacked is { } folder && await ExistsAsync(folder))
        {
            // The archive was deleted once everything in it was there.
            shell.OpenFile(folder);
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
        else if (info.Unpacked is { } folder && await ExistsAsync(folder))
        {
            shell.SelectInExplorer(folder);
        }
        else
        {
            shell.OpenFile(info.Directory);
        }
    }

    /// <summary>In the background, because a network drive can take its time. Torrents can be folders.</summary>
    private static Task<bool> ExistsAsync(string path) => Task.Run(() => Path.Exists(path));

    /// <param name="takesLong">Waits for a server, so it must not hold up other commands.</param>
    private async Task<bool> SendAsync<TParams, TResult>(
        Method<TParams, TResult> method, TParams parameters, bool takesLong = false)
    {
        try
        {
            await (takesLong ? engine.AskAsync(method, parameters, CancellationToken.None) : engine.CallAsync(method, parameters));
            return true;
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
            return false;
        }
    }
}
