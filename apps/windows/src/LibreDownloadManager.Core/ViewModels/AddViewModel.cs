using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>The dialog for links, torrents and videos.</summary>
[SuppressMessage("Design", "CA1001", Justification = "Every token source is cancelled, and none has a timer.")]
public sealed class AddViewModel : AddingViewModel
{
    /// <summary>Whoever types a link does not want an answer for every letter.</summary>
    private static readonly TimeSpan TypingPause = TimeSpan.FromMilliseconds(400);

    private readonly IShell shell;
    private readonly Settings settings;
    private readonly Func<string, Drive?> driveOf;
    private string text = "";
    private string name = "";
    private string? folder;
    private int priority = 1;
    private uint connections;
    private string checksum = "";
    private string mirrors = "";
    private bool startPaused;
    private bool startsLater;
    private bool unpack;
    /// <summary>What the engine has found in the text. Null until it has read the present one.</summary>
    private IReadOnlyList<Link>? links;
    private CancellationTokenSource reading = new();
    /// <summary>The link that <see cref="Video"/> is about.</summary>
    private string? videoLink;
    private bool wantsVideo;
    /// <summary>The torrent whose files are listed or being looked for.</summary>
    private InspectParams? inspected;
    private CancellationTokenSource inspection = new();
    private bool isInspecting;
    private string inspectionProblem = "";

    public AddViewModel(IEngine engine, IShell shell, Settings settings, Func<string, Drive?> driveOf) : base(engine)
    {
        this.shell = shell;
        this.settings = settings;
        this.driveOf = driveOf;
        connections = settings.Connections;
        unpack = settings.Unpack;
        Video = new VideoViewModel(engine, settings.Media, new MediaToolsViewModel(engine));
        Files.ChoiceChanged += Refresh;
        Found.ChoiceChanged += Refresh;
        Video.Changed += Refresh;
    }

    public SpeedLimitViewModel SpeedLimit { get; } = new();
    public FilesViewModel Files { get; } = new(showsProgress: false);
    public ObservableCollection<TorrentSource> Torrents { get; } = [];
    public VideoViewModel Video { get; }
    /// <summary>All links if there are several, also those that a pattern stands for.</summary>
    public ChoicesViewModel Found { get; } = new("link", "links");
    public MomentViewModel Start { get; } = new();

    /// <summary>One link per line.</summary>
    public string Text
    {
        get => text;
        set
        {
            // A text box answers with its own line ends, which must not count as an edit.
            if (Set(ref text, value.ReplaceLineEndings("\n")))
            {
                links = null;
                wantsVideo = false;
                Found.Clear();
                Forget();
                Refresh();
                Look(TypingPause);
            }
        }
    }

    public string Name { get => name; set => Set(ref name, value); }
    public string Folder => folder ?? settings.DownloadDir;

    /// <summary>Position in a list that starts with the highest.</summary>
    public int PriorityIndex { get => priority; set => Set(ref priority, value < 0 ? priority : value); }

    public double Connections
    {
        get => connections;
        set
        {
            if (!Set(ref connections, NumberField.Read(value, connections, 1, Settings.MaxConnections)))
            {
                Notify(nameof(Connections));
            }
        }
    }

    public string ChecksumText
    {
        get => checksum;
        set
        {
            if (Set(ref checksum, value))
            {
                Refresh();
            }
        }
    }

    /// <summary>What was recognised, or what is wrong.</summary>
    public string ChecksumNote => Checksum.Read(ChecksumText) switch
    {
        ({ } found, _) => $"{found.Kind}. The file is compared with it at the end",
        (_, { } problem) => problem,
        _ => "The file is compared with it at the end",
    };

    /// <summary>One link per line.</summary>
    public string MirrorsText
    {
        get => mirrors;
        set
        {
            if (Set(ref mirrors, value.ReplaceLineEndings("\n")))
            {
                Refresh();
            }
        }
    }

    public string MirrorsNote => WrongMirror is { } wrong
        ? $"“{wrong}” is not a link to a file, so it cannot be a mirror"
        : "Other links to the same file, each on its own line. Parts come from all of them";

    public bool StartPaused { get => startPaused; set => Set(ref startPaused, value); }

    /// <summary>Not together with a plan, which already waits.</summary>
    public bool CanStartPaused => !StartsLater;

    public bool StartsLater
    {
        get => startsLater;
        set
        {
            if (Set(ref startsLater, value))
            {
                Notify(nameof(CanStartPaused));
            }
        }
    }

    public bool Unpack { get => unpack; set => Set(ref unpack, value); }

    public bool HasTorrents => Torrents.Count > 0;
    /// <summary>Checksum and mirrors belong to one file.</summary>
    public bool IsSingleFile => Count <= 1 && !HasTorrents && !Links.Lines(Text).Any(Links.IsTorrent) && !IsVideo;
    public bool HasName => IsSingleFile || (IsVideo && !Video.IsList);
    public bool UsesConnections => !IsVideo;

    public override bool CanSubmit => !IsBusy && Count > 0
        && (!Files.HasFiles || Files.Chosen.Count > 0)
        && (!Found.HasAny || Found.ChosenCount > 0 || HasTorrents)
        && (!IsVideo || !Video.IsList || Video.Entries.ChosenCount > 0)
        && (!IsSingleFile || (Checksum.Read(ChecksumText).Problem is null && WrongMirror is null));

    public bool HasSeveralLinks => Found.HasSeveral;
    public bool ShowsVideo => videoLink is not null || Video.NeedsTools;

    public bool IsInspecting { get => isInspecting; private set => Set(ref isInspecting, value); }

    /// <summary>Why the files cannot be listed. The torrent can be added all the same.</summary>
    public string InspectionProblem
    {
        get => inspectionProblem;
        private set
        {
            if (Set(ref inspectionProblem, value))
            {
                Notify(nameof(HasInspectionProblem));
            }
        }
    }

    public bool HasInspectionProblem => InspectionProblem.Length > 0;

    /// <summary>Empty if there is enough room for the chosen files, or if nobody knows.</summary>
    public string SpaceNote => Files.HasFiles && driveOf(Folder) is { } drive && Files.ChosenSize > drive.Free
        ? $"This needs {Format.Size(Files.ChosenSize - drive.Free)} more than there is on the drive of the folder"
        : "";

    public bool HasSpaceNote => SpaceNote.Length > 0;

    private int Count => (links?.Count ?? Links.Lines(Text).Count) + Torrents.Count;

    /// <summary>The only link leads to a video, as far as anybody knows.</summary>
    private bool IsVideo => videoLink is not null && Video.IsWanted;

    private string? WrongMirror => Links.Lines(MirrorsText).FirstOrDefault(link => !Links.IsFileLink(link));

    public async Task PickFolderAsync()
    {
        if (await shell.PickFolderAsync(Folder) is { } chosen)
        {
            folder = chosen;
            Notify(nameof(Folder));
            Refresh();
        }
    }

    /// <summary>Appends to what is already there.</summary>
    public async Task TakeAsync(Offer offer)
    {
        if (offer.Links.Count > 0)
        {
            Text = string.Join('\n', Links.Lines(Text).Union(offer.Links));
            wantsVideo = offer.WantsVideo;
        }
        foreach (var path in offer.TorrentPaths)
        {
            try
            {
                var torrent = await TorrentFiles.ReadAsync(path);
                if (!Torrents.Contains(torrent))
                {
                    Torrents.Add(torrent);
                }
            }
            catch (InvalidDataException problem)
            {
                Error = problem.Message;
            }
        }
        Refresh();
        Look(TimeSpan.Zero);
    }

    public void Drop(TorrentSource torrent)
    {
        Torrents.Remove(torrent);
        Refresh();
        Look(TimeSpan.Zero);
    }

    /// <summary>Offers links from the clipboard. Returns whether it did.</summary>
    public bool Suggest(string clipboard)
    {
        if (Count > 0 || Links.OnlyLinks(clipboard) is not { Count: > 0 } links)
        {
            return false;
        }
        Text = string.Join('\n', links);
        Look(TimeSpan.Zero);
        return true;
    }

    private void StopReading() => reading.Cancel();

    protected override void StopLooking()
    {
        StopReading();
        inspection.Cancel();
        Video.Close();
    }

    protected override void LackTools() => Video.NeedTools();

    protected override void Keep(IReadOnlyList<Item> rest)
    {
        var urls = rest.Select(item => item.Request.Url).ToHashSet();
        if (IsVideo)
        {
            Video.Keep(urls);
            return;
        }
        Text = string.Join('\n', (links ?? []).Select(link => link.Url).Where(urls.Contains).Distinct());
        var torrents = rest.Select(item => item.Request.Torrent).ToHashSet();
        foreach (var added in Torrents.Where(torrent => !torrents.Contains(torrent.Content)).ToList())
        {
            Torrents.Remove(added);
        }
        Refresh();
    }

    private void Look(TimeSpan delay)
    {
        _ = InspectAsync(delay);
        _ = ReadAsync(delay);
    }

    /// <summary>Asks what the links are, and looks at a single video at once.</summary>
    private async Task ReadAsync(TimeSpan delay)
    {
        await reading.CancelAsync();
        reading = new CancellationTokenSource();
        var cancellation = reading.Token;
        if (links is null)
        {
            try
            {
                await Task.Delay(delay, cancellation);
            }
            catch (OperationCanceledException)
            {
                return;
            }
            var found = await FindAsync(Text);
            if (cancellation.IsCancellationRequested)
            {
                return;
            }
            Show(found);
        }
        var only = Torrents.Count == 0 && links is [var link] ? link : null;
        var video = only?.Kind is LinkKind.Media or LinkKind.Page || (only is not null && wantsVideo) ? only.Url : null;
        if (video == videoLink && !wantsVideo)
        {
            return;
        }
        videoLink = video;
        if (video is null)
        {
            Video.Clear();
        }
        else if (wantsVideo || only!.Kind == LinkKind.Media)
        {
            wantsVideo = false;
            _ = Video.LookAsync(video);
        }
        else
        {
            Video.Offer(video);
        }
    }

    /// <summary>What is no link at all stays in the list, so that the engine refuses it by name.</summary>
    private async Task<IReadOnlyList<Link>> FindAsync(string text)
    {
        var lines = Links.Lines(text);
        if (lines.Count == 0)
        {
            return [];
        }
        try
        {
            var found = await Engine.QueryAsync(Methods.ReadLinks, new TextParams(text));
            return
            [
                .. found,
                .. lines.Where(line => found.Length == 0 || !Links.HoldsLink(line)).Select(line => new Link { Url = line }),
            ];
        }
        catch (EngineException)
        {
            // Then the engine judges each line when it is added.
            return [.. lines.Select(line => new Link { Url = line })];
        }
    }

    private void Show(IReadOnlyList<Link> found)
    {
        links = found;
        if (found.Count > 1)
        {
            Found.Show(found.Select(link => (link.Filename ?? Links.NameOf(link.Url), DescribeKind(link))), _ => true);
        }
        Refresh();
    }

    internal static string DescribeKind(Link link) => link.Kind switch
    {
        LinkKind.Torrent => "Torrent",
        LinkKind.Media => $"Video from {Links.HostOf(link.Url)}",
        LinkKind.Page => $"Web page of {Links.HostOf(link.Url)}",
        _ => Links.HostOf(link.Url),
    };

    /// <summary>
    /// Lists the files of a torrent as soon as there is one. For several, the choice comes later in
    /// the details.
    /// </summary>
    private async Task InspectAsync(TimeSpan delay)
    {
        var links = Links.Lines(Text);
        var wanted = (links, Torrents) switch
        {
            ([var link], []) when Links.IsTorrent(link) => new InspectParams(Url: link),
            ([], [var torrent]) => new InspectParams(Torrent: torrent.Content),
            _ => null,
        };
        if (wanted == inspected)
        {
            return;
        }
        inspected = wanted;
        await inspection.CancelAsync();
        inspection = new CancellationTokenSource();
        var cancellation = inspection.Token;
        Files.Show([]);
        InspectionProblem = "";
        IsInspecting = wanted is not null;
        Refresh();
        if (wanted is null)
        {
            return;
        }
        try
        {
            await Task.Delay(delay, cancellation);
            var preview = await Engine.AskAsync(Methods.InspectTorrent, wanted, cancellation);
            cancellation.ThrowIfCancellationRequested();
            Files.Show(preview.Files);
            IsInspecting = false;
        }
        catch (OperationCanceledException)
        {
            // Something else is wanted now, and shows its own state.
        }
        catch (EngineException problem)
        {
            if (!cancellation.IsCancellationRequested)
            {
                // What is wrong with "this" torrent stays wrong, but somebody who has it may still turn up.
                InspectionProblem = problem.Message.StartsWith("This ", StringComparison.Ordinal)
                    ? problem.Message
                    : $"{problem.Message}. You can add the torrent and choose its files later in the details.";
                IsInspecting = false;
            }
        }
        Refresh();
    }

    protected override async Task<IReadOnlyList<Item>?> ItemsAsync()
    {
        SpeedLimit.Commit();
        if (links is null)
        {
            // Whoever is faster than the pause for typing.
            StopReading();
            Show(await FindAsync(Text));
            if (!IsClosed)
            {
                await ReadAsync(TimeSpan.Zero);
            }
            else if (links is [{ Kind: LinkKind.Media }])
            {
                return null;
            }
        }
        if (Video.IsLooking)
        {
            await Video.SettledAsync();
            // It may be a list, or nothing at all, which nobody knew when they decided.
            if (!Video.IsReady || Video.IsList)
            {
                return null;
            }
        }
        if (links is null)
        {
            return null;
        }
        var isVideo = IsVideo && links is [var only] && only.Url == videoLink;
        var common = new AddRequest
        {
            Directory = folder,
            Connections = connections == settings.Connections || isVideo ? null : connections,
            SpeedLimit = SpeedLimit.Value,
            StartPaused = StartPaused && !StartsLater,
            Priority = (Priority)((int)Priority.High - PriorityIndex),
            Files = Count == 1 && Files.HasFiles && !Files.AreAllChosen ? Files.Chosen : null,
            StartAt = StartsLater && !Start.IsOver ? Start.Value : null,
            Unpack = Unpack == settings.Unpack ? null : Unpack,
            Filename = HasName && Name.Trim() is { Length: > 0 } chosen ? chosen : null,
        };
        if (isVideo)
        {
            return [.. Video.Requests(common).Select(video => new Item(video.Name, video.Request))];
        }
        if (IsSingleFile)
        {
            common = common with
            {
                Checksum = Checksum.Read(ChecksumText).Checksum?.Value,
                Mirrors = Links.Lines(MirrorsText) is { Count: > 0 } others ? others : null,
            };
        }
        var wanted = Found.HasAny ? Found.Chosen.Select(position => links[position]) : links;
        return
        [
            .. wanted.Select(link => new Item(Links.WithoutPassword(link.Url), common with
            {
                Url = link.Url,
                Media = link.Kind == LinkKind.Media ? VideoViewModel.Usual(settings.Media) : null,
            })),
            .. Torrents.Select(torrent => new Item(torrent.Name, common with { Torrent = torrent.Content })),
        ];
    }

    private void Refresh()
    {
        foreach (var property in (ReadOnlySpan<string>)
        [
            nameof(CanSubmit), nameof(IsSingleFile), nameof(HasName), nameof(UsesConnections), nameof(HasTorrents),
            nameof(HasSeveralLinks), nameof(ShowsVideo), nameof(ChecksumNote), nameof(MirrorsNote), nameof(SpaceNote), nameof(HasSpaceNote),
        ])
        {
            Notify(property);
        }
    }
}
