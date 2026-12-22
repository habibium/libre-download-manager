using System.Diagnostics;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>A running <c>ldm-testserver</c>. Its index page lists what it serves.</summary>
public sealed class TestServer : IDisposable
{
    private const string Greeting = "Index: ";

    private readonly Process process;
    private readonly string address;

    public TestServer()
    {
        process = Process.Start(new ProcessStartInfo(IsolatedEngine.Program("ldm-testserver"), ["--port", "0"])
        {
            RedirectStandardOutput = true,
        })!;
        var line = process.StandardOutput.ReadLine();
        Assert.StartsWith(Greeting, line, StringComparison.Ordinal);
        address = line![Greeting.Length..].TrimEnd('/');
        // The rest of the list must not fill the pipe.
        _ = process.StandardOutput.ReadToEndAsync();
    }

    public string Url(string path) => address + path;

    public void Dispose()
    {
        process.Kill();
        process.WaitForExit();
        process.Dispose();
    }
}
