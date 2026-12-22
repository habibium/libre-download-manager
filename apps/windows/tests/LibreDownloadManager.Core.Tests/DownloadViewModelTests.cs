using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Protocol.DownloadState;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class DownloadViewModelTests
{
    [Theory]
    [InlineData("report.pdf", "report", ".pdf")]
    [InlineData("archive.tar.gz", "archive.tar", ".gz")]
    [InlineData("README", "README", "")]
    [InlineData(".gitignore", ".gitignore", "")]
    [InlineData("Dr. Strangelove remastered", "Dr. Strangelove remastered", "")]
    [InlineData("বাংলা naïve ☕.zip", "বাংলা naïve ☕", ".zip")]
    public void The_end_of_a_name_stays_apart(string name, string start, string end)
    {
        var download = new DownloadViewModel(Info(1) with { Filename = name });
        Assert.Equal((start, end), (download.NameStart, download.NameEnd));
    }

    [Theory]
    [InlineData(Completed, DownloadCommand.ShowInExplorer, "Show in Explorer", DownloadCommand.Open)]
    [InlineData(Paused, DownloadCommand.Resume, "Resume", DownloadCommand.Resume)]
    [InlineData(Failed, DownloadCommand.Resume, "Retry", DownloadCommand.Resume)]
    [InlineData(Cancelled, DownloadCommand.Resume, "Download again", DownloadCommand.Resume)]
    [InlineData(Queued, DownloadCommand.Pause, "Pause", DownloadCommand.Pause)]
    [InlineData(Retrying, DownloadCommand.Pause, "Pause", DownloadCommand.Pause)]
    public void The_button_fits_the_state(
        DownloadState state, DownloadCommand main, string label, DownloadCommand activation)
    {
        var download = new DownloadViewModel(Info(1, state));
        Assert.Equal((main, label, activation), (download.MainCommand, download.MainLabel, download.DefaultCommand));
        Assert.True(download.Allows(main));
    }

    [Theory]
    [InlineData(Downloading, "Pause, Limit speed…|Copy link|Cancel, Remove from list")]
    [InlineData(Paused, "Resume, Limit speed…|Copy link|Cancel, Remove from list")]
    [InlineData(Failed, "Retry|Copy link|Cancel, Remove from list")]
    [InlineData(Cancelled, "Download again|Copy link|Remove from list")]
    [InlineData(Completed, "Open, Show in Explorer|Copy link|Remove from list, Delete file…")]
    public void The_menu_offers_what_is_possible(DownloadState state, string expected)
    {
        var menu = new DownloadViewModel(Info(1, state)).Menu;
        Assert.Equal(expected, string.Join('|', menu.Select(group => string.Join(", ", group.Select(entry => entry.Label)))));
    }

    [Fact]
    public void Finished_downloads_and_unknown_lengths_have_no_bar()
    {
        Assert.True(new DownloadViewModel(Info(1, Paused, 50)).ShowsProgress);
        Assert.False(new DownloadViewModel(Info(1, Completed, 100)).ShowsProgress);
        Assert.False(new DownloadViewModel(Info(1, Downloading, 50) with { Total = null }).ShowsProgress);
        Assert.Equal(100, new DownloadViewModel(Info(1, Downloading) with { Total = 0 }).Progress);
    }

    [Fact]
    public void Progress_is_told_apart_from_state_changes()
    {
        var download = new DownloadViewModel(Info(1, Downloading));
        Assert.True(download.IsMereProgress(Info(1, Downloading, 50)));
        Assert.False(download.IsMereProgress(Info(1, Completed)));
        Assert.False(download.IsMereProgress(Info(1, Downloading) with { Filename = "b" }));
    }
}
