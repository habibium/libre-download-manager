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
    private Settings saved;
    private Settings shown;
    private SettingsPatch unsent = new();
    private int requests;
    private int changes;

    public SettingsViewModel(IEngine engine, IShell shell, Settings settings)
    {
        this.engine = engine;
        this.shell = shell;
        saved = shown = settings;
        SpeedLimit.Load(settings.SpeedLimit);
        SpeedLimit.Changed += () =>
        {
            shown = shown with { SpeedLimit = SpeedLimit.Value };
            Change(unsent with { SpeedLimit = SpeedLimit.Value });
        };
        UploadLimit.Load(settings.UploadLimit);
        UploadLimit.Changed += () =>
        {
            shown = shown with { UploadLimit = UploadLimit.Value };
            Change(unsent with { UploadLimit = UploadLimit.Value });
        };
    }

    public SpeedLimitViewModel SpeedLimit { get; } = new();
    /// <summary>Of what torrents send to others.</summary>
    public SpeedLimitViewModel UploadLimit { get; } = new();

    public string DownloadFolder => shown.DownloadDir;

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

    public bool UseMirrors
    {
        get => shown.UseMirrors;
        set
        {
            if (value != shown.UseMirrors)
            {
                shown = shown with { UseMirrors = value };
                Notify(nameof(UseMirrors));
                Change(unsent with { UseMirrors = value });
            }
        }
    }

    /// <summary>One address per line.</summary>
    public string GithubProxies
    {
        get => string.Join('\n', shown.GithubProxies);
        set
        {
            Sequence<string> proxies = [.. Links.Lines(value)];
            if (!proxies.Equals(shown.GithubProxies))
            {
                shown = shown with { GithubProxies = proxies };
                Change(unsent with { GithubProxies = proxies });
            }
        }
    }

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
        set
        {
            if (value != shown.TorrentUpnp)
            {
                shown = shown with { TorrentUpnp = value };
                Notify(nameof(TorrentUpnp));
                Change(unsent with { TorrentUpnp = value });
            }
        }
    }

    public static string ExtensionFolder => Path.Combine(AppContext.BaseDirectory, "extension");

    public async Task PickFolderAsync()
    {
        if (await shell.PickFolderAsync(DownloadFolder) is not { } path)
        {
            return;
        }
        shown = shown with { DownloadDir = path };
        Notify(nameof(DownloadFolder));
        Change(unsent with { DownloadDir = path });
    }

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
        SpeedLimit.Load(settings.SpeedLimit);
        UploadLimit.Load(settings.UploadLimit);
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(DownloadFolder), nameof(MaxConcurrent), nameof(Connections), nameof(MaxRetries),
            nameof(UseMirrors), nameof(GithubProxies), nameof(SeedRatio), nameof(TorrentPort), nameof(TorrentUpnp),
        ])
        {
            Notify(name);
        }
    }

    /// <summary>Sends what has not been sent yet, because the page or the window closes.</summary>
    public async Task FlushAsync()
    {
        SpeedLimit.Commit();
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

    private void SetNumber(
        double value, uint current, uint lowest, uint highest,
        Func<uint, (Settings, SettingsPatch)> apply, [CallerMemberName] string name = "")
    {
        var number = NumberField.Read(value, current, lowest, highest);
        if (number != current)
        {
            (shown, var patch) = apply(number);
            Change(patch);
        }
        if (number != value)
        {
            Notify(name);
        }
    }

    private async void Change(SettingsPatch patch)
    {
        unsent = patch;
        var change = ++changes;
        await Task.Delay(Settle);
        if (change == changes)
        {
            await FlushAsync();
        }
    }
}
