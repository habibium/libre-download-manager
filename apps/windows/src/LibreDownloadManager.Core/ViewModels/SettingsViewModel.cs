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
    }

    public SpeedLimitViewModel SpeedLimit { get; } = new();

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

    public static string ExtensionFolder => Path.Combine(AppContext.BaseDirectory, "extension");

    public void PickFolder(string path)
    {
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
        Notify(nameof(DownloadFolder));
        Notify(nameof(MaxConcurrent));
        Notify(nameof(Connections));
        Notify(nameof(MaxRetries));
    }

    /// <summary>Sends what has not been sent yet, because the page or the window closes.</summary>
    public async Task FlushAsync()
    {
        SpeedLimit.Commit();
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
            shell.ShowMessage(error.Message);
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
