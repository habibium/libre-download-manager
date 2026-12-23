using System.Text;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

/// <summary>Torrents against the real engine, with nobody there who has the files.</summary>
public sealed class TorrentTests : IDisposable
{
    private static readonly string Content = Convert.ToBase64String(Torrent("Holiday", ("a.bin", 20_000), ("docs/b.txt", 100), ("c.iso", 40_000)));

    private readonly IsolatedEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly EngineSession session;
    private readonly MainViewModel main;

    public TorrentTests()
    {
        session = EngineSession.Start(engine.Paths, engine.Launcher);
        shell.Folder = engine.Downloads;
        main = new MainViewModel(session, shell, AppMemory.Open(engine.Paths.StateDirectory));
    }

    public void Dispose()
    {
        session.Dispose();
        engine.Dispose();
    }

    private static byte[] Torrent(string name, params (string Path, int Size)[] files)
    {
        const int pieceLength = 16_384;
        var pieces = (files.Sum(file => file.Size) + pieceLength - 1) / pieceLength;
        var list = string.Concat(files.Select(file =>
            $"d6:lengthi{file.Size}e4:pathl{string.Concat(file.Path.Split('/').Select(Text))}ee"));
        return Encoding.ASCII.GetBytes(
            $"d4:infod5:filesl{list}e4:name{Text(name)}12:piece lengthi{pieceLength}e6:pieces{Text(new string('x', pieces * 20))}ee");

        static string Text(string text) => $"{text.Length}:{text}";
    }

    private async Task ListenAsync()
    {
        await foreach (var message in session.Messages.ReadAllAsync(TestContext.Current.CancellationToken))
        {
            main.Receive(message);
        }
    }

    /// <summary>Adds the torrent through the dialog, once its files are listed.</summary>
    private async Task<DownloadViewModel> AddAsync(Action<AddViewModel> change)
    {
        var file = Path.Combine(engine.Downloads, "holiday.torrent");
        await File.WriteAllBytesAsync(file, Convert.FromBase64String(Content), TestContext.Current.CancellationToken);
        _ = ListenAsync();
        await Eventually.True(() => main.CanAdd);
        shell.WhileAdding = async add =>
        {
            await Eventually.True(() => add.Files.HasFiles);
            await add.PickFolderAsync();
            change(add);
            Assert.True(await add.SubmitAsync(), add.Error);
        };
        await main.OpenAddDialogAsync(Offer.FromFiles([file]));
        await Eventually.True(() => main.List.Visible.Count == 1);
        return main.List.Visible[0];
    }

    [Fact]
    public Task Chooses_files_before_and_after_adding() => UiThread.RunAsync(async () =>
    {
        var download = await AddAsync(add =>
        {
            Assert.Equal($"3 files, {Format.Size(60_100)}", add.Files.Summary);
            add.Files.Choose(add.Files.Rows.First(row => row.Name == "c.iso"), isChosen: false);
        });
        Assert.Equal((DownloadKind.Torrent, "Holiday"), (download.Info.Kind, download.Filename));
        Assert.True(download.IsFolder);

        main.Details.Show(download);
        main.Details.IsOpen = true;
        await Eventually.True(() => main.Details.Files.HasFiles);
        Assert.Equal($"2 of 3 files, {Format.Size(20_100)}", main.Details.Files.Summary);

        main.Details.Files.ChooseAll();
        await Eventually.True(() => download.Info.Total == 60_100);
        await Eventually.True(() => main.Details.Files.AreAllChosen);
        Assert.DoesNotContain(shell.Notices, notice => notice?.IsError == true);
    });

    [Fact]
    public Task Adding_a_torrent_again_leads_to_the_one_that_is_there() => UiThread.RunAsync(async () =>
    {
        var download = await AddAsync(_ => { });
        var again = await session.AddAsync(new AddRequest { Torrent = Content });
        Assert.Equal(download.Id, again.Id);
    });

    [Fact]
    public Task A_search_for_the_files_of_a_magnet_link_can_be_given_up() => UiThread.RunAsync(async () =>
    {
        _ = ListenAsync();
        await Eventually.True(() => main.CanAdd);
        using var patience = new CancellationTokenSource(TimeSpan.FromMilliseconds(300));
        var link = new InspectParams(Url: $"magnet:?xt=urn:btih:{new string('a', 40)}");
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() => session.InspectAsync(link, patience.Token));
        // Other calls do not wait for it.
        Assert.Equal(0UL, (await session.QueryAsync(Methods.Stats, new Empty())).Speed);
    });

    [Fact]
    public Task Says_what_is_wrong_with_a_torrent() => UiThread.RunAsync(async () =>
    {
        _ = ListenAsync();
        await Eventually.True(() => main.CanAdd);
        var broken = new InspectParams(Torrent: Convert.ToBase64String("d4:name4:testee"u8));
        var error = await Assert.ThrowsAsync<EngineException>(
            () => session.InspectAsync(broken, TestContext.Current.CancellationToken));
        Assert.StartsWith("This ", error.Message, StringComparison.Ordinal);
    });
}
