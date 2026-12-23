using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class StatisticsViewModelTests
{
    private static readonly DateTimeOffset Now = new(2026, 12, 23, 12, 0, 0, TimeSpan.Zero);

    private readonly List<DownloadInfo> downloads = [];
    private readonly StatisticsViewModel view;

    public StatisticsViewModelTests() => view = new StatisticsViewModel(new FakeEngine(), () => downloads, TimeZoneInfo.Utc);

    private static string Describe(IEnumerable<NumberRow> numbers) =>
        string.Join(", ", numbers.Select(number => $"{number.Value} {number.Label}"));

    [Fact]
    public void Sums_up_the_days()
    {
        Traffic At(int daysAgo, ulong downloaded, ulong uploaded = 0) => new()
        {
            Hour = Now.AddDays(-daysAgo).ToUnixTimeSeconds(), Downloaded = downloaded, Uploaded = uploaded, Files = 1,
        };
        view.Show(
            new Stats
            {
                Speed = 2_000_000, SpeedHistory = [0, 0, 1_000_000, 3_000_000], TotalDownloaded = 5_000, TotalFiles = 1482,
                Hours = [At(20, 100), At(5, 20, 7), At(0, 3)],
            }, Now);
        Assert.Equal("2.0 MB/s Now, 2.0 MB/s Average, 3.0 MB/s Highest", Describe(view.SpeedNumbers));
        Assert.Equal("3 B Today, 23 B 7 days, 123 B 31 days, 7 B Sent in 31 days", Describe(view.DayNumbers));
        Assert.Equal("5.0 kB Downloaded, 1,482 Files, 0 B Sent", Describe(view.TotalNumbers));
        Assert.Equal(31, view.EachDay?.Days.Count);
        Assert.False(view.KnowsSpace);
    }

    [Fact]
    public void Says_if_the_queue_does_not_fit()
    {
        downloads.Add(Info(1, DownloadState.Queued) with { Total = 400 });
        view.Show(new Stats { FreeSpace = 1000 }, Now);
        Assert.Equal((40.0, false), (view.NeededShare, view.IsShortOfSpace));
        Assert.Equal("1.0 kB Free, 400 B Still needed by the queue", Describe(view.SpaceNumbers));
        view.Show(new Stats { FreeSpace = 100 }, Now);
        Assert.Equal((100.0, "300\u00A0B are missing. Free up space or remove downloads from the queue."), (view.NeededShare, view.SpaceWarning));
    }

    [Fact]
    public void What_is_sent_has_a_line_of_its_own()
    {
        view.Show(new Stats { SpeedHistory = [1, 2], UploadHistory = [0, 5], UploadSpeed = 5 }, Now);
        Assert.Equal("0 B/s Receiving, 5 B/s Sending, 1 B/s Average, 2 B/s Highest", Describe(view.SpeedNumbers));
        Assert.Equal((true, true), (view.SpeedNumbers[0].IsReceived, view.SpeedNumbers[1].IsSent));
    }

    [Theory]
    [InlineData(0x00, 0x5F, 0xB8, false)] // the default blue
    [InlineData(0x10, 0x7C, 0x10, true)] // green looks like orange to some
    [InlineData(0x88, 0x17, 0x98, false)]
    [InlineData(0x68, 0x76, 0x8A, false)]
    [InlineData(0xE8, 0x11, 0x23, true)]
    [InlineData(0xFF, 0x8C, 0x00, true)]
    [InlineData(0xC3, 0x00, 0x52, true)]
    public void The_second_colour_differs_from_the_accent(byte red, byte green, byte blue, bool isWarm)
    {
        Assert.Equal(isWarm, SecondColor.IsWarm(new Rgb(red, green, blue)));
        var second = SecondColor.For(new Rgb(red, green, blue), isDark: false);
        Assert.Equal(isWarm, second.Blue > second.Red);
    }
}
