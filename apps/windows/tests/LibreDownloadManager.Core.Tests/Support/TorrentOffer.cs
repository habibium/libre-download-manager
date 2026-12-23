using System.Diagnostics;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>Somebody on this computer who has the files of two torrents, and a tracker that knows them.</summary>
internal sealed class TorrentOffer : IDisposable
{
    private readonly Process process = Process.Start(new ProcessStartInfo(
        IsolatedEngine.Program(Path.Combine("examples", "offer")), ["0"]) { RedirectStandardOutput = true })!;

    /// <summary>A folder with "Talks", "Slides" and "readme.txt".</summary>
    public async Task<(string Name, string Url, string Magnet)> FolderAsync()
    {
        var lines = new string[3];
        for (var index = 0; index < lines.Length; index++)
        {
            lines[index] = await process.StandardOutput.ReadLineAsync(TestContext.Current.CancellationToken)
                ?? throw new InvalidOperationException("the offer has ended");
        }
        // The rest must not fill the pipe.
        _ = process.StandardOutput.ReadToEndAsync();
        return (lines[0], lines[1], lines[2]);
    }

    public void Dispose()
    {
        process.Kill();
        process.WaitForExit();
        process.Dispose();
    }
}
