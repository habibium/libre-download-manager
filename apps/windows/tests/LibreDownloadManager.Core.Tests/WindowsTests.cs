using System.Runtime.Versioning;
using LibreDownloadManager.Core.Windows;

namespace LibreDownloadManager.Core.Tests;

/// <summary>Services of Windows, also as far as Wine has them.</summary>
[SupportedOSPlatform("windows")]
public class WindowsTests
{
    [Fact]
    public void Files_have_the_icon_of_their_type()
    {
        Assert.SkipUnless(OperatingSystem.IsWindows(), "needs the shell of Windows");
        var icon = ShellIcon.Load("report.txt");
        Assert.NotNull(icon);
        Assert.Equal((icon.Width, icon.Width * icon.Height * 4), (icon.Height, icon.Pixels.Length));
        Assert.Contains(icon.Pixels, value => value > 0);
        Assert.NotEqual(icon.Pixels, ShellIcon.Load("folder", isFolder: true)?.Pixels);
    }

    [Fact]
    public async Task Files_go_to_the_recycle_bin()
    {
        Assert.SkipUnless(OperatingSystem.IsWindows(), "needs the shell of Windows");
        var folder = Directory.CreateTempSubdirectory("ldm-");
        var file = Path.Combine(folder.FullName, "a b.txt");
        await File.WriteAllTextAsync(file, "x", TestContext.Current.CancellationToken);
        Assert.True(await RecycleBin.MoveAsync(file));
        Assert.True(await RecycleBin.MoveAsync(folder.FullName));
        Assert.False(folder.Exists && Directory.Exists(folder.FullName));
        Assert.False(await RecycleBin.ExistsForAsync(@"\\server\share\x"));
    }

    [Fact]
    public void Old_icons_become_transparent_through_their_mask()
    {
        byte[] pixels = [10, 20, 30, 0, 10, 20, 30, 0];
        ShellIcon.Premultiply(pixels, [0, 0, 0, 0, 255, 255, 255, 0]);
        Assert.Equal([10, 20, 30, 255, 0, 0, 0, 0], pixels);
        pixels = [100, 200, 50, 128];
        ShellIcon.Premultiply(pixels, new byte[4]);
        Assert.Equal([50, 100, 25, 128], pixels);
    }
}
