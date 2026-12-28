using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Everything that a web page leads to, to choose from.</summary>
[SuppressMessage("Design", "CA1001", Justification = "Every token source is cancelled, and none has a timer.")]
public sealed class PageLinksViewModel : AddingViewModel
{
    /// <summary>A part of the links, by what they lead to.</summary>
    private sealed record Kind(string Name, Func<Link, bool> Holds);

    private readonly IShell shell;
    private readonly Settings settings;
    private CancellationTokenSource looking = new();
    private string address = "";
    private bool isLooking;
    private bool hasLooked;
    private string problem = "";
    /// <summary>Where <see cref="links"/> are from, even if the address was changed since.</summary>
    private string source = "";
    private IReadOnlyList<Link> links = [];
    private IReadOnlyList<Kind> kinds = [];
    private int kind;
    private string search = "";
    private string? folder;
    private string subfolder = "";

    public PageLinksViewModel(IEngine engine, IShell shell, Settings settings) : base(engine)
    {
        this.shell = shell;
        this.settings = settings;
        Choices.ChoiceChanged += Refresh;
    }

    public ChoicesViewModel Choices { get; } = new("link", "links");
    /// <summary>"All files 50", "Videos 10" and so on, only those that the page has.</summary>
    public ObservableCollection<string> Kinds { get; private set; } = [];

    public string Address
    {
        get => address;
        set
        {
            if (Set(ref address, value))
            {
                Refresh();
            }
        }
    }

    public bool CanLook => !IsLooking && CanEdit && Page is not null;

    public bool IsLooking
    {
        get => isLooking;
        private set
        {
            if (Set(ref isLooking, value))
            {
                Refresh();
            }
        }
    }

    public string Problem => problem;
    public bool HasProblem => problem.Length > 0;
    public bool HasLinks => links.Count > 0;
    /// <summary>The page is there, but leads nowhere.</summary>
    public bool IsEmpty => hasLooked && !HasLinks;
    public bool HasNoMatch => HasLinks && Choices.Rows.Count == 0;

    public int KindIndex
    {
        get => kind;
        set
        {
            if (value >= 0 && Set(ref kind, value))
            {
                Filter();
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
                Filter();
            }
        }
    }

    public string Folder => folder ?? settings.DownloadDir;

    /// <summary>Below <see cref="Folder"/>, at first with the name of the page. Without a name, there is none.</summary>
    public string Subfolder { get => subfolder; set => Set(ref subfolder, value); }

    public override bool CanSubmit => !IsBusy && Choices.ChosenCount > 0;

    public string SubmitLabel => Choices.ChosenCount == 0
        ? "Add"
        : $"Add {Format.Count(Choices.ChosenCount, "download", "downloads")}";

    /// <summary>What was typed, with the usual beginning if it is missing. An FTP folder counts as a page.</summary>
    private string? Page
    {
        get
        {
            var typed = Address.Trim();
            return Links.IsFileLink(typed) ? typed
                : typed.Contains('.') && Links.IsWebLink($"https://{typed}") && !typed.Contains("://", StringComparison.Ordinal) ? $"https://{typed}"
                : null;
        }
    }

    /// <summary>Takes a page from the clipboard. Returns whether it did.</summary>
    public bool Suggest(string clipboard)
    {
        if (Address.Length > 0 || !Links.IsWebLink(clipboard.Trim()))
        {
            return false;
        }
        Address = clipboard.Trim();
        return true;
    }

    public async Task LookAsync()
    {
        if (Page is not { } page)
        {
            return;
        }
        await looking.CancelAsync();
        looking = new CancellationTokenSource();
        var cancellation = looking.Token;
        Forget();
        Show(new PageLinks());
        (hasLooked, problem) = (false, "");
        IsLooking = true;
        try
        {
            var found = await Engine.AskAsync(Methods.PageLinks, new PageParams(page), cancellation);
            cancellation.ThrowIfCancellationRequested();
            Show(found);
            source = page;
            Subfolder = found.Title.Length > 0 ? found.Title : Links.HostOf(page);
            hasLooked = true;
        }
        catch (OperationCanceledException)
        {
            return;
        }
        catch (EngineException refusal)
        {
            if (cancellation.IsCancellationRequested)
            {
                return;
            }
            problem = refusal.Message;
        }
        IsLooking = false;
    }

    public async Task PickFolderAsync()
    {
        if (await shell.PickFolderAsync(Folder) is { } chosen)
        {
            folder = chosen;
            Notify(nameof(Folder));
        }
    }

    protected override void StopLooking() => looking.Cancel();

    protected override Task<IReadOnlyList<Item>?> ItemsAsync()
    {
        var common = new AddRequest
        {
            Directory = folder,
            Folder = Subfolder.Trim() is { Length: > 0 } name ? name : null,
        };
        return Task.FromResult<IReadOnlyList<Item>?>(
        [
            .. Choices.Chosen.Select(position => links[position]).Select(link => new Item(NameOf(link), common with
            {
                Url = link.Url,
                Referrer = link.Kind == LinkKind.Torrent ? null : source,
                Media = link.Kind == LinkKind.Media ? VideoViewModel.Usual(settings.Media) : null,
            })),
        ]);
    }

    protected override void Keep(IReadOnlyList<Item> rest)
    {
        var urls = rest.Select(item => item.Request.Url).ToHashSet();
        Show(links, position => urls.Contains(links[position].Url));
        Filter();
    }

    private void Show(PageLinks page)
    {
        links = page.Links;
        Show(links, _ => false);
        kinds = [.. KindsOf(settings.Categories).Where(kind => links.Any(kind.Holds))];
        Kinds = [.. kinds.Select(kind => $"{kind.Name} {links.Count(kind.Holds):N0}")];
        kind = 0;
        Notify(nameof(Kinds));
        Notify(nameof(KindIndex));
        Set(ref search, "", nameof(Search));
        Filter();
    }

    private void Show(IReadOnlyList<Link> links, Func<int, bool> isChosen) =>
        Choices.Show(links.Select(link => (NameOf(link), Describe(link))), isChosen);

    private static IEnumerable<Kind> KindsOf(IEnumerable<Category> categories) =>
    [
        new("All files", link => link.Kind != LinkKind.Page),
        .. categories.Select(category => new Kind(
            category.Name, link => link.Category == category.Id && link.Kind is not (LinkKind.Page or LinkKind.Media))),
        new("Videos on other pages", link => link.Kind == LinkKind.Media),
        new("Torrents", link => link.Kind == LinkKind.Torrent),
        new("Other files", link => link is { Kind: LinkKind.File, Category: null }),
        new("Web pages", link => link.Kind == LinkKind.Page),
    ];

    private static string NameOf(Link link) =>
        link.Filename is { Length: > 0 } filename ? filename : link.Label.Length > 0 ? link.Label : Links.WithoutPassword(link.Url);

    /// <summary>What the page calls it, and where it leads.</summary>
    private static string Describe(Link link) =>
        link.Label.Length > 0 && link.Label != NameOf(link) ? $"{link.Label} · {Links.HostOf(link.Url)}" : Links.WithoutPassword(link.Url);

    private void Filter()
    {
        var wanted = Search.Trim();
        var holds = kind < kinds.Count ? kinds[kind].Holds : _ => true;
        Choices.Filter(row => holds(links[row.Position])
            && (row.Name.Contains(wanted, StringComparison.OrdinalIgnoreCase)
                || row.Detail.Contains(wanted, StringComparison.OrdinalIgnoreCase)));
        Refresh();
    }

    private void Refresh()
    {
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(CanLook), nameof(Problem), nameof(HasProblem), nameof(HasLinks), nameof(IsEmpty), nameof(HasNoMatch),
            nameof(CanSubmit), nameof(SubmitLabel),
        ])
        {
            Notify(name);
        }
    }
}
