using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Globalization;
using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public sealed record Remedy(DownloadCommand Command, string Label);

/// <summary>Everything about one download. Asks the engine only while it is visible.</summary>
public sealed class DetailsViewModel : Observable
{
    private const int FewPeers = 8;
    /// <summary>Turns a series of clicks into one change.</summary>
    private static readonly TimeSpan Settle = TimeSpan.FromMilliseconds(600);

    private readonly IEngine engine;
    private readonly IShell shell;
    private readonly Poll poll;
    private DownloadDetails? details;
    private int choices;
    private bool isOpen;
    private bool isVisible = true;
    private bool showsAllPeers;

    public DetailsViewModel(IEngine engine, IShell shell)
    {
        this.engine = engine;
        this.shell = shell;
        poll = new Poll(AskAsync);
        Files.ChoiceChanged += () => _ = SendChoiceAsync();
    }

    public DownloadViewModel? Download { get; private set; }
    public bool HasDownload => Download is not null;

    /// <summary>"Downloading · High priority · Verified"</summary>
    public string Headline => Download is null ? "" : string.Join(" · ", new[]
    {
        HasFailed && !Download.AwaitsLink ? "Failed" : Download.Status,
        Download.IsHigh ? "High priority" : Download.IsLow ? "Low priority" : "",
        Download.IsVerified ? "Verified" : "",
    }.Where(part => part.Length > 0));

    /// <summary>"1.2 GB of 4.7 GB · 26 %"</summary>
    public string Progress => Info is not { } info ? "" : info.Total is { } total && !info.State.HasFile
        ? Format.Unbroken($"{Format.Size(info.Downloaded)} of {Format.Size(total)} · {Format.Percent(info.Fraction ?? 0)}")
        : info.Downloaded > 0 ? Format.Size(info.Downloaded) : "";

    /// <summary>"2 min 10 s left"</summary>
    public string TimeLeft => Info?.Text.Eta ?? "";

    /// <summary>Whether the details are on screen, next to the list or in place of it.</summary>
    public bool IsOpen
    {
        get => isOpen;
        set
        {
            if (Set(ref isOpen, value))
            {
                UpdatePolling();
            }
        }
    }

    /// <summary>Whether anybody can see the place where they are shown.</summary>
    internal bool IsVisible
    {
        set
        {
            isVisible = value;
            UpdatePolling();
        }
    }

    // What helps after a failure

    public string Problem => HasFailed && Info!.Error is { } error ? Format.Sentence(error) : "It is not known why";
    public string Hint => Download?.AwaitsLink == true
        ? "Click the download on the page in the browser. It then goes on here."
        : Download?.Advice?.Hint ?? "";
    public bool HasFailed => Download?.HasFailed == true;
    public IReadOnlyList<Remedy> Remedies => Download?.Advice is { } advice
        ? [.. advice.Remedies.Where(Download.Allows).Select(command => new Remedy(command, Download.LabelOf(command)))]
        : [];

    // Speed

    public SpeedFigure? Speed { get; private set; }
    public bool ShowsSpeed => Speed is not null;
    public ObservableCollection<NumberRow> SpeedNumbers { get; } = [];

    // Parts

    public MapFigure? Parts { get; private set; }
    public bool ShowsParts => Parts is not null;
    public string PartsText { get; private set; } = "";
    public bool ShowsConnections => Parts?.Connections.Count > 0;

    // Sources

    public ObservableCollection<SourceRow> Sources { get; } = [];
    public bool ShowsSources => Sources.Count > 0;

    // Torrents

    public FilesViewModel Files { get; } = new(showsProgress: true);
    /// <summary>A magnet link only names a torrent. The list comes from others who have it.</summary>
    public bool IsLookingForFiles => Info is { Kind: DownloadKind.Torrent, State.IsActive: true }
        && details?.Torrent is { Files.Count: 0 };
    public ObservableCollection<PeerRow> Peers { get; } = [];
    public bool ShowsPeers => details?.Torrent is { } torrent && (torrent.Peers.Count > 0 || torrent.KnownPeers > 0);
    public string PeersText { get; private set; } = "";
    public bool HasMorePeers => details?.Torrent?.Peers.Count > FewPeers;
    public string PeersAction => showsAllPeers ? "Show fewer" : $"Show all {details?.Torrent?.Peers.Count}";

    // Facts

    public ObservableCollection<FactRow> Facts { get; } = [];

    private DownloadInfo? Info => Download?.Info;

    public void Show(DownloadViewModel? download)
    {
        if (download == Download)
        {
            return;
        }
        if (Download is not null)
        {
            Download.PropertyChanged -= Follow;
        }
        Download = download;
        details = null;
        showsAllPeers = false;
        Files.Show([]);
        if (download is not null)
        {
            download.PropertyChanged += Follow;
        }
        Notify(nameof(Download));
        Notify(nameof(HasDownload));
        Render();
        UpdatePolling();
        poll.Restart();
    }

    public void ToggleAllPeers()
    {
        showsAllPeers = !showsAllPeers;
        Render();
    }

    public void Copy(FactRow fact)
    {
        shell.Copy(fact.Copy, $"{fact.Name} copied");
    }

    public void OpenFolder(FactRow fact)
    {
        if (fact.Folder is { } folder)
        {
            shell.OpenFile(folder);
        }
    }

    private void UpdatePolling() => poll.IsActive = IsOpen && isVisible && Download is not null;

    private async Task AskAsync()
    {
        if (Download is not { } asked)
        {
            return;
        }
        var answer = await engine.QueryAsync(Methods.Details, new IdParams(asked.Id));
        if (asked == Download)
        {
            Take(answer);
        }
    }

    internal void Take(DownloadDetails answer)
    {
        details = answer;
        if (answer.Torrent is { } torrent)
        {
            Files.Show(torrent.Files);
        }
        Render();
    }

    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(DownloadViewModel.Info) && IsOpen)
        {
            Render();
        }
    }

    private void Render()
    {
        if (Info is { } info)
        {
            ShowSpeed(info);
            ShowParts(info);
            var sources = details?.Sources ?? [];
            var received = sources.Aggregate(0UL, (sum, source) => sum + source.Downloaded);
            Show(sources, Sources, () => new SourceRow(), (row, source) => row.Show(source, received));
            var peers = details?.Torrent?.Peers ?? [];
            Show(
                [.. peers.Take(showsAllPeers ? peers.Count : FewPeers)], Peers, () => new PeerRow(), (row, peer) => row.Show(peer));
            PeersText = details?.Torrent is { } torrent ? $"{peers.Count} connected of {torrent.KnownPeers} known" : "";
            Show([.. FactsOf(info, details)], Facts, () => new FactRow(), (row, fact) => row.Show(fact));
        }
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(Headline), nameof(Progress), nameof(TimeLeft), nameof(Problem), nameof(Hint), nameof(HasFailed), nameof(Remedies), nameof(Speed), nameof(ShowsSpeed),
            nameof(Parts), nameof(ShowsParts), nameof(PartsText),
            nameof(ShowsConnections), nameof(ShowsSources), nameof(IsLookingForFiles), nameof(ShowsPeers),
            nameof(PeersText), nameof(HasMorePeers), nameof(PeersAction),
        ])
        {
            Notify(name);
        }
    }

    private void ShowSpeed(DownloadInfo info)
    {
        var isLive = info.State.IsActive || info.State == DownloadState.Seeding;
        var hasRun = details is not null && (details.PeakSpeed > 0 || details.UploadHistory.Any(speed => speed > 0));
        Speed = !hasRun || details!.SpeedHistory.Count == 0 ? null : new SpeedFigure
        {
            Received = details.SpeedHistory,
            Sent = details.UploadHistory,
            Limit = info.State.HasFile ? 0 : info.SpeedLimit,
            Average = details.AverageSpeed,
            IsLive = isLive,
        };
        var isSending = Speed?.IsSending == true;
        var numbers = new List<Number>();
        if (info.State.IsActive)
        {
            numbers.Add(new Number(Format.Speed(info.Speed), isSending ? "Receiving" : "Now", isSending ? Ink.Received : null));
        }
        if (isSending)
        {
            numbers.Add(new Number(Format.Speed(info.UploadSpeed), "Sending", Ink.Sent));
        }
        if (details is { AverageSpeed: > 0, PeakSpeed: > 0 })
        {
            // Within the first second, the engine knows better how much arrived than how long it took.
            numbers.Add(new Number(Format.Speed(Math.Min(details.AverageSpeed, details.PeakSpeed)), "Average"));
            numbers.Add(new Number(Format.Speed(details.PeakSpeed), "Highest"));
        }
        Show(numbers, SpeedNumbers, () => new NumberRow(), (row, number) => row.Show(number));
    }

    private void ShowParts(DownloadInfo info)
    {
        var isPartial = !info.State.HasFile && info.State != DownloadState.Cancelled;
        Parts = !isPartial || details is not { Map.Count: > 0 } || info.Total is not { } total ? null : new MapFigure
        {
            Cells = details.Map,
            Total = total,
            Connections = details.Connections,
        };
        var speeds = details?.Connections.Select(connection => connection.Speed).ToList() ?? [];
        var (slowest, fastest) = (Format.Speed(speeds.DefaultIfEmpty().Min()), Format.Speed(speeds.DefaultIfEmpty().Max()));
        PartsText = speeds.Count switch
        {
            0 => "",
            1 => $"1 connection with {fastest}",
            var count when slowest == fastest => $"{count} connections with {fastest} each",
            var count => $"{count} connections with {slowest} to {fastest} each",
        };
        PartsText = Format.Unbroken(PartsText);
    }

    private async Task SendChoiceAsync()
    {
        var choice = ++choices;
        await Task.Delay(Settle);
        if (choice != choices || Download is not { } download || details?.Torrent is not { } torrent)
        {
            return;
        }
        if (Files.Chosen.Count == 0)
        {
            shell.Show(new Notice("At least one file has to be chosen"));
        }
        else
        {
            try
            {
                await engine.CallAsync(Methods.SelectFiles, new SelectFilesParams(download.Id, Files.Chosen));
                return;
            }
            catch (EngineException error)
            {
                shell.Show(new Notice(error.Message, IsError: true));
            }
        }
        // Back to what the engine really does.
        Files.Show([]);
        Files.Show(torrent.Files);
    }

    private static IEnumerable<Fact> FactsOf(DownloadInfo info, DownloadDetails? details)
    {
        if (details?.Media is { } media)
        {
            foreach (var (label, value) in new[]
            {
                ("Title", media.Title), ("Channel", media.Author), ("Site", media.Site),
                ("Length", media.Duration is { } seconds ? Format.Duration(seconds) : ""), ("Quality", media.Quality),
            })
            {
                if (value.Length > 0)
                {
                    yield return new Fact(label, value);
                }
            }
        }
        if (info.Url.Length > 0)
        {
            yield return new Fact(info.Kind == DownloadKind.Media ? "Page" : "Link", Links.WithoutPassword(info.Url), info.Url);
        }
        if (info.Page is { Length: > 0 } page && page != info.Url)
        {
            yield return new Fact("Found on", Links.WithoutPassword(page), page);
        }
        yield return new Fact("Folder", info.Directory, Folder: info.Directory);
        if (info.Unpacked is { } unpacked)
        {
            yield return new Fact("Unpacked to", unpacked, Folder: unpacked);
        }
        if (info is { StartAt: { } start, State: DownloadState.Queued })
        {
            yield return new Fact("Starts", MomentOf(start));
        }
        if (info.CreatedAt > 0)
        {
            yield return new Fact("Added", MomentOf(info.CreatedAt));
        }
        if (info.FinishedAt is { } finished && (info.State.HasFile || info.State.IsFinished))
        {
            yield return new Fact(info.State.HasFile ? "Finished" : "Stopped", MomentOf(finished));
        }
        if (details is { ActiveSeconds: > 0 })
        {
            var average = details.AverageSpeed > 0 ? $" with {Format.Speed(details.AverageSpeed)} on average" : "";
            yield return new Fact("Time taken", Format.Duration(details.ActiveSeconds) + average);
        }
        if (info.SpeedLimit > 0)
        {
            yield return new Fact("Speed limit", Format.Speed(info.SpeedLimit));
        }
        if (info is { Resumable: { } resumable, Kind: DownloadKind.Http } && !info.State.HasFile)
        {
            yield return new Fact("Can be resumed", resumable
                ? "Yes" : "No, the server only sends the whole file. After a pause it starts over");
        }
        if (details?.Checksum is { } checksum)
        {
            var (kind, digits) = Checksum.Split(checksum);
            var outcome = info.Verified ? "verified"
                : info.State == DownloadState.Checking ? "being compared"
                : info.State.HasFile ? "not compared" : "compared at the end";
            yield return new Fact($"{kind} checksum, {outcome}", digits, digits);
        }
        else if (info.Verified)
        {
            yield return new Fact("Verified", "Yes, all parts match the torrent");
        }
        if (details?.Torrent is { } torrent)
        {
            if (info.Uploaded > 0)
            {
                yield return new Fact("Sent to others", Format.Size(info.Uploaded));
            }
            if (torrent.InfoHash.Length > 0)
            {
                yield return new Fact("Info hash", torrent.InfoHash, torrent.InfoHash);
            }
            if (torrent.Trackers.Count > 0)
            {
                yield return new Fact("Trackers", string.Join('\n', torrent.Trackers));
            }
            if (torrent.IsPrivate)
            {
                yield return new Fact("Private", "Yes, only its trackers may name others");
            }
        }
    }

    private static string MomentOf(long unixSeconds) => DateTimeOffset.FromUnixTimeSeconds(unixSeconds)
        .ToLocalTime().ToString("d MMM yyyy, HH:mm", CultureInfo.InvariantCulture);
}

/// <param name="Copy">What a button copies, if there is one.</param>
/// <param name="Folder">What a button opens, if there is one.</param>
public sealed record Fact(string Label, string Value, string Copy = "", string? Folder = null);

public sealed class FactRow : Observable
{
    private Fact fact = new("", "");

    public string Label => fact.Label;
    public string Value => Format.Unbroken(fact.Value);
    public string Copy => fact.Copy;
    public bool CanCopy => fact.Copy.Length > 0;
    public string? Folder => fact.Folder;
    public bool IsFolder => fact.Folder is not null;
    /// <summary>Without what follows a comma, such as the outcome of a checksum.</summary>
    public string Name => Label.Split(',')[0];
    public string CopyLabel => $"Copy {(char.IsUpper(Name[1]) ? Name : Name.ToLowerInvariant())}";

    internal void Show(Fact changed)
    {
        if (Set(ref fact, changed))
        {
            foreach (var name in (ReadOnlySpan<string>)
                [nameof(Label), nameof(Value), nameof(CanCopy), nameof(IsFolder), nameof(CopyLabel)])
            {
                Notify(name);
            }
        }
    }
}

public sealed class SourceRow : Observable
{
    private Source source = new();
    private ulong received;

    public string Host => source.Host;
    public bool HasTrouble => source.State is SourceState.Slow or SourceState.Failed;
    public string Speed => source.State == SourceState.Active ? Format.Speed(source.Speed) : "";
    /// <summary>In percent of everything that has arrived.</summary>
    public double Share => received == 0 ? 0 : (double)source.Downloaded / received * 100;
    public string ShareText => source.Downloaded > 0 ? Format.Percent(Share / 100) : "";

    /// <summary>"Mirror · 4 connections", or why it is not used.</summary>
    public string Description
    {
        get
        {
            var role = source.Role switch
            {
                SourceRole.Mirror => "Mirror",
                SourceRole.Proxy => "Proxy",
                _ => "Original server",
            };
            var state = source switch
            {
                { State: SourceState.Active } => Format.Count(source.Connections, "connection", "connections"),
                { Note: { Length: > 0 } note } => Format.Sentence(note),
                { State: SourceState.Slow } => "Much slower than the others",
                { State: SourceState.Failed } => "Does not work",
                { Downloaded: > 0 } => "Not in use now",
                _ => "Not needed so far",
            };
            return $"{role} · {state}";
        }
    }

    public string Spoken => string.Join(", ", new[]
    {
        Host, Description, Speed, ShareText.Length > 0 ? $"{ShareText} of the file" : "",
    }.Where(part => part.Length > 0));

    internal void Show(Source changed, ulong total)
    {
        if (Set(ref source, changed) | Set(ref received, total))
        {
            foreach (var name in (ReadOnlySpan<string>)
            [
                nameof(Host), nameof(HasTrouble), nameof(Speed), nameof(Share), nameof(ShareText),
                nameof(Description), nameof(Spoken),
            ])
            {
                Notify(name);
            }
        }
    }
}

public sealed class PeerRow : Observable
{
    private Peer peer = new();

    public string Address => peer.Address;
    public string Description =>
        $"{(peer.Client.Length > 0 ? peer.Client : "Unknown program")} · has {Format.Percent(Math.Clamp(peer.Progress, 0, 1))}";
    public string Received => peer.Speed > 0 ? Format.Speed(peer.Speed) : "";
    public string Sent => peer.UploadSpeed > 0 ? Format.Speed(peer.UploadSpeed) : "";
    public bool IsReceiving => peer.Speed > 0;
    public bool IsSending => peer.UploadSpeed > 0;
    public string Spoken => string.Join(", ", new[]
    {
        Address, Description, IsReceiving ? $"{Received} received" : "", IsSending ? $"{Sent} sent" : "",
    }.Where(part => part.Length > 0));

    internal void Show(Peer changed)
    {
        if (Set(ref peer, changed))
        {
            foreach (var name in (ReadOnlySpan<string>)
            [
                nameof(Address), nameof(Description), nameof(Received), nameof(Sent), nameof(IsReceiving),
                nameof(IsSending), nameof(Spoken),
            ])
            {
                Notify(name);
            }
        }
    }
}
