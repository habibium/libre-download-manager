using System.Diagnostics;

namespace LibreDownloadManager.Core.Tests.Support;

internal static class Eventually
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(30);

    public static async Task True(Func<bool> condition)
    {
        var watch = Stopwatch.StartNew();
        while (!condition())
        {
            Assert.True(watch.Elapsed < Patience, "waited in vain");
            await Task.Delay(5, TestContext.Current.CancellationToken);
        }
    }
}
