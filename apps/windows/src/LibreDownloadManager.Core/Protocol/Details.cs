using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

/// <summary>What a view of a single download shows. See <c>crates/ldm-types/src/details.rs</c>.</summary>
public sealed record DownloadDetails
{
    public ulong Id { get; init; }
    /// <summary>How complete each stretch of the file is, in percent. Empty while the length is unknown.</summary>
    public IReadOnlyList<byte> Map { get; init; } = [];
    /// <summary>Bytes per second, one sample per second, the latest last.</summary>
    public IReadOnlyList<ulong> SpeedHistory { get; init; } = [];
    public IReadOnlyList<ulong> UploadHistory { get; init; } = [];
    public IReadOnlyList<Connection> Connections { get; init; } = [];
    public IReadOnlyList<Source> Sources { get; init; } = [];
    public ulong AverageSpeed { get; init; }
    public ulong PeakSpeed { get; init; }
    public ulong ActiveSeconds { get; init; }
    /// <summary>What the file is compared with, such as <c>sha256:9f86d0…</c>.</summary>
    public string? Checksum { get; init; }
    public TorrentDetails? Torrent { get; init; }
    public MediaDetails? Media { get; init; }
}

/// <summary>A connection that is receiving a part of the file.</summary>
public sealed record Connection
{
    public ulong Position { get; init; }
    public ulong Speed { get; init; }
}

[JsonConverter(typeof(SnakeCaseConverter<SourceRole>))]
public enum SourceRole
{
    Origin,
    Mirror,
    Proxy,
}

[JsonConverter(typeof(SnakeCaseConverter<SourceState>))]
public enum SourceState
{
    Idle,
    Active,
    Slow,
    Failed,
}

public sealed record Source
{
    public string Host { get; init; } = "";
    public SourceRole Role { get; init; }
    public SourceState State { get; init; }
    public uint Connections { get; init; }
    public ulong Speed { get; init; }
    public ulong Downloaded { get; init; }
    /// <summary>Why it is slow or has failed.</summary>
    public string? Note { get; init; }
}

public sealed record TorrentDetails
{
    public string InfoHash { get; init; } = "";
    /// <summary>Empty until other users have sent the list.</summary>
    public IReadOnlyList<TorrentFile> Files { get; init; } = [];
    public IReadOnlyList<Peer> Peers { get; init; } = [];
    public uint KnownPeers { get; init; }
    public IReadOnlyList<string> Trackers { get; init; } = [];
    public bool IsPrivate { get; init; }
}

public sealed record TorrentFile
{
    public uint Index { get; init; }
    /// <summary>With <c>/</c> between the folders.</summary>
    public string Path { get; init; } = "";
    public ulong Size { get; init; }
    public ulong Downloaded { get; init; }
    public bool Selected { get; init; }
}

public sealed record Peer
{
    public string Address { get; init; } = "";
    public string Client { get; init; } = "";
    public ulong Speed { get; init; }
    public ulong UploadSpeed { get; init; }
    /// <summary>From 0 to 1.</summary>
    public double Progress { get; init; }
}

/// <summary>What a torrent holds, before it is added.</summary>
public sealed record TorrentPreview
{
    public string Name { get; init; } = "";
    public ulong Total { get; init; }
    public IReadOnlyList<TorrentFile> Files { get; init; } = [];
}

/// <summary>All downloads together.</summary>
public sealed record Stats
{
    public ulong Speed { get; init; }
    public ulong UploadSpeed { get; init; }
    public IReadOnlyList<ulong> SpeedHistory { get; init; } = [];
    public IReadOnlyList<ulong> UploadHistory { get; init; } = [];
    /// <summary>The last 31 days, oldest first, without hours in which nothing happened.</summary>
    public IReadOnlyList<Traffic> Hours { get; init; } = [];
    public ulong TotalDownloaded { get; init; }
    public ulong TotalUploaded { get; init; }
    public ulong TotalFiles { get; init; }
    /// <summary>On the drive of the download folder.</summary>
    public ulong? FreeSpace { get; init; }
}

public sealed record Traffic
{
    /// <summary>Unix seconds of the start of the hour.</summary>
    public long Hour { get; init; }
    public ulong Downloaded { get; init; }
    public ulong Uploaded { get; init; }
    public uint Files { get; init; }
}
