namespace LibreDownloadManager.Core.Protocol;

/// <summary>What the app shows of a download; the engine reports more.</summary>
public sealed record DownloadInfo
{
    public required ulong Id { get; init; }
    public required string Url { get; init; }
    /// <summary>May change until the server has answered.</summary>
    public required string Filename { get; init; }
    public required string Directory { get; init; }
    public required DownloadState State { get; init; }
    /// <summary>Null when the server did not announce a length.</summary>
    public ulong? Total { get; init; }
    /// <summary>While a large file is being checked, how much of it is compared.</summary>
    public ulong Downloaded { get; init; }
    public ulong Speed { get; init; }
    /// <summary>Null until the server has answered.</summary>
    public bool? Resumable { get; init; }
    /// <summary>Bytes per second; 0 means unlimited.</summary>
    public ulong SpeedLimit { get; init; }
    public string? Error { get; init; }
    /// <summary>Unix seconds.</summary>
    public long CreatedAt { get; init; }
    public long? FinishedAt { get; init; }
    public DownloadKind Kind { get; init; }
    public Priority Priority { get; init; } = Priority.Normal;
    /// <summary>What a torrent has sent over its whole life.</summary>
    public ulong Uploaded { get; init; }
    public ulong UploadSpeed { get; init; }
    public bool Verified { get; init; }
    public DisplayText Text { get; init; } = new();

    public string FilePath => Path.Combine(Directory, Filename);

    /// <summary>0 to 1, or null when the length is unknown.</summary>
    public double? Fraction => Total switch
    {
        0 => 1,
        { } total => Math.Min((double)Downloaded / total, 1),
        null => State.HasFile ? 1 : null,
    };

    /// <summary>What still has to arrive, as far as it is known.</summary>
    public ulong Missing => Total is { } total && total > Downloaded ? total - Downloaded : 0;
}

/// <summary>Strings the engine has formatted for display.</summary>
public sealed record DisplayText
{
    public string Status { get; init; } = "";
    /// <summary>"2 min 10 s left", empty when unknown.</summary>
    public string Eta { get; init; } = "";
    public string Summary { get; init; } = "";
}

public sealed record AddRequest
{
    /// <summary>A web or magnet link. May be empty if <see cref="Torrent"/> is there.</summary>
    public string Url { get; init; } = "";
    public string? Directory { get; init; }
    public string? Filename { get; init; }
    public uint? Connections { get; init; }
    public ulong SpeedLimit { get; init; }
    public bool StartPaused { get; init; }
    public Priority Priority { get; init; } = Priority.Normal;
    /// <summary>Such as <c>sha256:9f86d0…</c>.</summary>
    public string? Checksum { get; init; }
    public IReadOnlyList<string>? Mirrors { get; init; }
    /// <summary>Content of a torrent file in Base64.</summary>
    public string? Torrent { get; init; }
    /// <summary>Which files of a torrent to fetch, by index. All if missing.</summary>
    public IReadOnlyList<uint>? Files { get; init; }
}

public sealed record Settings
{
    public const uint MaxConnections = 32;
    public const uint MaxConcurrentDownloads = 20;
    public const uint MaxRetryAttempts = 100;
    public const uint MaxSeedRatio = 10_000;

    public string DownloadDir { get; init; } = "";
    public uint Connections { get; init; } = 8;
    public uint MaxConcurrent { get; init; } = 3;
    /// <summary>Bytes per second across all downloads; 0 means unlimited.</summary>
    public ulong SpeedLimit { get; init; }
    public uint MaxRetries { get; init; } = 8;
    public bool UseMirrors { get; init; } = true;
    public Sequence<string> GithubProxies { get; init; } = [];
    /// <summary>Bytes per second that torrents may send; 0 means unlimited.</summary>
    public ulong UploadLimit { get; init; }
    /// <summary>In percent of the size of a torrent.</summary>
    public uint SeedRatio { get; init; } = 100;
    /// <summary>0 picks one.</summary>
    public ushort TorrentPort { get; init; }
    public bool TorrentUpnp { get; init; }
}

/// <summary>Null leaves a setting as it is.</summary>
public sealed record SettingsPatch
{
    public string? DownloadDir { get; init; }
    public uint? Connections { get; init; }
    public uint? MaxConcurrent { get; init; }
    public ulong? SpeedLimit { get; init; }
    public uint? MaxRetries { get; init; }
    public bool? UseMirrors { get; init; }
    public Sequence<string>? GithubProxies { get; init; }
    public ulong? UploadLimit { get; init; }
    public uint? SeedRatio { get; init; }
    public ushort? TorrentPort { get; init; }
    public bool? TorrentUpnp { get; init; }

    public bool IsEmpty => this == new SettingsPatch();
}

public sealed record Snapshot
{
    /// <summary>Oldest first.</summary>
    public required IReadOnlyList<DownloadInfo> Downloads { get; init; }
    public required Settings Settings { get; init; }
}

public sealed record EngineInfo(string Version, uint Protocol, uint Pid);

public sealed record RpcError(long Code, string Message);

public sealed record Empty;

public sealed record IdParams(ulong Id);

public sealed record RemoveParams(ulong Id, bool DeleteFile);

public sealed record SpeedLimitParams(ulong Id, ulong SpeedLimit);

public sealed record PriorityParams(ulong Id, Priority Priority);

public sealed record SelectFilesParams(ulong Id, IReadOnlyList<uint> Files);

/// <summary>One of the two: a link, or the content of a torrent file in Base64.</summary>
public sealed record InspectParams(string? Url = null, string? Torrent = null);
