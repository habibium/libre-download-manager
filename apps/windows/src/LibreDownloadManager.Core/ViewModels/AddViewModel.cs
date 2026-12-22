using System.Text;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public sealed class AddViewModel(IEngine engine, Settings settings) : Observable
{
    private const int ShownFailures = 3;

    private readonly uint defaultConnections = settings.Connections;
    private string text = "";
    private string name = "";
    private string? folder;
    private uint connections = settings.Connections;
    private bool startPaused;
    private bool isBusy;
    private string error = "";
    private bool isClosed;
    private Task<bool> submission = Task.FromResult(true);

    public SpeedLimitViewModel SpeedLimit { get; } = new();

    /// <summary>The newest download that was added.</summary>
    public ulong? Added { get; private set; }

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
                Notify(nameof(CanSubmit));
                Notify(nameof(CanName));
            }
        }
    }

    public string Name
    {
        get => name;
        set => Set(ref name, value);
    }

    public string Folder => folder ?? settings.DownloadDir;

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

    public bool StartPaused
    {
        get => startPaused;
        set => Set(ref startPaused, value);
    }

    public bool IsBusy
    {
        get => isBusy;
        private set
        {
            if (Set(ref isBusy, value))
            {
                Notify(nameof(CanEdit));
                Notify(nameof(CanSubmit));
            }
        }
    }

    public bool CanEdit => !IsBusy;
    public bool CanSubmit => !IsBusy && Links.Lines(Text).Count > 0;
    /// <summary>One name cannot fit several files.</summary>
    public bool CanName => Links.Lines(Text).Count <= 1;

    public string Error
    {
        get => error;
        set
        {
            if (Set(ref error, value))
            {
                Notify(nameof(HasError));
            }
        }
    }

    public bool HasError => Error.Length > 0;

    public void PickFolder(string path)
    {
        folder = path;
        Notify(nameof(Folder));
    }

    /// <summary>Appends to what is already there.</summary>
    public void AddLinks(IReadOnlyList<string> links) => Text = string.Join('\n', Links.Lines(Text).Union(links));

    /// <summary>Offers links from the clipboard. Returns whether it did.</summary>
    public bool Suggest(string clipboard)
    {
        if (Text.Length > 0 || Links.OnlyLinks(clipboard) is not { Count: > 0 } links)
        {
            return false;
        }
        AddLinks(links);
        return true;
    }

    /// <summary>Returns whether the dialog is done. Otherwise it shows what went wrong.</summary>
    public Task<bool> SubmitAsync() => CanSubmit ? submission = SubmitAsync(Links.Lines(Text)) : Task.FromResult(false);

    /// <summary>
    /// Adds nothing more, except what the engine is already working on. Returns what went wrong with
    /// that, since the dialog can no longer show it.
    /// </summary>
    public async Task<string?> CloseAsync()
    {
        isClosed = true;
        return !submission.IsCompleted && !await submission ? Error : null;
    }

    private async Task<bool> SubmitAsync(IReadOnlyList<string> links)
    {
        SpeedLimit.Commit();
        Error = "";
        IsBusy = true;
        var requests = links.Select(link => Request(link, links.Count == 1)).ToList();
        var failures = new List<(string Link, string Message)>();
        foreach (var request in requests)
        {
            if (isClosed)
            {
                break;
            }
            try
            {
                Added = (await engine.AddAsync(request)).Id;
            }
            catch (EngineException refusal)
            {
                failures.Add((request.Url, refusal.Message));
            }
        }
        IsBusy = false;
        if (failures.Count == 0)
        {
            return true;
        }
        Text = string.Join('\n', failures.Select(failure => failure.Link));
        Error = Describe(links.Count, failures);
        return false;
    }

    /// <summary>Names the links only if there is more than one it could be about.</summary>
    internal static string Describe(int total, IReadOnlyList<(string Link, string Message)> failures)
    {
        if (total == 1)
        {
            return failures[0].Message;
        }
        var text = new StringBuilder($"{failures.Count} of {total} links could not be added:");
        foreach (var (link, message) in failures.Take(ShownFailures))
        {
            text.Append('\n').Append(link).Append(": ").Append(message);
        }
        if (failures.Count > ShownFailures)
        {
            text.Append($"\n… and {failures.Count - ShownFailures} more");
        }
        return text.ToString();
    }

    private AddRequest Request(string link, bool isSingle) => new()
    {
        Url = link,
        Filename = isSingle && Name.Trim() is { Length: > 0 } chosen ? chosen : null,
        Directory = folder,
        Connections = connections == defaultConnections ? null : connections,
        SpeedLimit = SpeedLimit.Value,
        StartPaused = StartPaused,
    };
}
