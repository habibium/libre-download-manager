using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

/// <summary>Whether everything that an engine can say gets through to the views, however unusual it is.</summary>
public class DemoTests
{
    private static readonly double[] Widths = [40, 280, 700, 1000];

    private static Task<TResult> Ask<TParams, TResult>(
        EngineClient client, Method<TParams, TResult> method, TParams parameters) =>
        client.CallAsync(method, parameters, TestContext.Current.CancellationToken);

    private static void Draw(string name, Figure? figure)
    {
        foreach (var width in figure is null ? [] : Widths)
        {
            var picture = figure!.Draw(width, new Svg.Ruler(), figure.Points > 0 ? figure.Points - 1 : null);
            Assert.DoesNotContain(picture.Layers, layer => layer.Data.Contains("NaN", StringComparison.Ordinal)
                || layer.Data.Contains('∞', StringComparison.Ordinal));
            Assert.NotEmpty(figure.Description);
            Svg.Save($"{name}-{width}", figure, width);
            for (var point = 0; point < figure.Points; point += Math.Max(figure.Points / 7, 1))
            {
                Assert.NotEmpty(figure.ReadoutOf(point).Spoken);
            }
        }
    }

    [Theory]
    [InlineData("everyday")]
    [InlineData("extreme")]
    [InlineData("many")]
    [InlineData("failed")]
    [InlineData("empty")]
    public async Task Shows_every_scene(string scene)
    {
        using var demo = new DemoEngine(scene);
        var downloads = await demo.DownloadsAsync();
        await using var client = await demo.ConnectAsync();
        Assert.Equal(scene == "empty", downloads.Count == 0);

        var statistics = new StatisticsViewModel(new FakeEngine(), () => downloads);
        statistics.Show(await Ask(client, Methods.Stats, new Empty()), DateTimeOffset.Now);
        Draw($"{scene}-all-speed", statistics.Speed);
        Draw($"{scene}-days", statistics.EachDay);

        var view = new DetailsViewModel(new FakeEngine(), new FakeShell());
        foreach (var info in downloads.TakeLast(20))
        {
            var row = new DownloadViewModel(info);
            Assert.NotEmpty(row.Spoken);
            Assert.NotEmpty(DownloadMenu.For([row]));
            view.Show(row);
            view.Take(await Ask(client, Methods.Details, new IdParams(info.Id)));
            Assert.NotEmpty(view.Headline);
            Assert.Equal(info.State == DownloadState.Failed, view.Remedies.Count > 0);
            Draw($"{scene}-{info.Id}-speed", view.Speed);
            Draw($"{scene}-{info.Id}-parts", view.Parts);
            Assert.All(view.Sources, source => Assert.NotEmpty(source.Spoken));
            Assert.All(view.Peers, peer => Assert.NotEmpty(peer.Spoken));
            Assert.All(view.Facts, fact => Assert.True(!fact.CanCopy || fact.CopyLabel.Length > 5));
        }
    }

    [Fact]
    public async Task Chooses_files_of_a_torrent()
    {
        using var demo = new DemoEngine("everyday");
        await using var client = await demo.ConnectAsync();
        var torrent = (await demo.DownloadsAsync())
            .First(info => info is { Kind: DownloadKind.Torrent, State: DownloadState.Downloading });
        var view = new DetailsViewModel(new FakeEngine(), new FakeShell());
        view.Show(new DownloadViewModel(torrent));
        view.Take(await Ask(client, Methods.Details, new IdParams(torrent.Id)));
        Assert.True(view.ShowsPeers && view.Files.HasSeveral && !view.Files.AreAllChosen);
        view.Files.ChooseAll();
        await Ask(client, Methods.SelectFiles, new SelectFilesParams(torrent.Id, view.Files.Chosen));
        view.Take(await Ask(client, Methods.Details, new IdParams(torrent.Id)));
        Assert.True(view.Files.AreAllChosen);

        var preview = await Ask(client, Methods.InspectTorrent, new InspectParams(Url: "magnet:?xt=urn:btih:00"));
        Assert.NotEmpty(preview.Files);
    }

    /// <summary>Every method that the first version did not have, with the types of this app.</summary>
    [Fact]
    public async Task Understands_all_answers_about_videos_links_and_plans()
    {
        using var demo = new DemoEngine("everyday");
        await using var client = await demo.ConnectAsync();

        var links = await Ask(client, Methods.ReadLinks, new TextParams(
            "https://a.test/[01-12].jpg https://youtu.be/x magnet:?xt=urn:btih:00 https://a.test/about"));
        Assert.Equal((15, "01.jpg", "picture"), (links.Length, links[0].Filename, links[0].Category));
        Assert.Equal([LinkKind.Media, LinkKind.Torrent, LinkKind.Page], links[^3..].Select(link => link.Kind));
        Assert.Equal(60, (await Ask(client, Methods.PageLinks, new PageParams("https://a.test"))).Links.Count);

        var tools = await Ask(client, Methods.MediaTools, new Empty());
        Assert.True(tools.IsSupported && tools.Tools.Count == 3);
        if (!tools.IsReady)
        {
            var refusal = await Assert.ThrowsAsync<EngineException>(() => Ask(client, Methods.InspectMedia, new PageParams("https://youtu.be/x")));
            Assert.Equal(ErrorCodes.NeedsTools, refusal.Code);
            Assert.NotNull((await Ask(client, Methods.InstallMediaTools, new Empty())).Progress);
            while (!(await Ask(client, Methods.MediaTools, new Empty())).IsReady)
            {
                await Task.Delay(200, TestContext.Current.CancellationToken);
            }
        }
        var video = await Ask(client, Methods.InspectMedia, new PageParams("https://youtu.be/x"));
        Assert.Equal((6, 3), (video.Qualities.Count, video.Subtitles.Count));
        Assert.NotEmpty((await Ask(client, Methods.InspectMedia, new PageParams("https://youtu.be/list"))).Entries);
        var added = await Ask(client, Methods.Add, new AddRequest { Url = video.Url, Media = VideoViewModel.Usual(new MediaSettings()) });
        Assert.Equal(DownloadKind.Media, added.Kind);
        Assert.NotEmpty((await Ask(client, Methods.Details, new IdParams(added.Id))).Media!.Quality);
        var known = await Assert.ThrowsAsync<EngineException>(
            () => Ask(client, Methods.Add, new AddRequest { Url = video.Url, IfKnown = IfKnown.Refuse }));
        Assert.Equal((ErrorCodes.Known, true), (known.Code, known.Known is not null));

        var plan = DateTimeOffset.UtcNow.AddHours(5).ToUnixTimeSeconds();
        Assert.Equal(plan, (await Ask(client, Methods.SetStartAt, new StartAtParams(added.Id, plan))).StartAt);
        Assert.Null((await Ask(client, Methods.SetStartAt, new StartAtParams(added.Id, null))).StartAt);
        Assert.Equal("new.mp4", (await Ask(client, Methods.Relocate, new RelocateParams(added.Id, "new.mp4"))).Filename);
        Assert.True((await Ask(client, Methods.AwaitLink, new AwaitLinkParams(added.Id, true))).AwaitsLink);
        Assert.Equal("https://a.test/n", (await Ask(client, Methods.Renew, new RenewParams(added.Id, "https://a.test/n"))).Url);
        Assert.NotNull((await Ask(client, Methods.Unpack, new IdParams(added.Id))).Unpacked);
        await Ask(client, Methods.Move, new MoveParams(added.Id, QueueMove.Earlier));

        Assert.Equal(2, (await Ask(client, Methods.Logins, new Empty())).Length);
        Assert.Contains(new Login("a.test", "me"), await Ask(client, Methods.SetLogin, new LoginParams("a.test", "me", "x")));
        Assert.Equal(2, (await Ask(client, Methods.RemoveLogin, new HostParams("a.test"))).Length);
        var status = await Ask(client, Methods.SetWhenDone, new WhenDoneParams(WhenDone.ShutDown));
        Assert.True(status is { WhenDone: WhenDone.ShutDown, WhenDoneAt: not null });
    }

    [Fact]
    public async Task Settings_come_back_as_they_were_sent()
    {
        using var demo = new DemoEngine("empty");
        await using var client = await demo.ConnectAsync();
        var patch = new SettingsPatch
        {
            Categories = [new Category { Id = "own-1", Name = "Fonts", Folder = "Fonts", Extensions = ["ttf", "otf"] }],
            Proxy = new ProxySettings { Mode = ProxyMode.Manual, Url = "http://proxy.test", Bypass = ["a.test"] },
            SlowHours = new TimeWindow { IsOn = true, Days = 3, From = 5, To = 6 },
            DownloadHours = new TimeWindow { IsOn = true },
            Media = new MediaSettings { Format = MediaFormat.Compatible, MaxHeight = 720, Subtitles = ["en"], UpdateTools = false },
            RunAfter = ["scan", "{file}"], TrackerLists = [], SlowNow = true, SlowLimit = 5, KeepAwake = false,
            StartAtLogin = true, Unpack = true, DeleteUnpacked = true, SortIntoFolders = true, ExtraTrackers = true,
        };
        var settings = await Ask(client, Methods.UpdateSettings, patch);
        Assert.Equal(
            patch,
            new SettingsPatch
            {
                Categories = settings.Categories, Proxy = settings.Proxy, SlowHours = settings.SlowHours,
                DownloadHours = settings.DownloadHours, Media = settings.Media, RunAfter = settings.RunAfter,
                TrackerLists = settings.TrackerLists, SlowNow = settings.SlowNow, SlowLimit = settings.SlowLimit,
                KeepAwake = settings.KeepAwake, StartAtLogin = settings.StartAtLogin, Unpack = settings.Unpack,
                DeleteUnpacked = settings.DeleteUnpacked, SortIntoFolders = settings.SortIntoFolders, ExtraTrackers = settings.ExtraTrackers,
            });
        await foreach (var message in client.SubscribeAsync(TestContext.Current.CancellationToken))
        {
            var snapshot = Assert.IsType<EngineMessage.Snapshot>(message).Value;
            Assert.True(snapshot.Status is { IsSlow: true, WaitsUntil: not null });
            break;
        }
    }

    private sealed class NoLauncher : IEngineLauncher
    {
        public IEngineProcess Start(EnginePaths paths) => throw new InvalidOperationException("The demo runs already");
    }

    /// <summary>The way of a person who has never added a video, through the session and the forms.</summary>
    [Fact]
    public Task From_a_link_to_a_video_without_the_programs_for_it() => UiThread.RunAsync(async () =>
    {
        using var demo = new DemoEngine("empty");
        await using (await demo.ConnectAsync())
        {
        }
        using var session = EngineSession.Start(demo.Paths, new NoLauncher());
        var shell = new FakeShell();
        var main = new MainViewModel(session, shell, AppMemory.Open(demo.Paths.StateDirectory), _ => null);
        _ = main.ListenAsync();
        await Eventually.True(() => main.CanAdd);
        shell.WhileAdding = async add =>
        {
            await Eventually.True(() => add.Video.NeedsTools && add.Video.Tools.CanInstall);
            await add.Video.Tools.InstallAsync();
            Assert.True(add.Video.Tools.IsInstalling);
            await Eventually.True(() => add.Video.IsReady);
            add.Video.QualityIndex = 3;
            Assert.True(await add.SubmitAsync(), add.Error);
        };
        await main.OpenAddDialogAsync(Offer.FromText("https://youtu.be/bunny"));
        await Eventually.True(() => main.List.Visible.Count == 1);
        var row = main.List.Visible[0];
        Assert.Equal((DownloadKind.Media, "video"), (row.Info.Kind, main.List.Categories.Single().Id));
        main.Details.Show(row);
        main.Details.IsOpen = true;
        await Eventually.True(() => main.Details.Facts.Any(fact => fact is { Label: "Quality", Value: "1080p60" }));

        shell.WhileChoosingLinks = async page =>
        {
            page.Address = "https://a.test/course";
            await page.LookAsync();
            page.KindIndex = 1;
            page.Choices.ChooseAll();
            Assert.True(await page.SubmitAsync());
        };
        await main.OpenPageLinksAsync();
        await Eventually.True(() => main.List.Visible.Count == 11);
        Assert.All(main.List.Visible.SkipLast(1), added => Assert.EndsWith("Course material", added.Info.Directory, StringComparison.Ordinal));

        await main.Plans.SetWhenDoneAsync(WhenDone.Sleep);
        await Eventually.True(() => main.Plans.Countdown.StartsWith("Sleeps in", StringComparison.Ordinal));
        await main.Plans.SetWhenDoneAsync(WhenDone.Nothing);
        await Eventually.True(() => !main.Plans.IsCountingDown);
        await main.Plans.SetSlowAsync(true);
        await Eventually.True(() => main.Plans.ShowsSlow && main.Plans.IsSlowByHand);
    });
}
