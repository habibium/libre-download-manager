using LibreDownloadManager.Core.Protocol;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class SpaceCheckTests
{
    private const ulong GB = 1_000_000_000;

    [Fact]
    public void Only_downloads_that_will_run_need_space()
    {
        var needs = SpaceCheck.NeedsOf(
        [
            With(1, DownloadState.Downloading, "/a"), With(2, DownloadState.Queued, "/a"),
            With(3, DownloadState.Paused, "/a"), With(4, DownloadState.Completed, "/a"),
            With(5, DownloadState.Retrying, "/b"), With(6, DownloadState.Downloading, "/c") with { Total = null },
        ]);
        Assert.Equal([("/a", 1400UL), ("/b", 700UL), ("/c", 0UL)], needs.Select(need => (need.Key, need.Value)));

        static DownloadInfo With(ulong id, DownloadState state, string folder) =>
            Info(id, state, 300) with { Directory = folder, Total = 1000 };
    }

    [Fact]
    public void Folders_on_one_drive_share_its_space()
    {
        var needs = new Dictionary<string, ulong> { ["C:/a"] = 6 * GB, ["C:/b"] = 6 * GB, ["D:/c"] = 6 * GB };
        Assert.Null(SpaceCheck.Find(needs, folder => new Drive(folder, 10 * GB)));
        Assert.Equal(
            new Shortage("C:/a", 2 * GB + 50_000_000), SpaceCheck.Find(needs, folder => new Drive(folder[..2], 10 * GB)));
        Assert.Null(SpaceCheck.Find(needs, _ => null));
    }

    [Fact]
    public void The_drive_that_lacks_most_is_named()
    {
        var needs = new Dictionary<string, ulong> { ["/a"] = 5, ["/b"] = 900, ["/c"] = 0 };
        Assert.Equal("/b", SpaceCheck.Find(needs, folder => new Drive(folder, 0))?.Folder);
    }

    [Fact]
    public void The_drive_of_this_folder_is_known()
    {
        Assert.True(SpaceCheck.DriveOf(Path.GetTempPath())?.Free > 0);
        Assert.Null(SpaceCheck.DriveOf("relative"));
    }
}
