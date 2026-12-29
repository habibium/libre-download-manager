using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

/// <summary>Hours of the week in local time.</summary>
public sealed record TimeWindow
{
    public const byte EveryDay = 0b111_1111;
    public const ushort MinutesPerDay = 1440;

    public bool IsOn { get; init; }
    /// <summary>Bit 0 is Monday, bit 6 Sunday. A window over midnight belongs to the day on which it begins.</summary>
    public byte Days { get; init; } = EveryDay;
    /// <summary>Minutes since midnight. The same twice means the whole day.</summary>
    public ushort From { get; init; } = 60;
    public ushort To { get; init; } = 420;
}

/// <summary>Files of one kind.</summary>
public sealed record Category
{
    /// <summary>Stays the same when the name changes.</summary>
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    /// <summary>Below the download folder, or anywhere if absolute.</summary>
    public string Folder { get; init; } = "";
    /// <summary>In lower case and without a dot.</summary>
    public Sequence<string> Extensions { get; init; } = [];

    public string Endings => string.Join(' ', Extensions);
}

[JsonConverter(typeof(SnakeCaseConverter<ProxyMode>))]
public enum ProxyMode
{
    System,
    None,
    Manual,
}

/// <summary>The address may hold a password, so it must not end up in a log.</summary>
public sealed record ProxySettings
{
    public ProxyMode Mode { get; init; }
    public string Url { get; init; } = "";
    /// <summary>Names or addresses that are reached directly.</summary>
    public Sequence<string> Bypass { get; init; } = [];

    public override string ToString() => $"{nameof(ProxySettings)} {Mode}";
}

public sealed record Login(string Host, string Username);

public sealed record LoginParams(string Host, string Username, string Password)
{
    public override string ToString() => $"{nameof(LoginParams)} {Host}";
}

public sealed record HostParams(string Host);

[JsonConverter(typeof(SnakeCaseConverter<WhenDone>))]
public enum WhenDone
{
    Nothing,
    Sleep,
    ShutDown,
}

public sealed record WhenDoneParams(WhenDone Action);

/// <summary>What holds for all downloads right now.</summary>
public sealed record EngineStatus
{
    /// <summary>Unix seconds until which downloads wait because of <see cref="Settings.DownloadHours"/>.</summary>
    public long? WaitsUntil { get; init; }
    /// <summary>By the clock or by hand.</summary>
    public bool IsSlow { get; init; }
    public WhenDone WhenDone { get; init; }
    /// <summary>Everything is done, and it happens at this time (Unix seconds) unless somebody takes it back.</summary>
    public long? WhenDoneAt { get; init; }
}

[JsonConverter(typeof(SnakeCaseConverter<QueueMove>))]
public enum QueueMove
{
    First,
    Earlier,
    Later,
    Last,
}

[JsonConverter(typeof(SnakeCaseConverter<LinkKind>))]
public enum LinkKind
{
    File,
    Torrent,
    /// <summary>A page of a site that is known for videos.</summary>
    Media,
    /// <summary>Probably a web page and not a file.</summary>
    Page,
}

/// <summary>Judged by its address alone.</summary>
public sealed record Link
{
    public string Url { get; init; } = "";
    public LinkKind Kind { get; init; }
    public string? Filename { get; init; }
    /// <summary><see cref="Category.Id"/></summary>
    public string? Category { get; init; }
    /// <summary>What the page shows for it. May be empty.</summary>
    public string Label { get; init; } = "";
}

/// <summary>Everything that a web page leads to.</summary>
public sealed record PageLinks
{
    public string Title { get; init; } = "";
    public IReadOnlyList<Link> Links { get; init; } = [];
}
