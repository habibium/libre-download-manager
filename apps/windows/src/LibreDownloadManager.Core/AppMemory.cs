using System.Text.Json;
using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core;

/// <summary>What the app itself remembers, next to the state of the engine.</summary>
public sealed class AppMemory
{
    private const string File = "windows-app.json";

    private readonly string path;

    private AppMemory(string path, Memories memories)
    {
        this.path = path;
        Memories = memories;
    }

    public Memories Memories { get; private set; }

    public static AppMemory Open(string stateDirectory)
    {
        var path = Path.Combine(stateDirectory, File);
        try
        {
            using var file = System.IO.File.OpenRead(path);
            var memories = JsonSerializer.Deserialize(file, MemoriesJson.Default.Memories);
            return new AppMemory(path, memories ?? new Memories());
        }
        catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
        {
            // Without the file, everything has its default.
            return new AppMemory(path, new Memories());
        }
    }

    public void Change(Func<Memories, Memories> change)
    {
        var changed = change(Memories);
        if (changed == Memories)
        {
            return;
        }
        Memories = changed;
        try
        {
            System.IO.File.WriteAllBytes(path, JsonSerializer.SerializeToUtf8Bytes(changed, MemoriesJson.Default.Memories));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            // Not worth a message: at worst a hint shows up again.
        }
    }
}

public sealed record Memories
{
    /// <summary>In units of 1/96 inch. Null for the usual size.</summary>
    public int? WindowWidth { get; init; }
    public int? WindowHeight { get; init; }
    public bool IsMaximized { get; init; }
    public bool HidesDetails { get; init; }
    /// <summary>The user knows how downloads get here from the browser, or does not want to.</summary>
    public bool KnowsBrowser { get; init; }
    /// <summary>The newest download the app knew when it was last open.</summary>
    public ulong? NewestDownload { get; init; }
    /// <summary>Links that were copied elsewhere are offered when the window gets the focus.</summary>
    public bool OffersClipboard { get; init; } = true;
    /// <summary>Of the text that was offered last. The text itself is nobody's business.</summary>
    public string? ClipboardHash { get; init; }
}

[JsonSerializable(typeof(Memories))]
internal sealed partial class MemoriesJson : JsonSerializerContext;
