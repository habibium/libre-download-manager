using System.Collections.ObjectModel;
using System.Runtime.CompilerServices;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Changes take effect at once, without a button to save them.</summary>
public sealed class SettingsViewModel : Observable
{
    /// <summary>Turns a series of clicks on + into one update.</summary>
    private static readonly TimeSpan Settle = TimeSpan.FromMilliseconds(250);

    private readonly IEngine engine;
    private readonly IShell shell;
    private readonly AppMemory memory;
    private IReadOnlyList<VideoQuality> qualities = [];
    private Settings saved;
    private Settings shown;
    private SettingsPatch unsent = new();
    private bool wantsOwnProxy;
    /// <summary>As it is typed, also while it has no address yet.</summary>
    private ProxyParts proxy = new("", "", "");
    private int requests;
    private int changes;

    public SettingsViewModel(IEngine engine, IShell shell, Settings settings, AppMemory memory)
    {
        this.engine = engine;
        this.shell = shell;
        this.memory = memory;
        Tools = new MediaToolsViewModel(engine);
        saved = shown = settings;
        LoadParts();
        SpeedLimit.Changed += () => Apply(
            shown with { SpeedLimit = SpeedLimit.Value }, unsent with { SpeedLimit = SpeedLimit.Value });
        UploadLimit.Changed += () => Apply(
            shown with { UploadLimit = UploadLimit.Value }, unsent with { UploadLimit = UploadLimit.Value });
        SlowLimit.Changed += () => Apply(
            shown with { SlowLimit = SlowLimit.Value }, unsent with { SlowLimit = SlowLimit.Value });
        SlowHours.Changed += () => Apply(
            shown with { SlowHours = SlowHours.Value }, unsent with { SlowHours = SlowHours.Value });
        DownloadHours.Changed += () => Apply(
            shown with { DownloadHours = DownloadHours.Value }, unsent with { DownloadHours = DownloadHours.Value });
    }

    // General

    public string DownloadFolder => shown.DownloadDir;

    public bool SortIntoFolders
    {
        get => shown.SortIntoFolders;
        set => Set(value, shown.SortIntoFolders, on =>
            (shown with { SortIntoFolders = on }, unsent with { SortIntoFolders = on }));
    }

    public ObservableCollection<Category> Categories { get; } = [];

    public bool StartAtLogin
    {
        get => shown.StartAtLogin;
        set => Set(value, shown.StartAtLogin, on => (shown with { StartAtLogin = on }, unsent with { StartAtLogin = on }));
    }

    /// <summary>The app itself remembers this, because the engine knows no clipboard.</summary>
    public bool OffersClipboard
    {
        get => memory.Memories.OffersClipboard;
        set
        {
            if (value != OffersClipboard)
            {
                memory.Change(memories => memories with { OffersClipboard = value });
                Notify(nameof(OffersClipboard));
            }
        }
    }

    // Downloads

    public double MaxConcurrent
    {
        get => shown.MaxConcurrent;
        set => SetNumber(
            value, shown.MaxConcurrent, 1, Settings.MaxConcurrentDownloads,
            number => (shown with { MaxConcurrent = number }, unsent with { MaxConcurrent = number }));
    }

    public double Connections
    {
        get => shown.Connections;
        set => SetNumber(
            value, shown.Connections, 1, Settings.MaxConnections,
            number => (shown with { Connections = number }, unsent with { Connections = number }));
    }

    public double MaxRetries
    {
        get => shown.MaxRetries;
        set => SetNumber(
            value, shown.MaxRetries, 0, Settings.MaxRetryAttempts,
            number => (shown with { MaxRetries = number }, unsent with { MaxRetries = number }));
    }

    public bool KeepAwake
    {
        get => shown.KeepAwake;
        set => Set(value, shown.KeepAwake, on => (shown with { KeepAwake = on }, unsent with { KeepAwake = on }));
    }

    public bool Unpack
    {
        get => shown.Unpack;
        set => Set(value, shown.Unpack, on => (shown with { Unpack = on }, unsent with { Unpack = on }));
    }

    public bool DeleteUnpacked
    {
        get => shown.DeleteUnpacked;
        set => Set(value, shown.DeleteUnpacked, on =>
            (shown with { DeleteUnpacked = on }, unsent with { DeleteUnpacked = on }));
    }

    /// <summary>A program and its arguments, as in a terminal.</summary>
    public string RunAfter
    {
        get => CommandLine.Join(shown.RunAfter);
        set => Set([.. CommandLine.Split(value)], shown.RunAfter, parts =>
            (shown with { RunAfter = parts }, unsent with { RunAfter = parts }));
    }

    // Speed and times

    public SpeedLimitViewModel SpeedLimit { get; } = new();
    /// <summary>Always limited: that is what the slow mode is for.</summary>
    public SpeedLimitViewModel SlowLimit { get; } = new();
    public TimeWindowViewModel SlowHours { get; } = new();
    public TimeWindowViewModel DownloadHours { get; } = new();

    public bool SlowNow
    {
        get => shown.SlowNow;
        set => Set(value, shown.SlowNow, on => (shown with { SlowNow = on }, unsent with { SlowNow = on }));
    }

    // Videos

    public MediaToolsViewModel Tools { get; }
    public ObservableCollection<string> VideoQualities { get; private set; } = [];

    public int VideoQualityIndex
    {
        get => VideoQuality.IndexOf(qualities, shown.Media.Format, shown.Media.MaxHeight);
        set
        {
            if (value >= 0 && value != VideoQualityIndex)
            {
                var chosen = qualities[value];
                var format = chosen.HasPicture && PlaysEverywhere ? MediaFormat.Compatible : chosen.Format;
                Change(shown.Media with { Format = format, MaxHeight = chosen.MaxHeight });
                Notify(nameof(VideoQualityIndex));
                Notify(nameof(HasPicture));
            }
        }
    }

    public bool HasPicture => shown.Media.Format is MediaFormat.Best or MediaFormat.Compatible;

    public bool PlaysEverywhere
    {
        get => shown.Media.Format == MediaFormat.Compatible;
        set
        {
            if (HasPicture && value != PlaysEverywhere)
            {
                Change(shown.Media with { Format = value ? MediaFormat.Compatible : MediaFormat.Best });
                Notify(nameof(PlaysEverywhere));
            }
        }
    }

    /// <summary>Languages such as "en, de".</summary>
    public string SubtitleLanguages
    {
        get => string.Join(", ", shown.Media.Subtitles);
        set
        {
            Sequence<string> languages =
                [.. value.Split([' ', ',', ';'], StringSplitOptions.RemoveEmptyEntries).Distinct(StringComparer.OrdinalIgnoreCase)];
            if (!languages.Equals(shown.Media.Subtitles))
            {
                Change(shown.Media with { Subtitles = languages });
                Notify(nameof(SubtitleLanguages));
            }
        }
    }

    public bool UpdateTools
    {
        get => shown.Media.UpdateTools;
        set
        {
            if (value != UpdateTools)
            {
                Change(shown.Media with { UpdateTools = value });
                Notify(nameof(UpdateTools));
            }
        }
    }

    // Network

    /// <summary>In the order of <see cref="ProxyMode"/>.</summary>
    public int ProxyIndex
    {
        get => (int)(wantsOwnProxy ? ProxyMode.Manual : shown.Proxy.Mode);
        set
        {
            if (value < 0 || value == ProxyIndex)
            {
                return;
            }
            var mode = (ProxyMode)value;
            // Without an address, it is only a wish that the engine would refuse.
            wantsOwnProxy = mode == ProxyMode.Manual && shown.Proxy.Url.Length == 0;
            Notify(nameof(ProxyIndex));
            Notify(nameof(HasOwnProxy));
            if (!wantsOwnProxy)
            {
                Change(shown.Proxy with { Mode = mode });
            }
        }
    }

    public bool HasOwnProxy => ProxyIndex == (int)ProxyMode.Manual;

    /// <summary>Without name and password, which are taken out of a pasted one.</summary>
    public string ProxyAddress { get => proxy.Address; set => Change(proxy with { Address = value }); }
    public string ProxyUsername { get => proxy.Username; set => Change(proxy with { Username = value }); }
    public string ProxyPassword { get => proxy.Password; set => Change(proxy with { Password = value }); }

    private void Change(ProxyParts typed)
    {
        typed = typed.Sorted();
        if (typed == proxy)
        {
            return;
        }
        proxy = typed;
        Notify(nameof(ProxyAddress));
        Notify(nameof(ProxyUsername));
        Notify(nameof(ProxyPassword));
        var url = proxy.Url;
        if (url == shown.Proxy.Url || (url.Length == 0 && wantsOwnProxy))
        {
            return;
        }
        wantsOwnProxy = url.Length == 0;
        Change(shown.Proxy with { Url = url, Mode = url.Length > 0 ? ProxyMode.Manual : ProxyMode.System });
    }

    /// <summary>One name or address per line.</summary>
    public string ProxyBypass
    {
        get => string.Join('\n', shown.Proxy.Bypass);
        set
        {
            Sequence<string> names = [.. Links.Lines(value)];
            if (!names.Equals(shown.Proxy.Bypass))
            {
                Change(shown.Proxy with { Bypass = names });
            }
        }
    }

    public ObservableCollection<Login> Logins { get; } = [];
    public bool HasLogins => Logins.Count > 0;

    public bool UseMirrors
    {
        get => shown.UseMirrors;
        set => Set(value, shown.UseMirrors, on => (shown with { UseMirrors = on }, unsent with { UseMirrors = on }));
    }

    /// <summary>One address per line.</summary>
    public string GithubProxies
    {
        get => string.Join('\n', shown.GithubProxies);
        set => Set([.. Links.Lines(value)], shown.GithubProxies, proxies =>
            (shown with { GithubProxies = proxies }, unsent with { GithubProxies = proxies }));
    }

    // Torrents

    /// <summary>Of what torrents send to others.</summary>
    public SpeedLimitViewModel UploadLimit { get; } = new();

    public double SeedRatio
    {
        get => shown.SeedRatio;
        set => SetNumber(
            value, shown.SeedRatio, 0, Settings.MaxSeedRatio,
            number => (shown with { SeedRatio = number }, unsent with { SeedRatio = number }));
    }

    public double TorrentPort
    {
        get => shown.TorrentPort;
        set => SetNumber(
            value, shown.TorrentPort, 0, ushort.MaxValue,
            number => (shown with { TorrentPort = (ushort)number }, unsent with { TorrentPort = (ushort)number }));
    }

    public bool TorrentUpnp
    {
        get => shown.TorrentUpnp;
        set => Set(value, shown.TorrentUpnp, on => (shown with { TorrentUpnp = on }, unsent with { TorrentUpnp = on }));
    }

    public bool ExtraTrackers
    {
        get => shown.ExtraTrackers;
        set => Set(value, shown.ExtraTrackers, on =>
            (shown with { ExtraTrackers = on }, unsent with { ExtraTrackers = on }));
    }

    /// <summary>One address per line.</summary>
    public string TrackerLists
    {
        get => string.Join('\n', shown.TrackerLists);
        set => Set([.. Links.Lines(value)], shown.TrackerLists, lists =>
            (shown with { TrackerLists = lists }, unsent with { TrackerLists = lists }));
    }

    public static string ExtensionFolder => Path.Combine(AppContext.BaseDirectory, "extension");

    public async Task PickFolderAsync()
    {
        if (await shell.PickFolderAsync(DownloadFolder) is not { } path)
        {
            return;
        }
        Apply(shown with { DownloadDir = path }, unsent with { DownloadDir = path });
        Notify(nameof(DownloadFolder));
    }

    public async Task PickProgramAsync()
    {
        if (await shell.PickProgramAsync() is { } program)
        {
            RunAfter = CommandLine.Join([program, "{file}"]);
        }
    }

    // Categories

    public async Task AddCategoryAsync()
    {
        var draft = new CategoryDraft();
        if (await shell.EditCategoryAsync(draft))
        {
            Change([.. shown.Categories, draft.Value]);
        }
    }

    public async Task EditCategoryAsync(Category category)
    {
        var draft = new CategoryDraft(category);
        if (await shell.EditCategoryAsync(draft))
        {
            Change([.. shown.Categories.Select(other => other.Id == category.Id ? draft.Value : other)]);
        }
    }

    public void RemoveCategory(Category category)
    {
        var before = shown.Categories;
        Change([.. before.Where(other => other.Id != category.Id)]);
        shell.Show(new Notice($"“{category.Name}” removed. Its files stay where they are")
        {
            Action = "Undo",
            Run = () =>
            {
                Change(before);
                shell.Show(null);
            },
        });
    }

    // Logins

    /// <summary>What the page shows besides the settings themselves.</summary>
    public async Task LoadMoreAsync() => await Task.WhenAll(Tools.LoadAsync(), AskForLoginsAsync(Methods.Logins, new Empty()));

    public async Task AddLoginAsync()
    {
        var draft = new LoginDraft();
        if (await shell.EditLoginAsync(draft))
        {
            await AskForLoginsAsync(Methods.SetLogin, draft.Value);
        }
    }

    public Task RemoveLoginAsync(Login login) => AskForLoginsAsync(Methods.RemoveLogin, new HostParams(login.Host));

    private async Task AskForLoginsAsync<TParams>(Method<TParams, Login[]> method, TParams parameters)
    {
        try
        {
            var logins = await engine.CallAsync(method, parameters);
            Logins.Clear();
            foreach (var login in logins)
            {
                Logins.Add(login);
            }
            Notify(nameof(HasLogins));
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
        }
    }

    // Loading and saving

    /// <summary>
    /// Follows changes made elsewhere, but never while the user's own changes are on their way: the
    /// older value would jump back into the fields.
    /// </summary>
    public void Load(Settings settings)
    {
        saved = settings;
        if (requests > 0 || !unsent.IsEmpty || settings == shown)
        {
            return;
        }
        shown = settings;
        wantsOwnProxy = false;
        LoadParts();
        // Every property.
        Notify("");
    }

    /// <summary>Sends what has not been sent yet, because the page or the window closes.</summary>
    public async Task FlushAsync()
    {
        SpeedLimit.Commit();
        SlowLimit.Commit();
        UploadLimit.Commit();
        if (unsent.IsEmpty)
        {
            return;
        }
        var patch = unsent;
        unsent = new SettingsPatch();
        requests++;
        try
        {
            saved = await engine.CallAsync(Methods.UpdateSettings, patch);
        }
        catch (EngineException error)
        {
            shell.Show(new Notice(error.Message, IsError: true));
        }
        finally
        {
            requests--;
        }
        Load(saved);
    }

    /// <summary>What has objects of its own.</summary>
    private void LoadParts()
    {
        SpeedLimit.Load(shown.SpeedLimit);
        UploadLimit.Load(shown.UploadLimit);
        SlowLimit.Load(Math.Max(shown.SlowLimit, SpeedInput.Lowest));
        SlowHours.Load(shown.SlowHours);
        DownloadHours.Load(shown.DownloadHours);
        if (proxy.Url != shown.Proxy.Url)
        {
            proxy = ProxyParts.Of(shown.Proxy.Url);
        }
        var usual = VideoQuality.Usual(shown.Media.MaxHeight);
        if (!usual.SequenceEqual(qualities))
        {
            qualities = usual;
            VideoQualities = new ObservableCollection<string>(usual.Select(quality => quality.Label));
        }
        ShowCategories();
    }

    private void ShowCategories()
    {
        if (!Categories.SequenceEqual(shown.Categories))
        {
            Categories.Clear();
            foreach (var category in shown.Categories)
            {
                Categories.Add(category);
            }
        }
    }

    private void Change(Sequence<Category> categories)
    {
        Apply(shown with { Categories = categories }, unsent with { Categories = categories });
        ShowCategories();
    }

    private void Change(MediaSettings media) => Apply(shown with { Media = media }, unsent with { Media = media });

    private void Change(ProxySettings proxy) => Apply(shown with { Proxy = proxy }, unsent with { Proxy = proxy });

    private void Set<T>(
        T value, T current, Func<T, (Settings, SettingsPatch)> apply, [CallerMemberName] string name = "")
    {
        if (!EqualityComparer<T>.Default.Equals(value, current))
        {
            var (settings, patch) = apply(value);
            Apply(settings, patch);
            Notify(name);
        }
    }

    private void SetNumber(
        double value, uint current, uint lowest, uint highest,
        Func<uint, (Settings, SettingsPatch)> apply, [CallerMemberName] string name = "")
    {
        var number = NumberField.Read(value, current, lowest, highest);
        if (number != current)
        {
            var (settings, patch) = apply(number);
            Apply(settings, patch);
        }
        if (number != value)
        {
            Notify(name);
        }
    }

    private async void Apply(Settings settings, SettingsPatch patch)
    {
        shown = settings;
        unsent = patch;
        var change = ++changes;
        await Task.Delay(Settle);
        if (change == changes)
        {
            await FlushAsync();
        }
    }
}
