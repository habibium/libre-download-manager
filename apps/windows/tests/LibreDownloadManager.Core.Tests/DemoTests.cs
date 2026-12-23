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
}
