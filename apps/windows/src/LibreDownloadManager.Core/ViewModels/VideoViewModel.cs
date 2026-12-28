using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>The video or playlist on a page that is about to be added, and how it is wanted.</summary>
[SuppressMessage("Design", "CA1001", Justification = "Every token source is cancelled, and none has a timer.")]
public sealed class VideoViewModel : Observable
{
    private enum Stage
    {
        Nothing,
        /// <summary>A page that may have a video. Asking takes seconds, so the user decides.</summary>
        Offered,
        Looking,
        NeedsTools,
        Failed,
        Ready,
    }

    private readonly IEngine engine;
    private readonly MediaSettings settings;
    private CancellationTokenSource looking = new();
    private Stage stage;
    private string url = "";
    private string problem = "";
    private MediaPreview? preview;
    private IReadOnlyList<VideoQuality> choices = [];
    private int quality;
    private bool playsEverywhere;
    private Task look = Task.CompletedTask;

    public VideoViewModel(IEngine engine, MediaSettings settings, MediaToolsViewModel tools)
    {
        this.engine = engine;
        this.settings = settings;
        Tools = tools;
        playsEverywhere = settings.Format == MediaFormat.Compatible;
        tools.Arrived += () =>
        {
            // With FFmpeg, the same page has more to choose from.
            if (stage is Stage.NeedsTools or Stage.Ready && url.Length > 0)
            {
                _ = LookAsync(url);
            }
        };
        Entries.ChoiceChanged += () => Changed?.Invoke();
        Subtitles.ChoiceChanged += () => Notify(nameof(SubtitlesLabel));
    }

    /// <summary>There is something else to add now.</summary>
    public event Action? Changed;

    public MediaToolsViewModel Tools { get; }
    public ChoicesViewModel Subtitles { get; } = new("language", "languages");
    /// <summary>Of a playlist or channel.</summary>
    public ChoicesViewModel Entries { get; } = new("video", "videos");
    /// <summary>Names for a list to choose from.</summary>
    public ObservableCollection<string> Qualities { get; private set; } = [];

    public bool IsOffered => stage == Stage.Offered;
    public bool IsLooking => stage == Stage.Looking;
    public bool NeedsTools => stage == Stage.NeedsTools;
    public bool HasFailed => stage == Stage.Failed;
    public bool IsReady => stage == Stage.Ready;
    /// <summary>The link leads to a video as far as anybody knows, not to a file.</summary>
    public bool IsWanted => stage is Stage.Looking or Stage.NeedsTools or Stage.Ready;
    public bool IsList => IsReady && Entries.HasAny;

    public string Problem => problem;
    public string Title => preview?.Title ?? "";

    /// <summary>"Blender · YouTube · 10 min 35 s"</summary>
    public string Byline => preview is null ? "" : Format.Unbroken(string.Join(" · ", new[]
    {
        preview.Author, preview.Site,
        preview.Entries.Count > 0 ? Format.Count(preview.Entries.Count, "video", "videos")
            : preview.IsLive ? "Live"
            : preview.Duration is { } seconds ? Format.Duration(seconds) : "",
    }.Where(part => part.Length > 0)));

    public bool IsLive => preview?.IsLive == true;

    /// <summary>A picture file, or null.</summary>
    public byte[]? Thumbnail { get; private set; }

    public int QualityIndex
    {
        get => quality;
        set
        {
            // A list that gets new items reports that nothing is chosen.
            if (value >= 0 && Set(ref quality, value))
            {
                Notify(nameof(HasPicture));
                Notify(nameof(OffersSubtitles));
            }
        }
    }

    /// <summary>Otherwise there is nothing that could be MP4 or have subtitles.</summary>
    public bool HasPicture => Quality?.HasPicture == true;

    public bool OffersSubtitles => HasPicture && Subtitles.HasAny;

    /// <summary>"Subtitles: English, German"</summary>
    public string SubtitlesLabel => Subtitles.ChosenCount == 0
        ? "Subtitles: none"
        : $"Subtitles: {string.Join(", ", Subtitles.Rows.Where(row => row.IsChosen).Select(row => row.Name))}";

    /// <summary>MP4 instead of what is best.</summary>
    public bool PlaysEverywhere { get => playsEverywhere; set => Set(ref playsEverywhere, value); }

    private VideoQuality? Quality => QualityIndex < choices.Count ? choices[QualityIndex] : null;

    /// <summary>What a video gets that nobody has looked at.</summary>
    public static MediaRequest Usual(MediaSettings settings) => new()
    {
        Format = settings.Format, MaxHeight = settings.MaxHeight, Subtitles = settings.Subtitles,
    };

    public void Clear()
    {
        looking.Cancel();
        url = "";
        Enter(Stage.Nothing);
    }

    public void Offer(string page)
    {
        looking.Cancel();
        url = page;
        Enter(Stage.Offered);
    }

    public Task LookAsync() => LookAsync(url);

    public Task LookAsync(string page) => look = FindAsync(page);

    /// <summary>Ends when it is known what is there, or when nobody wants to know any more.</summary>
    public async Task SettledAsync()
    {
        for (var current = Task.CompletedTask; current != look;)
        {
            current = look;
            await current;
        }
    }

    private async Task FindAsync(string page)
    {
        await looking.CancelAsync();
        looking = new CancellationTokenSource();
        var cancellation = looking.Token;
        url = page;
        Enter(Stage.Looking);
        try
        {
            var found = await engine.AskAsync(Methods.InspectMedia, new PageParams(page), cancellation);
            cancellation.ThrowIfCancellationRequested();
            Show(found);
        }
        catch (OperationCanceledException)
        {
            // Something else is wanted now, and shows its own state.
        }
        catch (EngineException refusal)
        {
            if (cancellation.IsCancellationRequested)
            {
                return;
            }
            if (refusal.Code == ErrorCodes.NeedsTools)
            {
                NeedTools();
                return;
            }
            var saysHow = refusal.Message.Contains("browser", StringComparison.OrdinalIgnoreCase);
            Enter(Stage.Failed, refusal.Code == ErrorCodes.NeedsLogin && !saysHow
                ? $"{refusal.Message}. Open the page in the browser and use the button of the extension there."
                : refusal.Message);
        }
    }

    /// <summary>The engine has refused a video because its programs are missing.</summary>
    public void NeedTools()
    {
        Enter(Stage.NeedsTools);
        _ = Tools.LoadAsync();
    }

    /// <summary>The other videos of the list were added.</summary>
    internal void Keep(IReadOnlySet<string> urls)
    {
        foreach (var row in Entries.Rows.Where(row => row.IsChosen && !urls.Contains(preview!.Entries[row.Position].Url)).ToList())
        {
            Entries.Choose(row, false);
        }
    }

    /// <summary>Ends the search, because the form closes.</summary>
    public void Close()
    {
        looking.Cancel();
        Tools.Close();
    }

    /// <summary>
    /// The videos to add with a name for each. Without a preview, it is the page itself, with what the
    /// settings say.
    /// </summary>
    public IReadOnlyList<(string Name, AddRequest Request)> Requests(AddRequest common)
    {
        if (preview is null || Quality is not { } chosen)
        {
            return [(url, common with { Url = url, Media = Usual(settings) })];
        }
        var media = new MediaRequest
        {
            Format = chosen.HasPicture && PlaysEverywhere ? MediaFormat.Compatible : chosen.Format,
            MaxHeight = chosen.MaxHeight,
            Subtitles = !chosen.HasPicture ? []
                : IsList && !Subtitles.HasAny ? settings.Subtitles
                : [.. Subtitles.Chosen.Select(position => preview.Subtitles[position].Language)],
        };
        return IsList
            ? [.. Entries.Chosen.Select(position => preview.Entries[position]).Select(entry => (
                entry.Title.Length > 0 ? entry.Title : entry.Url,
                common with { Url = entry.Url, Media = media, Folder = preview.Title.Length > 0 ? preview.Title : null }))]
            : [(preview.Title.Length > 0 ? preview.Title : url,
                common with { Url = preview.Url.Length > 0 ? preview.Url : url, Media = media })];
    }

    private void Show(MediaPreview found)
    {
        preview = found;
        Thumbnail = Decode(found.Thumbnail);
        choices = VideoQuality.Of(found);
        Qualities = new ObservableCollection<string>(choices.Select(choice => choice.Label));
        quality = VideoQuality.IndexOf(choices, settings.Format, settings.MaxHeight);
        Subtitles.Show(
            found.Subtitles.Select(subtitle => (
                subtitle.Name.Length > 0 ? subtitle.Name : subtitle.Language,
                subtitle.IsAutomatic ? "written by a program" : "")),
            position => settings.Subtitles.Contains(found.Subtitles[position].Language));
        Entries.Show(
            found.Entries.Select(entry => (
                entry.Title.Length > 0 ? entry.Title : entry.Url,
                entry.Duration is { } seconds ? Format.Unbroken(Format.Duration(seconds)) : "")),
            _ => true);
        Enter(Stage.Ready);
        _ = Tools.LoadAsync();
    }

    private void Enter(Stage next, string problem = "")
    {
        stage = next;
        this.problem = problem;
        if (next != Stage.Ready)
        {
            preview = null;
            Thumbnail = null;
            Entries.Clear();
            Subtitles.Clear();
        }
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(IsOffered), nameof(IsLooking), nameof(NeedsTools), nameof(HasFailed), nameof(IsReady),
            nameof(IsList), nameof(Problem), nameof(Title), nameof(Byline), nameof(IsLive), nameof(Thumbnail),
            nameof(Qualities), nameof(QualityIndex), nameof(HasPicture), nameof(OffersSubtitles), nameof(SubtitlesLabel),
        ])
        {
            Notify(name);
        }
        Changed?.Invoke();
    }

    /// <summary>It comes from a stranger, so it may be anything.</summary>
    private static byte[]? Decode(string? base64)
    {
        if (string.IsNullOrEmpty(base64))
        {
            return null;
        }
        var picture = new byte[base64.Length / 4 * 3 + 3];
        return Convert.TryFromBase64String(base64, picture, out var length) && length > 0 ? picture[..length] : null;
    }
}
