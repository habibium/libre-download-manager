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
    [InlineData(Seeding, DownloadCommand.Pause, "Stop seeding", DownloadCommand.Open)]
    [InlineData(Checking, DownloadCommand.Pause, "Pause", DownloadCommand.Pause)]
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

    [Fact]
    public void Stopping_a_live_stream_is_no_pause()
    {
        var live = Info(1, Downloading) with { Kind = DownloadKind.Media };
        var download = new DownloadViewModel(live);
        Assert.Equal("Pause", download.MainLabel);
        var changes = new List<string?>();
        download.PropertyChanged += (_, change) => changes.Add(change.PropertyName);
        download.Update(live with { Total = null });
        Assert.Equal("Stop recording", download.MainLabel);
        Assert.Contains(nameof(download.MainLabel), changes);
    }

    [Fact]
    public void The_button_of_a_failed_download_helps_with_the_reason()
    {
        var download = new DownloadViewModel(Info(1, Failed) with { Error = "the disk is full" });
        Assert.Equal((DownloadCommand.FreeSpace, "Free up space"), (download.MainCommand, download.MainLabel));
        Assert.Equal(
            [DownloadCommand.FreeSpace, DownloadCommand.ChooseFolder, DownloadCommand.Resume], download.Advice!.Remedies);
    }

    [Theory]
    [InlineData(Downloading, "Pause, Start later…, Limit speed…|Priority: High, *Normal, Low|Rename…, Move to folder…, Copy link|Cancel, Remove from list")]
    [InlineData(Paused, "Resume, Start later…, Limit speed…|Priority: High, *Normal, Low|Rename…, Move to folder…, Copy link|Cancel, Remove from list")]
    [InlineData(Failed, "Retry, Start over, Enter new link…|Priority: High, *Normal, Low|Rename…, Move to folder…, Copy link|Cancel, Remove from list")]
    [InlineData(Cancelled, "Download again|Priority: High, *Normal, Low|Rename…, Move to folder…, Copy link|Remove from list")]
    [InlineData(Completed, "Open, Show in Explorer|Rename…, Move to folder…, Copy link|Remove from list, Move file to Recycle Bin")]
    [InlineData(Seeding, "Open, Show in Explorer, Stop seeding|Rename…, Move to folder…, Copy link|Remove from list, Move file to Recycle Bin")]
    public void The_menu_offers_what_is_possible(DownloadState state, string expected) =>
        Assert.Equal(expected, Describe(DownloadMenu.For([new DownloadViewModel(Info(1, state))])));

    [Fact]
    public void The_menu_of_several_downloads_offers_what_one_of_them_can_do()
    {
        DownloadViewModel Of(ulong id, DownloadState state, Priority priority = Priority.Normal) =>
            new(Info(id, state) with { Priority = priority });
        Assert.Equal(
            "Pause, Resume|Priority: High, Normal, Low|Move to folder…, Copy links|Remove from list",
            Describe(DownloadMenu.For([Of(1, Downloading), Of(2, Paused, Priority.High)])));
        Assert.Equal("Move to folder…, Copy links|Remove from list", Describe(DownloadMenu.For([Of(1, Completed), Of(2, Completed)])));
        Assert.Empty(DownloadMenu.For([]));
    }

    private static string Describe(IReadOnlyList<MenuGroup> menu) => string.Join('|', menu.Select(group =>
        (group.Title is null ? "" : $"{group.Title}: ")
        + string.Join(", ", group.Entries.Select(entry => (entry.IsChecked ? "*" : "") + entry.Label))));

    [Fact]
    public void Screen_readers_hear_what_symbols_show()
    {
        var download = new DownloadViewModel(Info(1, Paused, 50) with { Priority = Priority.High, Verified = true });
        Assert.Equal("Paused, 50\u00A0%, high priority, verified", download.Spoken);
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
