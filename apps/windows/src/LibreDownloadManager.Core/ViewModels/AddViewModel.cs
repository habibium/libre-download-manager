using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;
using System.Text;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

[SuppressMessage("Design", "CA1001", Justification = "Every token source is cancelled, and none has a timer.")]
public sealed class AddViewModel : Observable
{
    private const int ShownFailures = 3;
    /// <summary>Whoever types a link does not want an answer for every letter.</summary>
    private static readonly TimeSpan TypingPause = TimeSpan.FromMilliseconds(400);

    private readonly IEngine engine;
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
    private bool isBusy;
    private string error = "";
    private bool isClosed;
    private Task<bool> submission = Task.FromResult(true);
    /// <summary>The torrent whose files are listed or being looked for.</summary>
    private InspectParams? inspected;
    private CancellationTokenSource inspection = new();
    private bool isInspecting;
    private string inspectionProblem = "";

    public AddViewModel(IEngine engine, IShell shell, Settings settings, Func<string, Drive?> driveOf)
    {
        this.engine = engine;
        this.shell = shell;
        this.settings = settings;
        this.driveOf = driveOf;
        connections = settings.Connections;
        Files.ChoiceChanged += Refresh;
    }

    public SpeedLimitViewModel SpeedLimit { get; } = new();
    public FilesViewModel Files { get; } = new(showsProgress: false);
    public ObservableCollection<TorrentSource> Torrents { get; } = [];

    /// <summary>The downloads that were added, the newest last.</summary>
    public List<ulong> Added { get; } = [];

    /// <summary>One link per line.</summary>
    public string Text
    {
        get => text;
        set
        {
            // A text box answers with its own line ends, which must not count as an edit.
            if (Set(ref text, value.ReplaceLineEndings("\n")))
            {
                Error = "";
                Refresh();
                _ = InspectAsync(TypingPause);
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
        ? $"“{wrong}” is not a web link, so it cannot be a mirror"
        : "Other links to the same file, each on its own line. Parts come from all of them";

    public bool StartPaused { get => startPaused; set => Set(ref startPaused, value); }

    public bool IsBusy
    {
        get => isBusy;
        private set
        {
            if (Set(ref isBusy, value))
            {
                Refresh();
            }
        }
    }

    public bool CanEdit => !IsBusy;
    public bool HasTorrents => Torrents.Count > 0;
    /// <summary>Name, checksum and mirrors belong to one file.</summary>
    public bool IsSingleFile => Count <= 1 && !HasTorrents && !Links.Lines(Text).Any(Links.IsTorrent);

    public bool CanSubmit => !IsBusy && Count > 0
        && (!Files.HasFiles || Files.Chosen.Count > 0)
        && (!IsSingleFile || (Checksum.Read(ChecksumText).Problem is null && WrongMirror is null));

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

    public string Error
    {
        get => error;
        private set
        {
            if (Set(ref error, value))
            {
                Notify(nameof(HasError));
            }
        }
    }

    public bool HasError => Error.Length > 0;

    private int Count => Links.Lines(Text).Count + Torrents.Count;

    private string? WrongMirror => Links.Lines(MirrorsText).FirstOrDefault(link => !Links.IsWebLink(link));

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
        _ = InspectAsync(TimeSpan.Zero);
    }

    public void Drop(TorrentSource torrent)
    {
        Torrents.Remove(torrent);
        Refresh();
        _ = InspectAsync(TimeSpan.Zero);
    }

    /// <summary>Offers links from the clipboard. Returns whether it did.</summary>
    public bool Suggest(string clipboard)
    {
        if (Count > 0 || Links.OnlyLinks(clipboard) is not { Count: > 0 } links)
        {
            return false;
        }
        Text = string.Join('\n', links);
        return true;
    }

    /// <summary>Returns whether the dialog is done. Otherwise it shows what went wrong.</summary>
    public Task<bool> SubmitAsync() => CanSubmit ? submission = SubmitAsync(Requests()) : Task.FromResult(false);

    /// <summary>
    /// Adds nothing more, except what the engine is already working on. Returns what went wrong with
    /// that, since the dialog can no longer show it.
    /// </summary>
    public async Task<string?> CloseAsync()
    {
        isClosed = true;
        await inspection.CancelAsync();
        return !submission.IsCompleted && !await submission ? Error : null;
    }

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
            var preview = await engine.InspectAsync(wanted, cancellation);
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

    private List<(string Name, AddRequest Request)> Requests()
    {
        SpeedLimit.Commit();
        var isSingle = Count == 1;
        var common = new AddRequest
        {
            Directory = folder,
            Connections = connections == settings.Connections ? null : connections,
            SpeedLimit = SpeedLimit.Value,
            StartPaused = StartPaused,
            Priority = (Priority)((int)Priority.High - PriorityIndex),
            Files = isSingle && Files.HasFiles && !Files.AreAllChosen ? Files.Chosen : null,
        };
        if (IsSingleFile)
        {
            common = common with
            {
                Filename = Name.Trim() is { Length: > 0 } chosen ? chosen : null,
                Checksum = Checksum.Read(ChecksumText).Checksum?.Value,
                Mirrors = Links.Lines(MirrorsText) is { Count: > 0 } links ? links : null,
            };
        }
        return
        [
            .. Links.Lines(Text).Select(link => (link, common with { Url = link })),
            .. Torrents.Select(torrent => (torrent.Name, common with { Torrent = torrent.Content })),
        ];
    }

    private async Task<bool> SubmitAsync(List<(string Name, AddRequest Request)> requests)
    {
        Error = "";
        IsBusy = true;
        var failures = new List<(string Name, string Message)>();
        foreach (var (item, request) in requests)
        {
            if (isClosed)
            {
                break;
            }
            try
            {
                Added.Add((await engine.AddAsync(request)).Id);
            }
            catch (EngineException refusal)
            {
                failures.Add((item, refusal.Message));
            }
        }
        IsBusy = false;
        if (failures.Count == 0)
        {
            return true;
        }
        var failed = failures.Select(failure => failure.Name).ToHashSet();
        Text = string.Join('\n', Links.Lines(Text).Where(failed.Contains));
        foreach (var added in Torrents.Where(torrent => !failed.Contains(torrent.Name)).ToList())
        {
            Torrents.Remove(added);
        }
        Refresh();
        Error = Describe(requests.Count, failures);
        return false;
    }

    /// <summary>Names the downloads only if there is more than one it could be about.</summary>
    internal static string Describe(int total, IReadOnlyList<(string Name, string Message)> failures)
    {
        if (total == 1)
        {
            return failures[0].Message;
        }
        var text = new StringBuilder($"{failures.Count} of {total} downloads could not be added:");
        foreach (var (name, message) in failures.Take(ShownFailures))
        {
            text.Append('\n').Append(name).Append(": ").Append(message);
        }
        if (failures.Count > ShownFailures)
        {
            text.Append($"\n… and {failures.Count - ShownFailures} more");
        }
        return text.ToString();
    }

    private void Refresh()
    {
        foreach (var property in (ReadOnlySpan<string>)
        [
            nameof(CanEdit), nameof(CanSubmit), nameof(IsSingleFile), nameof(HasTorrents), nameof(ChecksumNote),
            nameof(MirrorsNote), nameof(SpaceNote), nameof(HasSpaceNote),
        ])
        {
            Notify(property);
        }
    }
}
