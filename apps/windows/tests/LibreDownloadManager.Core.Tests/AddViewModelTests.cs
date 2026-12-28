using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class AddViewModelTests
{
    private readonly FakeEngine engine = new() { Answer = (_, _) => Task.FromResult<object>(Info(7)) };
    private readonly AddViewModel add;
    private readonly FakeShell shell = new();

    public AddViewModelTests() => add = Create();

    private AddViewModel Create() =>
        new(engine, shell, new Settings { DownloadDir = "/downloads" }, _ => new Drive("C:", 1000));

    private IEnumerable<AddRequest> Requests => engine.Calls.Select(call => (AddRequest)call.Params!);

    private void FailFor(Func<string, bool> isBad) => engine.Answer = (_, request) =>
        isBad(((AddRequest)request!).Url) ? throw FakeEngine.Refusal("unsupported address") : Task.FromResult<object>(Info(7));

    [Fact]
    public async Task Leaves_defaults_to_the_engine()
    {
        add.Text = " https://a.test/1 ";
        Assert.True(await add.SubmitAsync());
        Assert.Equal([new AddRequest { Url = "https://a.test/1", IfKnown = IfKnown.Refuse }], Requests);
        Assert.Equal([7UL], add.Added);
    }

    [Fact]
    public async Task Sends_every_choice()
    {
        add.Text = "https://a.test/1";
        add.Name = " a.iso ";
        shell.Folder = "/videos";
        await add.PickFolderAsync();
        add.Connections = 3;
        add.StartPaused = true;
        add.PriorityIndex = 0;
        add.ChecksumText = new string('A', 32);
        add.SpeedLimit.IsLimited = true;
        add.SpeedLimit.Text = "300k";
        await add.SubmitAsync();
        var expected = new AddRequest
        {
            Url = "https://a.test/1",
            Filename = "a.iso",
            Directory = "/videos",
            Connections = 3,
            SpeedLimit = 300_000,
            StartPaused = true,
            Priority = Priority.High,
            Checksum = $"md5:{new string('a', 32)}",
            IfKnown = IfKnown.Refuse,
        };
        Assert.Equal([expected], Requests);
    }

    [Fact]
    public async Task One_name_does_not_fit_several_files()
    {
        add.Name = "a.iso";
        add.Text = "https://a.test/1\rhttps://a.test/2";
        Assert.False(add.IsSingleFile);
        await add.SubmitAsync();
        Assert.All(Requests, request => Assert.Null(request.Filename));
    }

    [Fact]
    public async Task Failed_links_stay_with_the_reason()
    {
        FailFor(url => url.StartsWith("ftp", StringComparison.Ordinal));
        add.Text = "ftp://a.test/1\nhttps://a.test/2";
        Assert.False(await add.SubmitAsync());
        Assert.Equal("ftp://a.test/1", add.Text);
        Assert.Equal("1 of 2 downloads could not be added:\nftp://a.test/1: Unsupported address", add.Error);
        Assert.True(add.CanSubmit);
        // What a text box reports after it was filled is no edit.
        add.Text = "ftp://a.test/1";
        Assert.True(add.HasError);
        add.Text = "ftp://a.test/12";
        Assert.False(add.HasError);
    }

    [Fact]
    public async Task Line_ends_of_the_text_box_are_no_edit()
    {
        FailFor(_ => true);
        add.Text = "ftp://a.test/1\rftp://a.test/2";
        await add.SubmitAsync();
        add.Text = "ftp://a.test/1\rftp://a.test/2";
        Assert.True(add.HasError);
    }

    [Fact]
    public void Failures_are_listed_but_not_endlessly()
    {
        var failures = Enumerable.Range(1, 5).Select(
            n => (new Item($"ftp://a.test/{n}", new AddRequest()), FakeEngine.Refusal("unsupported address"))).ToList();
        Assert.Equal("Unsupported address", new Outcome(1, [], failures[..1]).Describe());
        var text = new Outcome(9, [], failures).Describe();
        Assert.Equal(5, text.Split('\n').Length);
        Assert.EndsWith("… and 2 more", text, StringComparison.Ordinal);
    }

    [Fact]
    public async Task Closing_the_dialog_stops_further_requests()
    {
        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        add.Text = "https://a.test/1\nhttps://a.test/2";
        _ = add.SubmitAsync();
        var closing = add.CloseAsync();
        Assert.False(closing.IsCompleted);
        answer.SetResult(Info(7));
        Assert.Null(await closing);
        Assert.Single(engine.Calls);
        Assert.Equal([7UL], add.Added);
    }

    [Fact]
    public async Task Only_a_failure_after_closing_is_reported_by_it()
    {
        FailFor(_ => true);
        add.Text = "ftp://a.test/1";
        await add.SubmitAsync();
        Assert.True(add.HasError);
        Assert.Null(await add.CloseAsync());

        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        var other = Create();
        other.Text = "ftp://a.test/1";
        _ = other.SubmitAsync();
        var closing = other.CloseAsync();
        answer.SetException(FakeEngine.Refusal("unsupported address"));
        Assert.Equal("Unsupported address", await closing);
    }

    [Fact]
    public async Task Is_busy_until_the_engine_has_answered()
    {
        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        Assert.False(add.CanSubmit);
        add.Text = "https://a.test/1";
        var submitting = add.SubmitAsync();
        Assert.Equal((true, false, false), (add.IsBusy, add.CanSubmit, add.CanEdit));
        Assert.False(await add.SubmitAsync());
        answer.SetResult(Info(7));
        Assert.True(await submitting);
        Assert.Single(engine.Calls);
    }

    [Fact]
    public void Suggests_the_clipboard_only_if_it_holds_nothing_but_links()
    {
        Assert.False(add.Suggest("see https://a.test/1"));
        Assert.False(add.Suggest(""));
        Assert.True(add.Suggest("https://a.test/1\r\nhttps://a.test/2"));
        Assert.False(add.Suggest("https://a.test/3"));
        Assert.Equal("https://a.test/1\nhttps://a.test/2", add.Text);
    }

    [Fact]
    public void An_emptied_number_field_keeps_its_value()
    {
        var changes = 0;
        add.PropertyChanged += (_, change) => changes += change.PropertyName == nameof(add.Connections) ? 1 : 0;
        add.Connections = double.NaN;
        Assert.Equal((8, 1), (add.Connections, changes));
        add.Connections = 99;
        Assert.Equal(Settings.MaxConnections, add.Connections);
    }

    [Fact]
    public async Task Mirrors_and_checksums_are_checked_before_adding()
    {
        add.Text = "https://a.test/1";
        add.MirrorsText = "https://b.test/1\r\ngopher://c.test/1";
        Assert.False(add.CanSubmit);
        Assert.StartsWith("“gopher://c.test/1” is not a link to a file", add.MirrorsNote, StringComparison.Ordinal);
        add.MirrorsText = "https://b.test/1\rftp://c.test/1";
        add.ChecksumText = "sha256:12";
        Assert.False(add.CanSubmit);
        add.ChecksumText = "";
        Assert.True(await add.SubmitAsync());
        Assert.Equal(["https://b.test/1", "ftp://c.test/1"], Requests.Single().Mirrors);
        // They belong to one file.
        add.ChecksumText = "sha256:12";
        add.Text = "https://a.test/1\nhttps://a.test/2";
        Assert.True(add.CanSubmit);
    }

    // Torrents

    private const string Magnet = "magnet:?xt=urn:btih:abcdef&dn=Album";

    private static readonly TorrentPreview Preview = new()
    {
        Name = "Album",
        Total = 3000,
        Files =
        [
            new TorrentFile { Index = 0, Path = "Album/1.flac", Size = 1000, Selected = true },
            new TorrentFile { Index = 1, Path = "Album/2.flac", Size = 2000, Selected = true },
        ],
    };

    [Fact]
    public async Task The_files_of_a_magnet_link_can_be_chosen()
    {
        engine.Inspect = _ => Task.FromResult(Preview);
        add.Text = Magnet;
        Assert.True(add.IsInspecting);
        // Nobody has to wait for the list.
        Assert.True(add.CanSubmit);
        await Eventually.True(() => add.Files.HasFiles);
        Assert.Equal([new InspectParams(Url: Magnet)], engine.Inspections);
        Assert.False(add.IsInspecting);
        Assert.False(add.IsSingleFile);
        Assert.Equal("This needs 2.0 kB more than there is on the drive of the folder", add.SpaceNote);

        add.Files.Choose(add.Files.Rows[0], false);
        Assert.False(add.CanSubmit);
        add.Files.Choose(add.Files.Rows[1], true);
        Assert.False(add.HasSpaceNote);
        Assert.True(await add.SubmitAsync());
        Assert.Equal([0U], Requests.Single().Files);
    }

    [Fact]
    public async Task All_files_need_no_list()
    {
        engine.Inspect = _ => Task.FromResult(Preview);
        add.Text = Magnet;
        await Eventually.True(() => add.Files.HasFiles);
        await add.SubmitAsync();
        Assert.Null(Requests.Single().Files);
    }

    [Fact]
    public async Task An_engine_that_cannot_list_files_does_not_stop_anybody()
    {
        add.Text = Magnet;
        await Eventually.True(() => add.HasInspectionProblem);
        Assert.StartsWith("Unknown method torrent.inspect. You can add", add.InspectionProblem, StringComparison.Ordinal);
        engine.Inspect = _ => throw FakeEngine.Refusal("this torrent holds no files");
        add.Text = "magnet:?xt=urn:btih:77";
        await Eventually.True(() => add.InspectionProblem == "This torrent holds no files");
        Assert.True(add.CanSubmit);
        add.Text = "https://a.test/1";
        await Eventually.True(() => !add.HasInspectionProblem);
    }

    [Fact]
    public async Task Only_the_latest_question_is_answered()
    {
        var slow = new TaskCompletionSource<TorrentPreview>();
        engine.Inspect = question => question.Url == Magnet ? slow.Task : Task.FromResult(Preview with { Files = Preview.Files.Take(1).ToList() });
        add.Text = Magnet;
        await Eventually.True(() => engine.Inspections.Count == 1);
        add.Text = "https://a.test/b.torrent";
        await Eventually.True(() => add.Files.HasFiles);
        slow.SetResult(Preview);
        await Task.Delay(50, TestContext.Current.CancellationToken);
        Assert.Equal("1 file, 1.0 kB", add.Files.Summary);
    }

    [Fact]
    public async Task Torrent_files_are_sent_as_a_whole()
    {
        var folder = Directory.CreateTempSubdirectory("ldm-");
        try
        {
            var (good, bad) = (Path.Combine(folder.FullName, "a.torrent"), Path.Combine(folder.FullName, "b.torrent"));
            await File.WriteAllTextAsync(good, "d4:infod4:name1:aee", TestContext.Current.CancellationToken);
            await File.WriteAllTextAsync(bad, "<html>", TestContext.Current.CancellationToken);
            await add.TakeAsync(Offer.FromFiles([good, bad, good]));
            Assert.Equal(["a.torrent"], add.Torrents.Select(torrent => torrent.Name));
            Assert.Equal("“b.torrent” is not a torrent file", add.Error);
            await add.TakeAsync(Offer.FromText("https://a.test/1"));
            Assert.True(await add.SubmitAsync());
            Assert.Equal(["https://a.test/1", ""], Requests.Select(request => request.Url));
            Assert.Equal("ZDQ6aW5mb2Q0Om5hbWUxOmFlZQ==", Requests.Last().Torrent);
        }
        finally
        {
            folder.Delete(recursive: true);
        }
    }
}
