using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public enum DownloadCommand
{
    Open,
    ShowInExplorer,
    Pause,
    Resume,
    LimitSpeed,
    CopyLink,
    Cancel,
    Remove,
    DeleteFile,
}

public sealed record MenuEntry(DownloadCommand Command, string Label);

/// <summary>One row of the list. Raises a change only for what looks different.</summary>
public sealed class DownloadViewModel(DownloadInfo info) : Observable
{
    /// <summary>Longer endings are part of the name, as in "Dr. Strangelove".</summary>
    private const int LongestExtension = 12;

    public ulong Id => Info.Id;
    public DownloadInfo Info { get; private set; } = info;

    public string Filename => Info.Filename;
    /// <summary>Shortened when space is scarce, while <see cref="NameEnd"/> stays readable.</summary>
    public string NameStart => Filename[..^NameEnd.Length];
    public string NameEnd =>
        Path.GetExtension(Filename) is { Length: <= LongestExtension } end && end.Length < Filename.Length ? end : "";
    public FileKind Kind => FileKinds.Of(Filename);

    public string Status => Info.Text.Status;
    public string Summary => Info.Text.Summary;
    public bool HasFailed => Info.State == DownloadState.Failed;

    /// <summary>Without a known length there is no bar: the size and speed below it say more.</summary>
    public bool ShowsProgress => !Info.State.IsFinished && Info.Fraction is not null;
    public double Progress => ShowsProgress ? Info.Fraction!.Value * 100 : 0;
    public bool IsPaused => Info.State == DownloadState.Paused;

    /// <summary>What the button that is always in reach does.</summary>
    public DownloadCommand MainCommand => Info.State switch
    {
        DownloadState.Completed => DownloadCommand.ShowInExplorer,
        { CanResume: true } => DownloadCommand.Resume,
        _ => DownloadCommand.Pause,
    };

    public string MainLabel => Info.State switch
    {
        DownloadState.Completed => "Show in Explorer",
        DownloadState.Paused => "Resume",
        DownloadState.Failed => "Retry",
        DownloadState.Cancelled => "Download again",
        _ => "Pause",
    };

    /// <summary>What a double click or Enter does.</summary>
    public DownloadCommand DefaultCommand =>
        Info.State == DownloadState.Completed ? DownloadCommand.Open : MainCommand;

    public bool Allows(DownloadCommand command) => command switch
    {
        DownloadCommand.Open or DownloadCommand.ShowInExplorer or DownloadCommand.DeleteFile =>
            Info.State == DownloadState.Completed,
        DownloadCommand.Pause => Info.State.CanPause,
        DownloadCommand.Resume => Info.State.CanResume,
        DownloadCommand.LimitSpeed => !Info.State.IsFinished,
        DownloadCommand.Cancel => Info.State.CanCancel,
        _ => true,
    };

    /// <summary>The menu, in groups to be separated by lines.</summary>
    public IReadOnlyList<IReadOnlyList<MenuEntry>> Menu =>
    [
        Allowed(
            new(DownloadCommand.Open, "Open"),
            new(DownloadCommand.ShowInExplorer, "Show in Explorer"),
            new(DownloadCommand.Pause, "Pause"),
            new(DownloadCommand.Resume, MainLabel),
            new(DownloadCommand.LimitSpeed, "Limit speed…")),
        Allowed(new MenuEntry(DownloadCommand.CopyLink, "Copy link")),
        Allowed(
            new(DownloadCommand.Cancel, "Cancel"),
            new(DownloadCommand.Remove, "Remove from list"),
            new(DownloadCommand.DeleteFile, "Delete file…")),
    ];

    /// <summary>
    /// Whether the update differs in nothing that moves the download between filters or changes what
    /// can be done with it.
    /// </summary>
    public bool IsMereProgress(DownloadInfo update) =>
        update.State == Info.State && update.Filename == Info.Filename;

    public void Update(DownloadInfo update)
    {
        var old = (Filename, Summary, Status, ShowsProgress, Progress, Info.State);
        Info = update;
        if (old.Filename != Filename)
        {
            Notify(nameof(NameStart));
            Notify(nameof(NameEnd));
            Notify(nameof(Kind));
            Notify(nameof(Filename));
        }
        if (old.Summary != Summary)
        {
            Notify(nameof(Summary));
        }
        if (old.Status != Status)
        {
            Notify(nameof(Status));
        }
        if (old.ShowsProgress != ShowsProgress)
        {
            Notify(nameof(ShowsProgress));
        }
        if (old.Progress != Progress)
        {
            Notify(nameof(Progress));
        }
        if (old.State != Info.State)
        {
            Notify(nameof(HasFailed));
            Notify(nameof(IsPaused));
            Notify(nameof(MainCommand));
            Notify(nameof(MainLabel));
        }
    }

    /// <summary>What a screen reader calls the row if nothing else names it.</summary>
    public override string ToString() => Filename;

    private MenuEntry[] Allowed(params ReadOnlySpan<MenuEntry> entries)
    {
        var allowed = new List<MenuEntry>();
        foreach (var entry in entries)
        {
            if (Allows(entry.Command))
            {
                allowed.Add(entry);
            }
        }
        return [.. allowed];
    }
}
