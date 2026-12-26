using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

[JsonConverter(typeof(SnakeCaseConverter<MediaFormat>))]
public enum MediaFormat
{
    Best,
    /// <summary>MP4 that also plays on televisions and old devices.</summary>
    Compatible,
    /// <summary>Only the sound, as the site has it.</summary>
    Audio,
    Mp3,
}

/// <summary>Always complete: what is missing would be taken from the settings.</summary>
public sealed record MediaRequest
{
    public MediaFormat Format { get; init; }
    /// <summary>Lines of the picture, such as 1080. Null for the best of all.</summary>
    [JsonIgnore(Condition = JsonIgnoreCondition.Never)]
    public uint? MaxHeight { get; init; }
    /// <summary>Languages, such as <c>en</c>.</summary>
    public Sequence<string> Subtitles { get; init; } = [];
}

/// <summary>What a page offers, before anything is fetched.</summary>
public sealed record MediaPreview
{
    /// <summary>To add it with.</summary>
    public string Url { get; init; } = "";
    public string Title { get; init; } = "";
    public string Author { get; init; } = "";
    public string Site { get; init; } = "";
    /// <summary>In seconds.</summary>
    public ulong? Duration { get; init; }
    public bool IsLive { get; init; }
    /// <summary>JPEG, PNG or WebP in Base64.</summary>
    public string? Thumbnail { get; init; }
    /// <summary>The best first. Empty if there is only sound.</summary>
    public IReadOnlyList<MediaQuality> Qualities { get; init; } = [];
    public ulong? AudioSize { get; init; }
    public IReadOnlyList<Subtitle> Subtitles { get; init; } = [];
    /// <summary>Of a playlist or channel. Each becomes a download of its own.</summary>
    public IReadOnlyList<MediaEntry> Entries { get; init; } = [];
}

public sealed record MediaQuality
{
    /// <summary>Of the shorter side. 0 if the site does not tell.</summary>
    public uint Height { get; init; }
    public uint Fps { get; init; }
    public ulong? Size { get; init; }
}

public sealed record Subtitle
{
    public string Language { get; init; } = "";
    public string Name { get; init; } = "";
    /// <summary>Written by a program.</summary>
    public bool IsAutomatic { get; init; }
}

public sealed record MediaEntry
{
    public string Url { get; init; } = "";
    public string Title { get; init; } = "";
    public ulong? Duration { get; init; }
}

/// <summary>Empty until the page has been read.</summary>
public sealed record MediaDetails
{
    public string Title { get; init; } = "";
    public string Author { get; init; } = "";
    public string Site { get; init; } = "";
    public ulong? Duration { get; init; }
    /// <summary>Such as "1080p60 · VP9 · Opus".</summary>
    public string Quality { get; init; } = "";
}

/// <summary>The programs that fetch videos.</summary>
public sealed record MediaTools
{
    public bool IsSupported { get; init; }
    /// <summary>All that is required is there.</summary>
    public bool IsReady { get; init; }
    public IReadOnlyList<MediaTool> Tools { get; init; } = [];
    /// <summary>What installing or updating would fetch; 0 if everything is there and recent.</summary>
    public ulong DownloadSize { get; init; }
    /// <summary>From 0 to 1 while that is running.</summary>
    public double? Progress { get; init; }
    /// <summary>Why the last attempt failed.</summary>
    public string? Error { get; init; }
}

public sealed record MediaTool
{
    public string Name { get; init; } = "";
    public string Purpose { get; init; } = "";
    public bool IsRequired { get; init; }
    public ToolOrigin Origin { get; init; }
    public string? Version { get; init; }
    public string? Note { get; init; }
}

[JsonConverter(typeof(SnakeCaseConverter<ToolOrigin>))]
public enum ToolOrigin
{
    Missing,
    /// <summary>Installed by the user or Windows.</summary>
    System,
    /// <summary>Fetched by the engine into its own folder.</summary>
    Own,
    Bundled,
}

public sealed record MediaSettings
{
    public MediaFormat Format { get; init; }
    [JsonIgnore(Condition = JsonIgnoreCondition.Never)]
    public uint? MaxHeight { get; init; }
    public Sequence<string> Subtitles { get; init; } = [];
    public bool UpdateTools { get; init; } = true;
}
