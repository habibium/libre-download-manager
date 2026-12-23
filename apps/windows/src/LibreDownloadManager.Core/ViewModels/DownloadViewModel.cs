using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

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

    /// <summary>A torrent with several files. The engine does not say so, but its name has no ending then.</summary>
    public bool IsFolder => Info.Kind == DownloadKind.Torrent && NameEnd.Length == 0;

    public string Status => Info.Text.Status;
    public string Summary => Format.Unbroken(Info.Text.Summary);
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
    public Advice? Advice => HasFailed ? Advice.On(Info.Error ?? "") : null;

    /// <summary>What the button that is always in reach does.</summary>
    public DownloadCommand MainCommand => Info.State switch
    {
        DownloadState.Failed => Advice!.Remedies.First(Allows),
        DownloadState.Completed => DownloadCommand.ShowInExplorer,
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
        DownloadCommand.Cancel => Info.State.CanCancel,
        DownloadCommand.StartOver => HasFailed,
        // The engine answers with the torrent that is there already, whatever the folder.
        DownloadCommand.ChooseFolder => HasFailed && Info.Kind == DownloadKind.Http,
        DownloadCommand.OpenPage => Links.IsWebLink(Info.Url),
        DownloadCommand.CopyLink => Info.Url.Length > 0,
        _ => true,
    };

    public string LabelOf(DownloadCommand command) => command switch
    {
        DownloadCommand.Open => "Open",
        DownloadCommand.ShowInExplorer => "Show in Explorer",
        DownloadCommand.Pause => Info.State == DownloadState.Seeding ? "Stop seeding" : "Pause",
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
        _ => "",
    };

    /// <summary>
    /// Whether the update differs in nothing that moves the download between filters or changes what
    /// can be done with it.
    /// </summary>
    public bool IsMereProgress(DownloadInfo update) =>
        update.State == Info.State && update.Filename == Info.Filename && update.Priority == Info.Priority;

    public void Update(DownloadInfo update)
    {
        var old = (Filename, Summary, Spoken, ShowsProgress, Progress, Percent, Info.State, IsVerified, Info.Priority);
        Info = update;
        Notify(old.Filename != Filename, nameof(Filename), nameof(NameStart), nameof(NameEnd));
        Notify(old.Summary != Summary, nameof(Summary));
        Notify(old.Spoken != Spoken, nameof(Spoken));
        Notify(old.ShowsProgress != ShowsProgress, nameof(ShowsProgress));
        Notify(old.Progress != Progress, nameof(Progress));
        Notify(old.Percent != Percent, nameof(Percent));
        Notify(old.IsVerified != IsVerified, nameof(IsVerified));
        Notify(old.Priority != Info.Priority, nameof(IsHigh), nameof(IsLow));
        Notify(
            old.State != Info.State, nameof(HasFailed), nameof(IsActive), nameof(IsPaused), nameof(MainCommand), nameof(MainLabel));
        // For whoever shows more than a row.
        Notify(nameof(Info));
    }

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
