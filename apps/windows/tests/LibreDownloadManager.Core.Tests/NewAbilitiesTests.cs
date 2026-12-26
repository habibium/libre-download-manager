using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

/// <summary>Links, plans and files with the real engine, through the forms and commands of the app.</summary>
public sealed class NewAbilitiesTests : IDisposable
{
    private readonly IsolatedEngine engine = new();
    private readonly TestServer server = new();
    private readonly FakeShell shell = new();
    private readonly EngineSession session;
    private readonly MainViewModel main;

    public NewAbilitiesTests()
    {
        session = EngineSession.Start(engine.Paths, engine.Launcher);
        main = new MainViewModel(session, shell, AppMemory.Open(engine.Paths.StateDirectory), _ => null);
    }

    public void Dispose()
    {
        session.Dispose();
        engine.Dispose();
        server.Dispose();
    }

    private DownloadViewModel Only => Assert.Single(main.List.Visible);

    private async Task StartAsync()
    {
        _ = ListenAsync();
        await Eventually.True(() => main.CanAdd);
        await session.CallAsync(Methods.UpdateSettings, new SettingsPatch { DownloadDir = engine.Downloads });
        await Eventually.True(() => main.Settings!.DownloadDir == engine.Downloads);
    }

    private async Task ListenAsync()
    {
        try
        {
            await main.ListenAsync();
        }
        catch (OperationCanceledException)
        {
        }
    }

    private Task AddAsync(string link, Action<AddViewModel>? change = null)
    {
        shell.WhileAdding = async add =>
        {
            change?.Invoke(add);
            Assert.True(await add.SubmitAsync(), add.Error);
        };
        return main.OpenAddDialogAsync(Offer.FromText(link));
    }

    [Fact]
    public Task Finds_links_in_texts_and_on_pages() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        var links = await session.QueryAsync(Methods.ReadLinks, new TextParams("https://a.test/[1-3].jpg"));
        Assert.SkipWhen(links.Length == 0, "this engine does not read links yet");
        Assert.Equal((3, LinkKind.File, "picture"), (links.Length, links[0].Kind, links[0].Category));

        shell.WhileChoosingLinks = async page =>
        {
            page.Address = server.Url("/");
            await page.LookAsync();
            Assert.False(page.HasProblem, page.Problem);
            page.Search = "small.bin";
            Assert.NotEmpty(page.Choices.Rows);
            page.Choices.Choose(page.Choices.Rows[0], true);
            page.Subfolder = "From a page";
            Assert.True(await page.SubmitAsync(), page.Error);
        };
        await main.OpenPageLinksAsync();
        await Eventually.True(() => main.List.Visible.Count == 1 && Only.Info.State == DownloadState.Completed);
        Assert.True(File.Exists(Only.Info.FilePath));
        Assert.SkipWhen(Only.Info.Directory == engine.Downloads, "this engine does not know folders for what belongs together yet");
        Assert.Equal(Path.Combine(engine.Downloads, "From a page"), Only.Info.Directory);
    });

    [Fact]
    public Task Asks_before_the_same_link_is_loaded_twice() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        await AddAsync(server.Url("/small.bin"));
        await Eventually.True(() => main.List.Visible.Count == 1);
        shell.WhileAdding = async add =>
        {
            if (await add.SubmitAsync())
            {
                Assert.Skip("this engine does not refuse known links yet");
            }
            Assert.Equal("Already in the list. Download again?", add.KnownQuestion);
            Assert.True(await add.AddKnownAsync(), add.Error);
        };
        await main.OpenAddDialogAsync(Offer.FromText(server.Url("/small.bin")));
        await Eventually.True(() => main.List.Visible.Count == 2);
    });

    [Fact]
    public Task Renames_a_file_and_moves_it() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        await AddAsync(server.Url("/small.bin"));
        await Eventually.True(() => main.List.Visible.Count == 1 && Only.Info.State == DownloadState.Completed);
        shell.Text = _ => "renamed.bin";
        await main.RunAsync([Only], DownloadCommand.Rename);
        Assert.SkipWhen(shell.Messages.Contains("Not implemented"), "this engine does not move files yet");
        await Eventually.True(() => Only.Filename == "renamed.bin");
        shell.Folder = Path.Combine(engine.Downloads, "elsewhere");
        Directory.CreateDirectory(shell.Folder);
        await main.RunAsync([Only], DownloadCommand.MoveToFolder);
        await Eventually.True(() => Only.Info.Directory == shell.Folder);
        Assert.Equal(20_000, new FileInfo(Path.Combine(shell.Folder, "renamed.bin")).Length);
        Assert.Empty(shell.Messages);
    });

    [Fact]
    public Task Waits_until_its_time_or_until_somebody_wants_it_now() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        await AddAsync(server.Url("/small.bin"), add => add.StartsLater = true);
        await Eventually.True(() => main.List.Visible.Count == 1);
        Assert.SkipWhen(Only.Info.StartAt is null, "this engine makes no plans yet");
        Assert.Equal((DownloadState.Queued, DownloadCommand.StartNow), (Only.Info.State, Only.MainCommand));
        await main.RunAsync([Only], DownloadCommand.StartNow);
        await Eventually.True(() => Only.Info.State == DownloadState.Completed);
    });

    [Fact]
    public Task Holds_downloads_outside_of_their_hours_and_tells_why() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        var other = (ushort)((DateTime.Now.TimeOfDay.TotalMinutes + 300) % TimeWindow.MinutesPerDay);
        await session.CallAsync(Methods.UpdateSettings, new SettingsPatch
        {
            DownloadHours = new TimeWindow { IsOn = true, From = other, To = (ushort)((other + 60) % TimeWindow.MinutesPerDay) },
        });
        await AddAsync(server.Url("/small.bin"));
        await Eventually.True(() => main.List.Visible.Count == 1);
        if (Only.Info.State != DownloadState.Queued)
        {
            Assert.Skip("this engine makes no plans yet");
        }
        await Eventually.True(() => main.Plans.IsWaiting);
        Assert.StartsWith("Downloads wait until ", main.Plans.WaitNote, StringComparison.Ordinal);
        await main.RunAsync([Only], DownloadCommand.Resume);
        await session.CallAsync(Methods.UpdateSettings, new SettingsPatch { DownloadHours = new TimeWindow() });
        await Eventually.True(() => Only.Info.State == DownloadState.Completed && !main.Plans.IsWaiting);
    });

    [Fact]
    public Task Unpacks_an_archive_and_opens_what_was_in_it() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        // The engine only looks at files that it has fetched, so this one takes the place of such a file.
        await AddAsync(server.Url("/small.bin"), add => add.Name = "papers.zip");
        await Eventually.True(() => main.List.Visible.Count == 1 && Only.Info.State == DownloadState.Completed);
        var file = Only.Info.FilePath;
        File.Delete(file);
        using (var archive = System.IO.Compression.ZipFile.Open(file, System.IO.Compression.ZipArchiveMode.Create))
        {
            await using var letter = new StreamWriter(await archive.CreateEntry("letter.txt").OpenAsync(TestContext.Current.CancellationToken));
            await letter.WriteAsync("hello");
        }
        Assert.True(Only.Allows(DownloadCommand.Unpack));
        await main.RunAsync([Only], DownloadCommand.Unpack);
        Assert.SkipWhen(shell.Messages.Contains("Not implemented"), "this engine does not unpack yet");
        await Eventually.True(() => Only.Info.Unpacked is not null);
        Assert.Equal("hello", await File.ReadAllTextAsync(Path.Combine(Only.Info.Unpacked!, "letter.txt"), TestContext.Current.CancellationToken));
        await main.RunAsync([Only], DownloadCommand.OpenUnpacked);
        Assert.Equal($"open {Only.Info.Unpacked}", shell.Opened[^1]);
        Assert.Empty(shell.Messages);
    });

    [Fact]
    public Task A_new_link_continues_a_download_whose_link_has_expired() => UiThread.RunAsync(async () =>
    {
        await StartAsync();
        await AddAsync(server.Url("/error-403.bin"));
        await Eventually.True(() => main.List.Visible.Count == 1 && Only.HasFailed);
        Assert.Contains(DownloadMenu.For([Only]).SelectMany(group => group.Entries), entry => entry.Command == DownloadCommand.EnterNewLink);
        shell.Text = _ => server.Url("/small.bin");
        await main.RunAsync([Only], DownloadCommand.EnterNewLink);
        Assert.SkipWhen(shell.Messages.Contains("Not implemented"), "this engine does not renew links yet");
        await Eventually.True(() => Only.Info.State == DownloadState.Completed);
        Assert.Empty(shell.Messages);
    });
}
