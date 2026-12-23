using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Protocol.DownloadState;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class DetailsViewModelTests
{
    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly DetailsViewModel view;

    public DetailsViewModelTests() => view = new DetailsViewModel(engine, shell);

    private string? FactNamed(string label) => view.Facts.FirstOrDefault(fact => fact.Label == label)?.Value;

    private static readonly DownloadDetails Running = new()
    {
        Map = [100, 50, 0, 0],
        SpeedHistory = [1_000_000, 3_000_000],
        AverageSpeed = 2_000_000,
        PeakSpeed = 3_000_000,
        ActiveSeconds = 130,
        Connections = [new Connection { Position = 30, Speed = 1_000_000 }, new Connection { Position = 60, Speed = 2_000_000 }],
        Sources =
        [
            new Source { Host = "a.test", State = SourceState.Active, Connections = 2, Speed = 3_000_000, Downloaded = 30 },
            new Source { Host = "b.test", Role = SourceRole.Mirror, State = SourceState.Slow, Downloaded = 10, Note = "20 times slower than the others" },
            new Source { Host = "c.test", Role = SourceRole.Proxy },
        ],
        Checksum = "sha256:9f86",
    };

    [Fact]
    public async Task Asks_only_while_it_is_visible()
    {
        view.Show(new DownloadViewModel(Info(1, Downloading)));
        await Task.Delay(50, TestContext.Current.CancellationToken);
        Assert.False(view.ShowsSpeed);
        engine.Details = Running;
        view.IsOpen = true;
        await Eventually.True(() => view.ShowsSpeed);
        view.Show(null);
        Assert.False(view.HasDownload);
    }

    [Fact]
    public void Shows_a_running_download()
    {
        view.Show(new DownloadViewModel(Info(1, Downloading, 40) with { Speed = 2_500_000, Priority = Priority.High, Resumable = true }));
        view.Take(Running);
        Assert.Equal("Downloading · High priority", view.Headline);
        Assert.Equal("40 B of 100 B · 40\u00A0%", view.Progress);
        Assert.Equal(["2.5 MB/s Now", "2.0 MB/s Average", "3.0 MB/s Highest"], view.SpeedNumbers.Select(number => $"{number.Value} {number.Label}"));
        Assert.Equal("2 connections with 1.0\u00A0MB/s to 2.0\u00A0MB/s each", view.PartsText);
        Assert.Equal((true, true), (view.ShowsParts, view.ShowsConnections));
        Assert.Equal(
            [
                "a.test, Original server · 2 connections, 3.0 MB/s, 75\u00A0% of the file",
                "b.test, Mirror · 20 times slower than the others, 25\u00A0% of the file",
                "c.test, Proxy · Not needed so far",
            ],
            view.Sources.Select(source => source.Spoken));
        Assert.Equal(["Link", "Folder", "Time taken", "Can be resumed", "SHA-256 checksum, compared at the end"], view.Facts.Select(fact => fact.Label));
        Assert.Equal("2\u00A0min 10\u00A0s with 2.0\u00A0MB/s on average", FactNamed("Time taken"));
    }

    [Fact]
    public void Rows_stay_while_their_values_change()
    {
        view.Show(new DownloadViewModel(Info(1, Downloading, 40)));
        view.Take(Running);
        var (source, fact, number) = (view.Sources[0], view.Facts[0], view.SpeedNumbers[0]);
        view.Take(Running with { Sources = [Running.Sources[0] with { Speed = 5 }], AverageSpeed = 1 });
        Assert.Same(source, Assert.Single(view.Sources));
        Assert.Equal("5 B/s", source.Speed);
        Assert.Same(fact, view.Facts[0]);
        Assert.Same(number, view.SpeedNumbers[0]);
    }

    [Fact]
    public void Leaves_out_what_a_finished_download_does_not_have()
    {
        view.Show(new DownloadViewModel(Info(1, Completed, 100) with { Verified = true, FinishedAt = 1_800_000_000 }));
        view.Take(new DownloadDetails { Checksum = "sha256:9f86" });
        Assert.Equal((false, false, false, false), (view.ShowsSpeed, view.ShowsParts, view.ShowsSources, view.HasFailed));
        Assert.Equal("9f86", FactNamed("SHA-256 checksum, verified"));
        Assert.NotNull(FactNamed("Finished"));
        view.Copy(view.Facts.Single(fact => fact.CanCopy && fact.Label.StartsWith("SHA", StringComparison.Ordinal)));
        Assert.Equal(["copy 9f86"], shell.Opened);
    }

    [Fact]
    public void A_failure_comes_with_its_reason_and_the_next_steps()
    {
        view.Show(new DownloadViewModel(Info(1, Failed, 50) with { Error = "the server answered 403 Forbidden" }));
        Assert.Equal((true, "The server answered 403 Forbidden", "Failed"), (view.HasFailed, view.Problem, view.Headline));
        Assert.Equal(["Open in browser", "Retry"], view.Remedies.Select(remedy => remedy.Label));
        Assert.StartsWith("The page may want you to sign in", view.Hint, StringComparison.Ordinal);
    }

    private static DownloadDetails Torrent(params TorrentFile[] files) => new()
    {
        Torrent = new TorrentDetails
        {
            InfoHash = "abc", Files = files, KnownPeers = 59,
            Peers = [.. Enumerable.Range(1, 12).Select(n => new Peer { Address = $"192.0.2.{n}", Speed = (ulong)n, Progress = 0.5 })],
        },
    };

    [Fact]
    public void Peers_are_shown_a_few_at_first()
    {
        view.Show(new DownloadViewModel(Info(1, Downloading) with { Kind = DownloadKind.Torrent }));
        view.Take(Torrent());
        Assert.Equal((8, "12 connected of 59 known", "Show all 12", true), (view.Peers.Count, view.PeersText, view.PeersAction, view.IsLookingForFiles));
        Assert.Equal("192.0.2.1, Unknown program · has 50\u00A0%, 1 B/s received", view.Peers[0].Spoken);
        view.ToggleAllPeers();
        Assert.Equal((12, "Show fewer"), (view.Peers.Count, view.PeersAction));
    }

    [Fact]
    public async Task Another_choice_of_files_is_sent_once()
    {
        var files = new[] { File(0), File(1), File(2) };
        view.Show(new DownloadViewModel(Info(1, Downloading) with { Kind = DownloadKind.Torrent }));
        view.Take(Torrent(files));
        view.Files.Choose(view.Files.Rows[0], false);
        view.Files.Choose(view.Files.Rows[1], false);
        // The engine answers with what it knew before.
        view.Take(Torrent(files));
        await Eventually.True(() => engine.Calls.Count > 0);
        var sent = Assert.IsType<SelectFilesParams>(Assert.Single(engine.Calls).Params);
        Assert.Equal([2U], sent.Files);

        view.Files.Choose(view.Files.Rows[2], false);
        await Eventually.True(() => shell.Notices.Count > 0);
        Assert.Equal("At least one file has to be chosen", shell.Notices[0]!.Text);
        Assert.Equal(3, view.Files.Chosen.Count);

        static TorrentFile File(uint index) => new() { Index = index, Path = $"{index}.bin", Size = 10, Selected = true };
    }
}
