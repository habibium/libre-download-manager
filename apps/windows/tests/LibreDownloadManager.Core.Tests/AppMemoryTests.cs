namespace LibreDownloadManager.Core.Tests;

public sealed class AppMemoryTests : IDisposable
{
    private readonly string folder = Directory.CreateTempSubdirectory("ldm-").FullName;

    public void Dispose() => Directory.Delete(folder, recursive: true);

    [Fact]
    public void Remembers_over_a_restart()
    {
        AppMemory.Open(folder).Change(memories => memories with { KnowsBrowser = true, WindowWidth = 900 });
        Assert.Equal(new Memories { KnowsBrowser = true, WindowWidth = 900 }, AppMemory.Open(folder).Memories);
    }

    [Fact]
    public void Does_without_a_readable_file()
    {
        File.WriteAllText(Path.Combine(folder, "windows-app.json"), "{ broken");
        Assert.Equal(new Memories(), AppMemory.Open(folder).Memories);
        var memory = AppMemory.Open(Path.Combine(folder, "missing"));
        memory.Change(memories => memories with { KnowsBrowser = true });
        Assert.True(memory.Memories.KnowsBrowser);
    }
}
