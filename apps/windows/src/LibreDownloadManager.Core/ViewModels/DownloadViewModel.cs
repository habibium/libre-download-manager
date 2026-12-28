using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>One row of the list. Raises a change only for what looks different.</summary>
public sealed class DownloadViewModel(DownloadInfo info) : Observable
{
    /// <summary>Longer endings are part of the name, as in "Dr. Strangelove".</summary>
    private const int LongestExtension = 12;

    /// <summary>Those that the engine can unpack. The category also holds others, such as RAR and disk images.</summary>
    private static readonly HashSet<string> Archives = new(StringComparer.OrdinalIgnoreCase)
    {
        ".zip", ".7z", ".tar", ".gz", ".tgz", ".bz2", ".tbz", ".tbz2", ".xz", ".txz", ".zst", ".tzst",
    };

    private bool isClosed;

    public ulong Id => Info.Id;
    public DownloadInfo Info { get; private set; } = info;

    public string Filename => Info.Filename;
    /// <summary>Shortened when space is scarce, while <see cref="NameEnd"/> stays readable.</summary>
    public string NameStart => Filename[..^NameEnd.Length];
    public string NameEnd =>
        Path.GetExtension(Filename) is { Length: <= LongestExtension } end && end.Length < Filename.Length ? end : "";

    /// <summary>A torrent with several files. The engine does not say so, but its name has no ending then.</summary>
    public bool IsFolder => Info.Kind == DownloadKind.Torrent && NameEnd.Length == 0;

    /// <summary>For the symbol of the file type. A video has no ending until the site has answered.</summary>
    public string IconName => Info.Kind == DownloadKind.Media && NameEnd.Length == 0 ? "video.mp4" : Filename;

    private bool IsArchive => Archives.Contains(Path.GetExtension(Filename));

    public string Status => AwaitsLink ? "Waits for a new link" : Info.Text.Status;
    public string Summary => Format.Unbroken(
        AwaitsLink ? "Click the download in the browser"
        : Info is { IsPage: true, State: DownloadState.Completed } ? $"{Info.Text.Summary} · A web page, not a file"
        : Info.Text.Summary);
    public bool AwaitsLink => HasFailed && Info.AwaitsLink;
    /// <summary>In the colour of errors.</summary>
    public bool ShowsFailure => HasFailed && !AwaitsLink;
    /// <summary>Others have a grey bar.</summary>
    public bool IsActive => Info.State.IsActive;
    public bool HasFailed => Info.State == DownloadState.Failed;
    public bool IsPaused => Info.State == DownloadState.Paused;
    public bool IsVerified => Info.Verified;
    public bool IsHigh => Info.Priority == Priority.High;
    public bool IsLow => Info.Priority == Priority.Low;

    /// <summary>Without a known length there is no bar: the size and speed below it say more.</summary>
    public bool ShowsProgress => !Info.State.HasFile && Info.State != DownloadState.Cancelled
        && Info.Fraction is not null && !(HasFailed && Info.Downloaded == 0);
    public double Progress => ShowsProgress ? Info.Fraction!.Value * 100 : 0;
    public string Percent => ShowsProgress ? Format.Percent(Info.Fraction!.Value) : "";

    /// <summary>What a screen reader adds to the name.</summary>
    public string Spoken => string.Join(", ", new[]
    {
        Status, Percent, IsHigh ? "high priority" : IsLow ? "low priority" : "", IsVerified ? "verified" : "",
    }.Where(part => part.Length > 0));

    /// <summary>Null unless the download has failed.</summary>
    public Advice? Advice => !HasFailed ? null : Info.NeedsNewLink ? Advice.NewLink : Advice.On(Info.Error ?? "");

    /// <summary>What the button that is always in reach does.</summary>
    public DownloadCommand MainCommand => Info.State switch
    {
        DownloadState.Failed => Advice!.Remedies.First(Allows),
        DownloadState.Completed => Info.IsPage ? DownloadCommand.LookForVideo : DownloadCommand.ShowInExplorer,
        DownloadState.Queued when IsHeld => DownloadCommand.StartNow,
        { CanResume: true } => DownloadCommand.Resume,
        _ => DownloadCommand.Pause,
    };

    public string MainLabel => LabelOf(MainCommand);

    /// <summary>What a double click or Enter does.</summary>
    public DownloadCommand DefaultCommand => Info.State.HasFile ? DownloadCommand.Open : MainCommand;

    public bool Allows(DownloadCommand command) => command switch
    {
        DownloadCommand.Open or DownloadCommand.ShowInExplorer or DownloadCommand.DeleteFile => Info.State.HasFile,
        DownloadCommand.Pause => Info.State.CanPause,
        DownloadCommand.Resume => Info.State.CanResume,
        DownloadCommand.LimitSpeed => !Info.State.HasFile && !Info.State.IsFinished,
        // What it would stop leaves a file that is complete or can go on, and so does the button for that.
        DownloadCommand.Cancel => Info.State.CanCancel && !IsHandlingFile,
        DownloadCommand.StartOver => HasFailed,
        DownloadCommand.ChooseFolder => HasFailed && Info.Kind != DownloadKind.Media,
        DownloadCommand.OpenPage => Links.IsWebLink(Page),
        DownloadCommand.CopyLink => Info.Url.Length > 0,
        DownloadCommand.GetNewLink => HasFailed && Info.NeedsNewLink && Links.IsWebLink(Info.Page ?? ""),
        DownloadCommand.EnterNewLink => HasFailed && Info.Kind == DownloadKind.Http,
        DownloadCommand.StopWaiting => AwaitsLink,
        DownloadCommand.StartNow => Info.State == DownloadState.Queued && IsHeld,
        DownloadCommand.EnterLogin => HasFailed && Info.Kind == DownloadKind.Http,
        // A running one goes back into the queue. When everything is there, nothing is left to wait for.
        DownloadCommand.ChangeTime => Info.State is DownloadState.Queued or DownloadState.Paused or DownloadState.Connecting
            or DownloadState.Downloading or DownloadState.Retrying,
        DownloadCommand.MoveToTop or DownloadCommand.MoveUp or DownloadCommand.MoveDown or DownloadCommand.MoveToEnd =>
            Info is { State: DownloadState.Queued, StartAt: null },
        // yt-dlp still writes into a folder of its own.
        DownloadCommand.Rename or DownloadCommand.MoveToFolder => Info.Kind != DownloadKind.Media || Info.State.HasFile,
        DownloadCommand.Unpack => Info is { State: DownloadState.Completed, Unpacked: null } && IsArchive,
        DownloadCommand.OpenUnpacked => Info.Unpacked is not null,
        DownloadCommand.LookForVideo => Info is { State: DownloadState.Completed, IsPage: true } && Links.IsWebLink(Info.Url),
        _ => true,
    };

    public string LabelOf(DownloadCommand command) => command switch
    {
        DownloadCommand.Open => "Open",
        DownloadCommand.ShowInExplorer => "Show in Explorer",
        DownloadCommand.Pause => Info.State == DownloadState.Seeding ? "Stop seeding"
            : IsRecording ? "Stop recording"
            : IsHandlingFile ? "Stop" : "Pause",
        DownloadCommand.Resume => Info.State switch
        {
            DownloadState.Failed => "Retry",
            DownloadState.Cancelled => "Download again",
            _ => "Resume",
        },
        DownloadCommand.LimitSpeed => "Limit speed…",
        DownloadCommand.CopyLink => Links.IsMagnet(Info.Url) ? "Copy magnet link" : "Copy link",
        DownloadCommand.Cancel => "Cancel",
        DownloadCommand.Remove => "Remove from list",
        DownloadCommand.DeleteFile => "Move file to Recycle Bin",
        DownloadCommand.StartOver => "Start over",
        DownloadCommand.ChooseFolder => "Choose another folder…",
        DownloadCommand.FreeSpace => "Free up space",
        DownloadCommand.OpenPage => "Open in browser",
        DownloadCommand.GetNewLink => AwaitsLink ? "Open page again" : "Get new link",
        DownloadCommand.EnterNewLink => "Enter new link…",
        DownloadCommand.StopWaiting => "Stop waiting for a link",
        DownloadCommand.ShowVideoPrograms => "Programs for videos",
        DownloadCommand.EnterLogin => "Enter login…",
        DownloadCommand.ShowProxySettings => "Proxy settings",
        DownloadCommand.StartNow => "Start now",
        DownloadCommand.ChangeTime => Info.StartAt is null ? "Start later…" : "Change time…",
        DownloadCommand.MoveToTop => "To the top",
        DownloadCommand.MoveUp => "Move up",
        DownloadCommand.MoveDown => "Move down",
        DownloadCommand.MoveToEnd => "To the end",
        DownloadCommand.Rename => "Rename…",
        DownloadCommand.MoveToFolder => "Move to folder…",
        DownloadCommand.Unpack => "Unpack",
        DownloadCommand.OpenUnpacked => "Open unpacked folder",
        DownloadCommand.LookForVideo => "Look for a video",
        _ => "",
    };

    /// <summary>Outside of the hours for downloads, only those start that somebody wants at once.</summary>
    internal bool IsClosed
    {
        set
        {
            if (value != isClosed)
            {
                isClosed = value;
                Notify(nameof(MainCommand));
                Notify(nameof(MainLabel));
            }
        }
    }

    /// <summary>It has a time to start, or the hours for downloads have not begun.</summary>
    private bool IsHeld => Info.StartAt is not null || isClosed;

    /// <summary>A live stream, which has no length. What is there when it stops becomes the file.</summary>
    private bool IsRecording => Info is { Kind: DownloadKind.Media, State: DownloadState.Downloading, Total: null };

    /// <summary>The file is being unpacked or copied to another drive.</summary>
    private bool IsHandlingFile => Info.State == DownloadState.Processing && Info.Kind != DownloadKind.Media;

    /// <summary>
    /// Whether the update differs in nothing that moves the download between filters or changes what
    /// can be done with it.
    /// </summary>
    public bool IsMereProgress(DownloadInfo update) => Rank(update) == Rank(Info);

    private static (DownloadState, string, string, Priority, string?, long?, string?) Rank(DownloadInfo info) => (
        info.State, info.Filename, info.Directory, info.Priority, info.Category, info.StartAt,
        $"{info.NeedsNewLink} {info.AwaitsLink} {info.IsPage} {info.Unpacked}");

    public void Update(DownloadInfo update)
    {
        var old = (
            Filename, Summary, Spoken, ShowsProgress, Progress, Percent, Info.State, IsVerified, Info.Priority, MainLabel, ShowsFailure);
        Info = update;
        Notify(old.Filename != Filename, nameof(Filename), nameof(NameStart), nameof(NameEnd), nameof(IconName));
        Notify(old.Summary != Summary, nameof(Summary));
        Notify(old.Spoken != Spoken, nameof(Spoken));
        Notify(old.ShowsProgress != ShowsProgress, nameof(ShowsProgress));
        Notify(old.Progress != Progress, nameof(Progress));
        Notify(old.Percent != Percent, nameof(Percent));
        Notify(old.IsVerified != IsVerified, nameof(IsVerified));
        Notify(old.Priority != Info.Priority, nameof(IsHigh), nameof(IsLow));
        Notify(old.State != Info.State, nameof(HasFailed), nameof(IsActive), nameof(IsPaused));
        Notify(old.ShowsFailure != ShowsFailure, nameof(ShowsFailure));
        Notify(old.State != Info.State || old.MainLabel != MainLabel, nameof(MainCommand), nameof(MainLabel));
        // For whoever shows more than a row.
        Notify(nameof(Info));
    }

    /// <summary>Where a person would look for the file or a new link.</summary>
    internal string Page => Info.Page is { Length: > 0 } page ? page : Info.Url;

    /// <summary>What a screen reader calls the row if nothing else names it.</summary>
    public override string ToString() => Filename;

    private void Notify(bool isDifferent, params ReadOnlySpan<string> names)
    {
        if (isDifferent)
        {
            foreach (var name in names)
            {
                Notify(name);
            }
        }
    }
}
