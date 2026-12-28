using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

public sealed class SettingsViewModelTests : IDisposable
{
    private static readonly Settings Initial = new() { DownloadDir = "/downloads" };

    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly string folder = Directory.CreateTempSubdirectory("ldm-").FullName;
    private readonly AppMemory memory;
    private readonly SettingsViewModel view;

    public SettingsViewModelTests()
    {
        engine.Answer = (_, patch) => Task.FromResult<object>(Initial with
        {
            MaxConcurrent = ((SettingsPatch)patch!).MaxConcurrent ?? Initial.MaxConcurrent,
            SpeedLimit = ((SettingsPatch)patch).SpeedLimit ?? Initial.SpeedLimit,
        });
        memory = AppMemory.Open(folder);
        view = new SettingsViewModel(engine, shell, Initial, memory);
    }

    public void Dispose() => Directory.Delete(folder, recursive: true);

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

    private SettingsPatch Sent => Assert.IsType<SettingsPatch>(engine.Calls[^1].Params);

    [Fact]
    public async Task Videos_have_a_quality_and_a_format()
    {
        Assert.Equal(("Best", 0), (view.VideoQualities[0], view.VideoQualityIndex));
        view.PlaysEverywhere = true;
        view.VideoQualityIndex = view.VideoQualities.IndexOf("1080p");
        view.SubtitleLanguages = "en,de; en";
        await view.FlushAsync();
        Assert.Equal(new MediaSettings { Format = MediaFormat.Compatible, MaxHeight = 1080, Subtitles = ["en", "de"] }, Sent.Media);
        view.VideoQualityIndex = view.VideoQualities.IndexOf("Sound only as MP3");
        Assert.False(view.HasPicture);
        await view.FlushAsync();
        Assert.Equal((MediaFormat.Mp3, null), (Sent.Media!.Format, Sent.Media.MaxHeight));
        // Somebody has set an unusual height elsewhere.
        view.Load(Initial with { Media = new MediaSettings { MaxHeight = 900 } });
        Assert.Equal("900p", view.VideoQualities[view.VideoQualityIndex]);
    }

    [Fact]
    public async Task A_proxy_of_ones_own_counts_once_it_has_an_address()
    {
        view.ProxyIndex = 2;
        Assert.True(view.HasOwnProxy);
        view.ProxyAddress = "";
        view.ProxyUsername = "me";
        await view.FlushAsync();
        Assert.Empty(engine.Calls);
        Assert.Equal("me", view.ProxyUsername);
        view.ProxyAddress = " socks5://me:topsecret@proxy.test:1080 ";
        view.ProxyBypass = "a.test\rb.test";
        await view.FlushAsync();
        Assert.Equal(
            new ProxySettings { Mode = ProxyMode.Manual, Url = "socks5://me:topsecret@proxy.test:1080", Bypass = ["a.test", "b.test"] }, Sent.Proxy);
        Assert.DoesNotContain("topsecret", Sent.ToString(), StringComparison.Ordinal);
        Assert.DoesNotContain("topsecret", new LoginParams("a.test", "me", "topsecret").ToString(), StringComparison.Ordinal);
        view.Load(Initial with { Proxy = Sent.Proxy! });
        view.ProxyIndex = 1;
        await view.FlushAsync();
        Assert.Equal((ProxyMode.None, "socks5://me:topsecret@proxy.test:1080"), (Sent.Proxy!.Mode, Sent.Proxy.Url));
    }

    [Fact]
    public async Task The_password_of_a_proxy_has_a_field_of_its_own()
    {
        view.Load(Initial with { Proxy = new ProxySettings { Mode = ProxyMode.Manual, Url = "http://ada:p%40ss%3Aword@proxy.test:3128" } });
        Assert.Equal(
            ("http://proxy.test:3128", "ada", "p@ss:word"), (view.ProxyAddress, view.ProxyUsername, view.ProxyPassword));
        view.ProxyPassword = "/new";
        await view.FlushAsync();
        Assert.Equal("http://ada:%2Fnew@proxy.test:3128", Sent.Proxy!.Url);
    }

    [Theory]
    [InlineData("socks5://proxy.test:1080", "socks5://proxy.test:1080", "", "")]
    [InlineData("http://ada@proxy.test", "http://proxy.test", "ada", "")]
    [InlineData("ada:x@proxy.test/a@b", "proxy.test/a@b", "ada", "x")]
    [InlineData("", "", "", "")]
    public void An_address_is_taken_apart_and_put_together(string url, string address, string username, string password)
    {
        var parts = ProxyParts.Of(url);
        Assert.Equal(new ProxyParts(address, username, password), parts);
        Assert.Equal(url, parts.Url);
        Assert.DoesNotContain("x@", parts.ToString(), StringComparison.Ordinal);
    }

    [Fact]
    public async Task Categories_are_edited_in_a_dialog_and_removed_with_a_way_back()
    {
        view.Load(Initial with { Categories = [new Category { Id = "video", Name = "Videos", Folder = "Videos", Extensions = ["mp4"] }] });
        shell.Category = draft =>
        {
            Assert.True(draft.IsNew && !draft.CanSave);
            draft.Name = "Fonts";
            draft.Extensions = "*.TTF, .otf woff ttf";
            Assert.True(draft.CanSave);
        };
        await view.AddCategoryAsync();
        Assert.Equal(["Videos", "Fonts"], view.Categories.Select(category => category.Name));
        Assert.Equal(["ttf", "otf", "woff"], view.Categories[1].Extensions);
        Assert.Equal("Fonts", view.Categories[1].Folder);
        shell.Category = draft => draft.Name = "Films";
        await view.EditCategoryAsync(view.Categories[0]);
        Assert.Equal(("video", "Films"), (view.Categories[0].Id, view.Categories[0].Name));
        view.RemoveCategory(view.Categories[0]);
        Assert.Single(view.Categories);
        shell.Notices[^1]!.Run!();
        Assert.Equal(2, view.Categories.Count);
        await view.FlushAsync();
        Assert.Equal(2, Sent.Categories!.Count);
    }

    [Fact]
    public async Task Logins_are_kept_by_the_engine()
    {
        engine.Answer = (method, parameters) => Task.FromResult<object>(
            method == "logins.set" ? new Login[] { new("files.example.org:8443", "me") } : Array.Empty<Login>());
        await view.LoadMoreAsync();
        Assert.False(view.HasLogins);
        shell.Login = draft =>
        {
            draft.Host = " https://Files.example.org:8443/private/";
            draft.Username = "me";
            draft.Password = "topsecret";
        };
        await view.AddLoginAsync();
        Assert.Equal(("logins.set", new LoginParams("https://Files.example.org:8443/private/", "me", "topsecret")), engine.Calls[^1]);
        Assert.True(view.HasLogins);
        await view.RemoveLoginAsync(view.Logins[0]);
        Assert.Equal(("logins.remove", new HostParams("files.example.org:8443")), engine.Calls[^1]);
    }

    [Fact]
    public async Task Everything_else_is_sent_as_well()
    {
        view.SortIntoFolders = view.StartAtLogin = view.Unpack = view.DeleteUnpacked = view.SlowNow = view.ExtraTrackers = true;
        view.KeepAwake = false;
        view.SlowHours.IsOn = true;
        view.DownloadHours.From = TimeSpan.FromHours(2);
        view.SlowLimit.Text = "300k";
        view.TrackerLists = "https://a.test/list";
        shell.Program = @"C:\Program Files\scan.exe";
        await view.PickProgramAsync();
        Assert.Equal("\"C:\\Program Files\\scan.exe\" {file}", view.RunAfter);
        await view.FlushAsync();
        Assert.Equal(
            new SettingsPatch
            {
                SortIntoFolders = true, StartAtLogin = true, Unpack = true, DeleteUnpacked = true, SlowNow = true, ExtraTrackers = true,
                KeepAwake = false, SlowHours = new TimeWindow { IsOn = true }, DownloadHours = new TimeWindow { From = 120 },
                SlowLimit = 300_000, TrackerLists = ["https://a.test/list"], RunAfter = [@"C:\Program Files\scan.exe", "{file}"],
            },
            Sent);
        view.OffersClipboard = false;
        Assert.False(AppMemory.Open(folder).Memories.OffersClipboard);
    }
}
