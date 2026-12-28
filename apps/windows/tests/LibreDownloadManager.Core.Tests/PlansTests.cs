using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Protocol.DownloadState;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public sealed class PlansTests : IDisposable
{
    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly string folder = Directory.CreateTempSubdirectory("ldm-").FullName;
    private readonly AppMemory memory;
    private readonly MainViewModel main;

    public PlansTests()
    {
        memory = AppMemory.Open(folder);
        main = new MainViewModel(engine, shell, memory, _ => null);
    }

    public void Dispose() => Directory.Delete(folder, recursive: true);

    private static long Now => DateTimeOffset.UtcNow.ToUnixTimeSeconds();

    private DownloadViewModel Row(ulong id) => main.List.Visible.Single(download => download.Id == id);

    private void Receive(Settings settings, EngineStatus status, params DownloadInfo[] downloads) => main.Receive(
        new EngineMessage.Snapshot(new Snapshot { Downloads = downloads, Settings = settings, Status = status }));

    private void Tell(EngineStatus status) => main.Receive(new EngineMessage.StatusChanged(status));

    // Banners

    [Fact]
    public void Tells_why_downloads_wait_or_are_slow()
    {
        var one = new DateTimeOffset(DateTime.Today.AddDays(1).AddHours(1));
        Receive(new Settings { SlowLimit = 1_000_000 }, new EngineStatus { WaitsUntil = one.ToUnixTimeSeconds(), IsSlow = true }, Info(1, Paused));
        Assert.Equal((false, false), (main.Plans.IsWaiting, main.Plans.ShowsSlow));
        main.Receive(new EngineMessage.Added(Info(2, Queued) with { StartAt = Now + 60 }));
        Assert.False(main.Plans.IsWaiting);
        main.Receive(new EngineMessage.Added(Info(3, Queued)));
        Assert.EndsWith("01:00", main.Plans.WaitNote, StringComparison.Ordinal);
        // Somebody may want one of them at once.
        Assert.Equal((DownloadCommand.StartNow, true), (Row(3).MainCommand, Row(3).Allows(DownloadCommand.StartNow)));
        main.Receive(new EngineMessage.Updated(Info(3, Downloading)));
        Assert.Equal(("", "Slow mode is on: 1.0\u00A0MB/s at most"), (main.Plans.WaitNote, main.Plans.SlowNote));
        Tell(new EngineStatus());
        Assert.False(main.Plans.ShowsSlow);
        main.Receive(new EngineMessage.Added(Info(4, Queued)));
        Assert.Equal(DownloadCommand.Pause, Row(4).MainCommand);
    }

    [Fact]
    public async Task Counts_down_and_can_be_stopped()
    {
        Receive(new Settings(), new EngineStatus { WhenDone = WhenDone.ShutDown }, Info(1, Completed));
        Assert.Equal((WhenDone.ShutDown, false), (main.Plans.WhenDone, main.Plans.IsCountingDown));
        Tell(new EngineStatus { WhenDone = WhenDone.ShutDown, WhenDoneAt = Now + 43 });
        Assert.Matches("^Shuts down in 4[23] seconds$", main.Plans.Countdown);
        var before = main.Plans.Countdown;
        await Eventually.True(() => main.Plans.Countdown != before);
        await main.Plans.SetWhenDoneAsync(WhenDone.Nothing);
        Assert.Equal([("engine.when_done", new WhenDoneParams(WhenDone.Nothing))], engine.Calls);
        Tell(new EngineStatus { WhenDone = WhenDone.Sleep, WhenDoneAt = Now - 1 });
        Assert.Equal("Sleeps now", main.Plans.Countdown);
        Tell(new EngineStatus());
        Assert.False(main.Plans.IsCountingDown);
    }

    [Fact]
    public async Task The_slow_mode_is_a_setting()
    {
        Receive(new Settings { SlowNow = true }, new EngineStatus(), []);
        Assert.True(main.Plans.IsSlowByHand);
        await main.Plans.SetSlowAsync(false);
        Assert.Equal([("settings.update", new SettingsPatch { SlowNow = false })], engine.Calls);
        engine.Answer = (_, _) => throw FakeEngine.Refusal("no");
        await main.Plans.SetSlowAsync(false);
        Assert.Equal("No", shell.Messages.Last());
    }

    // What a download offers

    [Fact]
    public async Task An_expired_link_is_renewed_by_the_browser_or_by_hand()
    {
        var expired = Info(1, Failed) with { NeedsNewLink = true, Page = "https://a.test/page", Error = "the server answered 403 Forbidden" };
        Receive(new Settings(), new EngineStatus(), expired, Info(2, Failed) with { NeedsNewLink = true });
        Assert.Equal((DownloadCommand.GetNewLink, "Get new link"), (Row(1).MainCommand, Row(1).MainLabel));
        // Without a page, only by hand.
        Assert.Equal(DownloadCommand.EnterNewLink, Row(2).MainCommand);

        await main.RunAsync([Row(1)], DownloadCommand.GetNewLink);
        Assert.Equal([("download.await_link", new AwaitLinkParams(1, true))], engine.Calls);
        Assert.Equal(["link https://a.test/page"], shell.Opened);
        main.Receive(new EngineMessage.Updated(expired with { AwaitsLink = true }));
        Assert.Equal(("Click the download in the browser", false, "Open page again"), (Row(1).Summary, Row(1).ShowsFailure, Row(1).MainLabel));
        await main.RunAsync([Row(1)], DownloadCommand.StopWaiting);
        Assert.Equal(("download.await_link", new AwaitLinkParams(1, false)), engine.Calls[^1]);

        shell.Text = question =>
        {
            Assert.NotNull(question.Problem("no link"));
            Assert.Null(question.Problem(" https://a.test/new "));
            return " https://a.test/new ";
        };
        await main.RunAsync([Row(2)], DownloadCommand.EnterNewLink);
        Assert.Equal(("download.renew", new RenewParams(2, "https://a.test/new")), engine.Calls[^1]);
        Assert.Equal(["download.renew"], engine.SlowCalls);
    }

    [Fact]
    public async Task A_server_that_wants_a_login_gets_one_and_is_asked_again()
    {
        Receive(new Settings(), new EngineStatus(), Info(1, Failed) with
        {
            Url = "ftp://files.a.test:2121/x.iso", Error = "the server wants a name and a password (530)",
        });
        Assert.Equal("Enter login…", Row(1).MainLabel);
        await main.RunAsync([Row(1)], DownloadCommand.EnterLogin);
        Assert.Empty(engine.Calls);
        shell.Login = draft =>
        {
            Assert.Equal("files.a.test:2121", draft.Host);
            (draft.Username, draft.Password) = ("me", "topsecret");
        };
        await main.RunAsync([Row(1)], DownloadCommand.EnterLogin);
        Assert.Equal(
            [("logins.set", new LoginParams("files.a.test:2121", "me", "topsecret")), ("download.resume", new IdParams(1))], engine.Calls);
    }

    [Fact]
    public async Task Planned_downloads_start_at_once_or_at_another_time()
    {
        Receive(new Settings(), new EngineStatus(), Info(1, Queued) with { StartAt = Now + 3600 });
        Assert.Equal((DownloadCommand.StartNow, "Change time…"), (Row(1).MainCommand, Row(1).LabelOf(DownloadCommand.ChangeTime)));
        Assert.False(Row(1).Allows(DownloadCommand.MoveUp));
        await main.RunAsync([Row(1)], DownloadCommand.StartNow);
        Assert.Equal(("download.resume", new IdParams(1)), engine.Calls[^1]);
        long chosen = 0;
        shell.Moment = moment =>
        {
            moment.Day = DateTimeOffset.Now.AddDays(2);
            chosen = moment.Value;
        };
        await main.RunAsync([Row(1)], DownloadCommand.ChangeTime);
        Assert.Equal(("download.start_at", new StartAtParams(1, chosen)), engine.Calls[^1]);
        shell.Moment = moment => moment.Day = DateTimeOffset.Now.AddDays(-2);
        await main.RunAsync([Row(1)], DownloadCommand.ChangeTime);
        Assert.Equal(("download.start_at", new StartAtParams(1, null)), engine.Calls[^1]);
    }

    [Fact]
    public async Task Several_keep_their_order_in_the_queue()
    {
        Receive(new Settings(), new EngineStatus(), Info(1), Info(2), Info(3));
        await main.RunAsync([Row(1), Row(3)], DownloadCommand.MoveToTop);
        await main.RunAsync([Row(3), Row(1)], DownloadCommand.MoveToEnd);
        Assert.Equal(
            [new MoveParams(3, QueueMove.First), new MoveParams(1, QueueMove.First), new MoveParams(1, QueueMove.Last), new MoveParams(3, QueueMove.Last)],
            engine.Calls.Select(call => call.Params));
        Assert.Contains(DownloadMenu.For([Row(1)]), group => group.Title == "Place in the queue" && group.Entries.Count == 4);
    }

    [Fact]
    public async Task Files_are_renamed_moved_and_unpacked()
    {
        Receive(new Settings(), new EngineStatus(), Info(1, Completed) with { Filename = "a.tar.gz" }, Info(2, Completed) with { Directory = "/other" });
        shell.Text = question =>
        {
            Assert.Equal(("a.tar.gz", "a.tar".Length), (question.Text, question.SelectedLength));
            Assert.NotNull(question.Problem(" "));
            return "b.tar.gz";
        };
        await main.RunAsync([Row(1)], DownloadCommand.Rename);
        Assert.Equal(("download.relocate", new RelocateParams(1, Filename: "b.tar.gz")), engine.Calls[^1]);
        engine.Answer = (_, _) => Task.FromResult<object>(Info(1) with { Filename = "b (1).tar.gz" });
        await main.RunAsync([Row(1)], DownloadCommand.Rename);
        Assert.Equal("The name was taken, so the file is called “b (1).tar.gz” now", shell.Messages.Last());
        engine.Answer = (_, _) => Task.FromResult<object>(Info(1) with { Filename = "a.tar.gz" });
        shell.Folder = "/other";
        engine.Calls.Clear();
        engine.SlowCalls.Clear();
        await main.RunAsync([Row(1), Row(2)], DownloadCommand.MoveToFolder);
        Assert.Equal([("download.relocate", new RelocateParams(1, Directory: "/other"))], engine.Calls);
        // To another drive, that takes as long as copying does.
        Assert.Equal(["download.relocate"], engine.SlowCalls);
        var moving = new DownloadViewModel(Info(4, Processing));
        Assert.Equal(("Stop", false), (moving.MainLabel, moving.Allows(DownloadCommand.Cancel)));
        Assert.False(new DownloadViewModel(Info(3, Downloading) with { Kind = DownloadKind.Media }).Allows(DownloadCommand.Rename));
        Assert.True(Row(1).Allows(DownloadCommand.Unpack));
        Assert.False(Row(2).Allows(DownloadCommand.Unpack));
        await main.RunAsync([Row(1)], DownloadCommand.Unpack);
        Assert.Equal(("download.unpack", new IdParams(1)), engine.Calls[^1]);
        main.Receive(new EngineMessage.Updated(Info(1, Completed) with { Filename = "a.tar.gz", Unpacked = "/downloads/a" }));
        Assert.False(Row(1).Allows(DownloadCommand.Unpack));
        await main.RunAsync([Row(1)], DownloadCommand.OpenUnpacked);
        Assert.Equal("open /downloads/a", shell.Opened[^1]);
        // Only the content is left if the settings delete archives.
        main.Receive(new EngineMessage.Updated(Info(1, Completed) with { Filename = "a.tar.gz", Unpacked = folder }));
        await main.RunAsync([Row(1)], DownloadCommand.Open);
        await main.RunAsync([Row(1)], DownloadCommand.ShowInExplorer);
        Assert.Equal([$"open {folder}", $"select {folder}"], shell.Opened[^2..]);
        Assert.False(new DownloadViewModel(Info(3, Completed) with { Filename = "a.rar", Category = "archive" }).Allows(DownloadCommand.Unpack));
    }

    [Fact]
    public async Task A_page_instead_of_a_file_offers_to_look_for_its_video()
    {
        Receive(new Settings(), new EngineStatus(), Info(1, Completed) with { IsPage = true });
        Assert.Equal("Look for a video", Row(1).MainLabel);
        Assert.EndsWith("A web page, not a file", Row(1).Summary, StringComparison.Ordinal);
        engine.Video = _ => Task.FromResult(new MediaPreview { Title = "Clip" });
        shell.WhileAdding = async add => await Eventually.True(() => add.Video.Title == "Clip");
        await main.RunAsync([Row(1)], DownloadCommand.LookForVideo);
        Assert.Equal(["https://example.com/1"], engine.Pages);
    }

    // Categories

    [Fact]
    public void Categories_filter_next_to_the_state_and_only_if_they_have_downloads()
    {
        var settings = new Settings
        {
            Categories = [new Category { Id = "video", Name = "Videos" }, new Category { Id = "music", Name = "Music" }, new Category { Id = "archive", Name = "Archives" }],
        };
        Receive(settings, new EngineStatus(), Info(1, Completed) with { Category = "archive" }, Info(2) with { Category = "video" }, Info(3) with { Category = "video" }, Info(4));
        Assert.Equal([new CategoryTab("video", "Videos", 2), new CategoryTab("archive", "Archives", 1)], main.List.Categories);
        Assert.Equal("All types", main.List.CategoryLabel);
        main.List.Category = "video";
        Assert.Equal(("Videos", 2), (main.List.CategoryLabel, main.List.Visible.Count));
        main.List.Filter = Filter.Finished;
        Assert.Equal((MainContent.NoMatch, "No videos here"), (main.Content, main.NoMatchTitle));
        main.List.Filter = Filter.All;
        // A new name shows at once.
        main.Receive(new EngineMessage.SettingsChanged(settings with { Categories = [new Category { Id = "video", Name = "Films" }] }));
        Assert.Equal("Films", main.List.CategoryLabel);
        main.Receive(new EngineMessage.Removed(2));
        main.Receive(new EngineMessage.Removed(3));
        Assert.Equal((null, 2), (main.List.Category, main.List.Visible.Count));
    }

    // Clipboard

    [Fact]
    public async Task A_copied_link_is_offered_once()
    {
        Receive(new Settings(), new EngineStatus(), Info(1));
        await main.OfferClipboardAsync("see https://a.test/1.iso");
        await main.OfferClipboardAsync("https://a.test/news.html");
        await main.OfferClipboardAsync("https://example.com/1");
        Assert.False(main.HasClipboardOffer);
        await main.OfferClipboardAsync("https://a.test/1.iso");
        Assert.Equal("Link in the clipboard: https://a.test/1.iso", main.ClipboardNote);
        Assert.Equal(["https://a.test/1.iso"], main.TakeClipboardOffer()!.Links);
        await main.OfferClipboardAsync(" https://a.test/1.iso\n");
        Assert.False(main.HasClipboardOffer);
        // Also not after a new start, and not if it comes from the app itself.
        var again = new MainViewModel(engine, shell, AppMemory.Open(folder), _ => null);
        again.Receive(Snapshot(Info(1)));
        await again.OfferClipboardAsync("https://a.test/1.iso");
        Assert.False(again.HasClipboardOffer);
        main.IgnoreClipboard("https://a.test/2.iso");
        await main.OfferClipboardAsync("https://a.test/2.iso");
        Assert.False(main.HasClipboardOffer);
        await main.OfferClipboardAsync("https://a.test/3.iso\nhttps://a.test/4.iso");
        Assert.Equal("2 links in the clipboard", main.ClipboardNote);
        await main.OpenAddDialogAsync(Offer.Nothing);
        Assert.False(main.HasClipboardOffer);
        memory.Change(memories => memories with { OffersClipboard = false });
        await main.OfferClipboardAsync("https://a.test/5.iso");
        Assert.False(main.HasClipboardOffer);
        Assert.DoesNotContain("a.test", File.ReadAllText(Path.Combine(folder, "windows-app.json")), StringComparison.Ordinal);
    }

    [Fact]
    public async Task Links_that_come_while_another_form_is_open_wait_for_it()
    {
        Receive(new Settings(), new EngineStatus(), []);
        var opened = new List<string>();
        shell.WhileAdding = add =>
        {
            opened.Add(add.Text);
            return Task.CompletedTask;
        };
        shell.WhileChoosingLinks = async _ => await main.OpenAddDialogAsync(Offer.FromText("https://a.test/1"));
        await main.OpenPageLinksAsync();
        Assert.Equal(["https://a.test/1"], opened);
    }
}
