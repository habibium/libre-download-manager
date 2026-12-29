using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class VideoTests
{
    private const string Page = "https://video.test/1";

    private static readonly MediaPreview Bunny = new()
    {
        Url = "https://video.test/watch?v=1",
        Title = "Big Buck Bunny",
        Author = "Blender",
        Site = "Video Test",
        Duration = 635,
        Thumbnail = "AQID",
        Qualities =
        [
            new MediaQuality { Height = 2160, Size = 1_270_000_000 },
            new MediaQuality { Height = 1080, Size = 310_000_000 },
            new MediaQuality { Height = 480 },
        ],
        AudioSize = 10_000_000,
        Subtitles = [new Subtitle { Language = "en", Name = "English" }, new Subtitle { Language = "de", IsAutomatic = true }],
    };

    private static readonly MediaPreview Lectures = new()
    {
        Title = "Compilers",
        Entries =
        [
            new MediaEntry { Url = "https://video.test/a", Title = "Parsing", Duration = 60 },
            new MediaEntry { Url = "https://video.test/b", Title = "Types" },
        ],
    };

    private readonly FakeEngine engine = new()
    {
        Answer = (_, _) => Task.FromResult<object>(Info(7)),
        Video = _ => Task.FromResult(Bunny),
    };

    private AddViewModel Create(MediaSettings? media = null) => new(
        engine, new FakeShell(), new Settings { DownloadDir = "/downloads", Media = media ?? new MediaSettings() }, _ => null);

    private IEnumerable<AddRequest> Requests =>
        engine.Calls.Where(call => call.Method == "download.add").Select(call => (AddRequest)call.Params!);

    [Fact]
    public async Task A_video_is_looked_up_at_once_and_added_as_chosen()
    {
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady);
        Assert.Equal(("Big Buck Bunny", "Blender · Video Test · 10\u00A0min"), (add.Video.Title, add.Video.Byline));
        Assert.Equal([1, 2, 3], add.Video.Thumbnail!);
        Assert.Equal(
            ["Best · 1.3\u00A0GB", "2160p · 1.3\u00A0GB", "1080p · 310.0\u00A0MB", "480p", "Sound only · 10.0\u00A0MB", "Sound only as MP3"],
            add.Video.Qualities);
        Assert.Equal((0, false, true), (add.Video.QualityIndex, add.IsSingleFile, add.HasName));

        add.Video.QualityIndex = 2;
        // What a list reports while it gets new items.
        add.Video.QualityIndex = -1;
        add.Video.PlaysEverywhere = true;
        add.Video.Subtitles.Choose(add.Video.Subtitles.Rows[1], true);
        add.Connections = 3;
        Assert.True(await add.SubmitAsync());
        Assert.Equal(
            new AddRequest
            {
                Url = Bunny.Url,
                IfKnown = IfKnown.Refuse,
                Media = new MediaRequest { Format = MediaFormat.Compatible, MaxHeight = 1080, Subtitles = ["de"] },
            },
            Assert.Single(Requests));
    }

    [Fact]
    public async Task The_choice_starts_with_the_settings()
    {
        var add = Create(new MediaSettings { Format = MediaFormat.Compatible, MaxHeight = 720, Subtitles = ["en", "fr"] });
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady);
        Assert.Equal((3, true), (add.Video.QualityIndex, add.Video.PlaysEverywhere));
        Assert.Equal([0], add.Video.Subtitles.Chosen);

        add = Create(new MediaSettings { Format = MediaFormat.Mp3 });
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady);
        Assert.Equal((5, false), (add.Video.QualityIndex, add.Video.HasPicture));
        await add.SubmitAsync();
        Assert.Equal(new MediaRequest { Format = MediaFormat.Mp3 }, Requests.Last().Media);
    }

    [Fact]
    public async Task A_site_that_does_not_tell_the_height_has_one_quality()
    {
        engine.Video = _ => Task.FromResult(new MediaPreview { Title = "Clip", Qualities = [new MediaQuality { Size = 5_000_000 }] });
        var add = Create(new MediaSettings { MaxHeight = 720 });
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady);
        Assert.Equal(["Best · 5.0\u00A0MB", "Sound only", "Sound only as MP3"], add.Video.Qualities);
        Assert.Equal(0, add.Video.QualityIndex);
    }

    [Fact]
    public async Task A_playlist_becomes_a_folder_with_the_chosen_videos()
    {
        engine.Video = _ => Task.FromResult(Lectures);
        var add = Create(new MediaSettings { MaxHeight = 1080, Subtitles = ["en"] });
        add.Text = Page;
        await Eventually.True(() => add.Video.IsList);
        Assert.Equal(("All 2 videos", "2 videos", false), (add.Video.Entries.Summary, add.Video.Byline, add.HasName));
        add.Video.Entries.ChooseAll();
        Assert.False(add.CanSubmit);
        add.Video.Entries.Choose(add.Video.Entries.Rows[1], true);
        Assert.True(await add.SubmitAsync());
        var request = Assert.Single(Requests);
        Assert.Equal(("https://video.test/b", "Compilers"), (request.Url, request.Folder));
        Assert.Equal(new MediaRequest { MaxHeight = 1080, Subtitles = ["en"] }, request.Media);
    }

    [Fact]
    public async Task Whoever_does_not_wait_gets_what_the_settings_say()
    {
        var found = new TaskCompletionSource<MediaPreview>();
        engine.Video = _ => found.Task;
        var adds = new[] { Create(new MediaSettings { MaxHeight = 1080 }), Create(new MediaSettings { MaxHeight = 1080 }) };
        adds[0].Text = Page;
        await Eventually.True(() => adds[0].Video.IsLooking);
        // The other one is not even read.
        adds[1].Text = Page;
        var submissions = adds.Select(add => add.SubmitAsync()).ToArray();
        await Eventually.True(() => adds.All(add => add.Video.IsLooking));
        Assert.Empty(Requests);
        found.SetResult(Bunny);
        Assert.All(await Task.WhenAll(submissions), Assert.True);
        Assert.Equal(2, Requests.Count());
        Assert.All(Requests, request => Assert.Equal((Bunny.Url, 1080U), (request.Url, request.Media!.MaxHeight)));
    }

    [Fact]
    public async Task Whoever_does_not_wait_is_asked_if_there_are_several()
    {
        var found = new TaskCompletionSource<MediaPreview>();
        engine.Video = _ => found.Task;
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.IsLooking);
        var submission = add.SubmitAsync();
        found.SetResult(Lectures);
        Assert.False(await submission);
        Assert.Empty(Requests);
        Assert.True(add.Video.IsList && add.CanSubmit);
        Assert.True(await add.SubmitAsync());
        Assert.Equal(2, Requests.Count());
    }

    [Fact]
    public async Task Closing_ends_the_wait_for_a_video()
    {
        engine.Video = _ => new TaskCompletionSource<MediaPreview>().Task;
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.IsLooking);
        var submission = add.SubmitAsync();
        Assert.Null(await add.CloseAsync());
        Assert.False(await submission);
        Assert.Empty(Requests);
    }

    [Fact]
    public async Task On_other_pages_nobody_is_asked_without_a_reason()
    {
        var add = Create();
        add.Text = "https://a.test/news.html";
        await Eventually.True(() => add.Video.IsOffered);
        Assert.Empty(engine.Pages);
        Assert.True(add.IsSingleFile);
        engine.Video = null;
        await add.Video.LookAsync();
        Assert.Equal((true, "There is no video on this page"), (add.Video.HasFailed, add.Video.Problem));
        Assert.True(await add.SubmitAsync());
        Assert.Null(Assert.Single(Requests).Media);

        // The engine knows best what to do, so its words are not repeated.
        engine.Video = _ => throw FakeEngine.Refusal("open the video in the browser and log in there", ErrorCodes.NeedsLogin);
        await add.Video.LookAsync("https://a.test/news.html");
        Assert.Equal("Open the video in the browser and log in there", add.Video.Problem);
        engine.Video = _ => throw FakeEngine.Refusal("the site wants a login", ErrorCodes.NeedsLogin);
        await add.Video.LookAsync("https://a.test/news.html");
        Assert.EndsWith("the button of the extension there.", add.Video.Problem, StringComparison.Ordinal);
        engine.Video = null;

        // From the menu of a download that turned out to be a page.
        add = Create();
        await add.TakeAsync(new Offer(["https://a.test/clip"], []) { WantsVideo = true });
        await Eventually.True(() => add.Video.HasFailed);
    }

    [Fact]
    public async Task Another_link_forgets_the_video()
    {
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady);
        add.Text = "https://a.test/1.iso";
        await Eventually.True(() => !add.Video.IsWanted);
        Assert.True(add.IsSingleFile);
        add.Text = $"{Page}\nhttps://a.test/1.iso";
        await add.SubmitAsync();
        Assert.Equal([true, false], Requests.Select(request => request.Media is not null));
    }

    [Fact]
    public async Task Missing_programs_are_fetched_only_when_asked_and_then_the_video_appears()
    {
        engine.Tools = new MediaTools
        {
            IsSupported = true,
            DownloadSize = 72_000_000,
            Tools =
            [
                new MediaTool { Name = "yt-dlp", IsRequired = true, Purpose = "finds and fetches the videos" },
                new MediaTool { Name = "FFmpeg", IsRequired = true },
                new MediaTool { Name = "QuickJS" },
            ],
        };
        engine.Video = _ => throw FakeEngine.Refusal("the programs for videos are missing", ErrorCodes.NeedsTools);
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.NeedsTools && add.Video.Tools.IsKnown);
        Assert.Equal(
            "Videos need yt-dlp, FFmpeg and QuickJS. All are free and come from their projects on GitHub (72.0\u00A0MB).",
            add.Video.Tools.Message);
        Assert.Equal((true, "Get them (72.0 MB)"), (add.Video.Tools.CanInstall, add.Video.Tools.InstallLabel));
        Assert.Equal(MediaToolsRows, add.Video.Tools.Rows.Select(row => row.Description));

        await add.Video.Tools.InstallAsync();
        Assert.Equal((true, 50.0), (add.Video.Tools.IsInstalling, add.Video.Tools.Progress));
        engine.Video = _ => Task.FromResult(Bunny);
        engine.Tools = new MediaTools { IsSupported = true, IsReady = true };
        await Eventually.True(() => add.Video.IsReady);
    }

    private static readonly string[] MediaToolsRows =
        ["Finds and fetches the videos · Missing", "Missing", "Missing, but not always needed"];

    [Fact]
    public async Task What_makes_videos_better_is_offered_next_to_them()
    {
        var program = new MediaTool { Name = "yt-dlp", IsRequired = true, Origin = ToolOrigin.System };
        engine.Tools = new MediaTools
        {
            IsSupported = true, IsReady = true, DownloadSize = 45_000_000,
            Tools = [program, new MediaTool { Name = "FFmpeg", Note = "Without it, many videos come in a low quality only" }],
        };
        engine.Video = _ => Task.FromResult(Bunny with { Qualities = [new MediaQuality { Height = 360 }] });
        var add = Create();
        add.Text = Page;
        await Eventually.True(() => add.Video.IsReady && add.Video.Tools.OffersMore);
        Assert.Equal("FFmpeg is missing. Without it, many videos come in a low quality only.", add.Video.Tools.Message);
        Assert.Equal("Get it (45.0 MB)", add.Video.Tools.InstallLabel);
        await add.Video.Tools.InstallAsync();
        Assert.True(add.Video.Tools is { OffersMore: true, IsInstalling: true });
        engine.Video = _ => Task.FromResult(Bunny);
        engine.Tools = new MediaTools { IsSupported = true, IsReady = true, Tools = [program] };
        await Eventually.True(() => add.Video.Qualities.Count == 6);
        Assert.Equal((false, ""), (add.Video.Tools.OffersMore, add.Video.Tools.Message));
        // An old one is only a matter for the settings.
        engine.Tools = engine.Tools with { DownloadSize = 20_000_000 };
        await add.Video.Tools.LoadAsync();
        Assert.Equal(("Update (20.0 MB)", false), (add.Video.Tools.InstallLabel, add.Video.Tools.HasMessage));
    }

    [Fact]
    public async Task A_refused_video_asks_for_the_programs_as_well()
    {
        engine.Video = _ => Task.FromResult(Bunny);
        engine.Answer = (_, _) => throw FakeEngine.Refusal("the programs for videos are missing", ErrorCodes.NeedsTools);
        var add = Create();
        add.Text = Page;
        Assert.False(await add.SubmitAsync());
        Assert.True(add.Video.NeedsTools);
    }

    [Fact]
    public async Task What_is_in_the_list_is_added_again_only_after_a_question()
    {
        engine.Answer = (_, request) => ((AddRequest)request!) is { Url: "https://a.test/1", IfKnown: IfKnown.Refuse }
            ? throw FakeEngine.Refusal("“1” is in the list already", ErrorCodes.Known)
            : Task.FromResult<object>(Info(7));
        var add = Create();
        add.Text = "https://a.test/1\nhttps://a.test/2";
        Assert.False(await add.SubmitAsync());
        Assert.Equal(
            ("1 of 2 are already in the list. Download them again?", "", "https://a.test/1"), (add.KnownQuestion, add.Error, add.Text));
        Assert.True(await add.AddKnownAsync());
        Assert.Equal((3, IfKnown.Add), (Requests.Count(), Requests.Last().IfKnown));

        add = Create();
        add.Text = "https://a.test/1";
        await add.SubmitAsync();
        Assert.Equal("Already in the list. Download again?", add.KnownQuestion);
        add.Text = "https://a.test/12";
        Assert.False(add.HasKnownQuestion);
        Assert.False(await add.AddKnownAsync());
    }

    [Fact]
    public async Task A_pattern_counts_as_what_it_stands_for()
    {
        engine.ReadLinks = text => text.Contains('[')
            ? [.. Enumerable.Range(1, 120).Select(number => new Link { Url = $"https://a.test/{number}.jpg", Filename = $"{number}.jpg" })]
            : [];
        var add = Create();
        add.Text = "https://a.test/[1-120].jpg";
        await Eventually.True(() => add.HasSeveralLinks);
        Assert.Equal(("All 120 links", "1.jpg", "a.test"), (add.Found.Summary, add.Found.Rows[0].Name, add.Found.Rows[0].Detail));
        add.Found.Choose(add.Found.Rows[0], false);
        var progress = new List<string>();
        add.PropertyChanged += (_, change) => { if (change.PropertyName == nameof(add.BusyNote)) { progress.Add(add.BusyNote); } };
        Assert.True(await add.SubmitAsync());
        Assert.Equal((119, "https://a.test/2.jpg"), (Requests.Count(), Requests.First().Url));
        Assert.Equal(("0 of 119 added", ""), (progress[0], progress[^1]));
    }

    [Fact]
    public async Task What_the_engine_does_not_take_for_a_link_is_not_lost()
    {
        var add = Create();
        add.Text = "https://a.test/1\ngopher://a.test/2\nhello";
        await add.SubmitAsync();
        Assert.Equal(["https://a.test/1", "gopher://a.test/2", "hello"], Requests.Select(request => request.Url));
    }

    [Fact]
    public async Task A_start_time_and_unpacking_are_sent()
    {
        var add = Create();
        add.Text = "https://a.test/1.zip";
        add.StartPaused = true;
        add.StartsLater = true;
        add.Start.Day = DateTimeOffset.Now.AddDays(3);
        add.Unpack = true;
        Assert.False(add.CanStartPaused);
        await add.SubmitAsync();
        var request = Assert.Single(Requests);
        Assert.Equal((add.Start.Value, true, false), (request.StartAt, request.Unpack, request.StartPaused));
        add.Start.Day = DateTimeOffset.Now.AddDays(-3);
        await add.SubmitAsync();
        Assert.Null(Requests.Last().StartAt);
    }
}
