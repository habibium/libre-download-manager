using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

public class SettingsViewModelTests
{
    private static readonly Settings Initial = new() { DownloadDir = "/downloads" };

    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly SettingsViewModel view;

    public SettingsViewModelTests()
    {
        engine.Answer = (_, patch) => Task.FromResult<object>(Initial with
        {
            MaxConcurrent = ((SettingsPatch)patch!).MaxConcurrent ?? Initial.MaxConcurrent,
            SpeedLimit = ((SettingsPatch)patch).SpeedLimit ?? Initial.SpeedLimit,
        });
        view = new SettingsViewModel(engine, shell, Initial);
    }

    [Fact]
    public async Task A_series_of_clicks_becomes_one_update()
    {
        view.MaxConcurrent = 4;
        view.MaxConcurrent = 5;
        view.Connections = 16;
        await Eventually.True(() => engine.Calls.Count > 0);
        await Task.Delay(300, TestContext.Current.CancellationToken);
        Assert.Equal([("settings.update", new SettingsPatch { MaxConcurrent = 5, Connections = 16 })], engine.Calls);
    }

    [Fact]
    public async Task Changes_from_elsewhere_do_not_undo_own_ones_on_their_way()
    {
        view.MaxConcurrent = 5;
        view.Load(Initial with { MaxConcurrent = 9 });
        Assert.Equal(5, view.MaxConcurrent);
        await view.FlushAsync();
        Assert.Equal(5, view.MaxConcurrent);
        view.Load(Initial with { MaxConcurrent = 9 });
        Assert.Equal(9, view.MaxConcurrent);
        Assert.Single(engine.Calls);
    }

    [Fact]
    public async Task A_refused_change_is_taken_back()
    {
        engine.Answer = (_, _) => throw FakeEngine.Refusal("cannot save to this folder");
        shell.Folder = "/nowhere";
        await view.PickFolderAsync();
        await view.FlushAsync();
        Assert.Equal("/downloads", view.DownloadFolder);
        Assert.Equal(["Cannot save to this folder"], shell.Messages);
    }

    [Fact]
    public async Task Closing_sends_a_limit_that_was_typed_but_not_confirmed()
    {
        view.SpeedLimit.IsLimited = true;
        view.SpeedLimit.Text = "2.5";
        await view.FlushAsync();
        Assert.Equal([("settings.update", new SettingsPatch { SpeedLimit = 2_500_000 })], engine.Calls);
        await view.FlushAsync();
        Assert.Single(engine.Calls);
    }

    [Fact]
    public void Loading_a_limit_is_no_change()
    {
        view.Load(Initial with { SpeedLimit = 300_000 });
        Assert.Equal((true, "300.0 kB/s", 300_000UL), (view.SpeedLimit.IsLimited, view.SpeedLimit.Text, view.SpeedLimit.Value));
        view.Load(Initial);
        Assert.Equal((false, "300.0 kB/s", 0UL), (view.SpeedLimit.IsLimited, view.SpeedLimit.Text, view.SpeedLimit.Value));
        Assert.Empty(engine.Calls);
    }

    [Fact]
    public void A_limit_that_makes_no_sense_is_put_back()
    {
        view.SpeedLimit.Text = "fast";
        view.SpeedLimit.Commit();
        Assert.Equal("1.0 MB/s", view.SpeedLimit.Text);
    }

    [Fact]
    public void Fields_never_leave_their_range()
    {
        view.MaxRetries = double.NaN;
        Assert.Equal(8, view.MaxRetries);
        view.MaxRetries = 1000;
        Assert.Equal(Settings.MaxRetryAttempts, view.MaxRetries);
    }

    [Fact]
    public async Task Proxies_are_edited_as_lines()
    {
        view.Load(Initial with { GithubProxies = ["https://a.test", "https://b.test"] });
        Assert.Equal("https://a.test\nhttps://b.test", view.GithubProxies);
        view.GithubProxies = "https://a.test\r https://b.test \r";
        view.GithubProxies = "https://a.test";
        await view.FlushAsync();
        var patch = Assert.IsType<SettingsPatch>(Assert.Single(engine.Calls).Params);
        Assert.Equal(["https://a.test"], patch.GithubProxies!);
    }

    [Fact]
    public async Task Switches_and_ports_are_sent_as_well()
    {
        view.UseMirrors = false;
        view.TorrentUpnp = true;
        view.TorrentPort = 99_999;
        view.SeedRatio = 150;
        view.UploadLimit.IsLimited = true;
        await view.FlushAsync();
        Assert.Equal(
            new SettingsPatch { UseMirrors = false, TorrentUpnp = true, TorrentPort = 65_535, SeedRatio = 150, UploadLimit = 1_000_000 },
            engine.Calls[0].Params);
    }
}
