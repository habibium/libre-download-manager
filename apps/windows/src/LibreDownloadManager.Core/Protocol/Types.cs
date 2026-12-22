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
    public ulong Downloaded { get; init; }
    /// <summary>Bytes per second; 0 means unlimited.</summary>
    public ulong SpeedLimit { get; init; }
    public DisplayText Text { get; init; } = new();

    public string FilePath => Path.Combine(Directory, Filename);

    /// <summary>0 to 1, or null when the length is unknown.</summary>
    public double? Fraction => Total switch
    {
        0 => 1,
        { } total => Math.Min((double)Downloaded / total, 1),
        null => State == DownloadState.Completed ? 1 : null,
    };

    /// <summary>A failed download counts as finished, but retrying it continues where it stopped.</summary>
    public bool HasPartialData => State == DownloadState.Failed && Downloaded > 0;
}

/// <summary>Strings the engine has formatted for display.</summary>
public sealed record DisplayText
{
    public string Status { get; init; } = "";
    public string Summary { get; init; } = "";
}

public sealed record AddRequest
{
    public required string Url { get; init; }
    public string? Directory { get; init; }
    public string? Filename { get; init; }
    public uint? Connections { get; init; }
    public ulong SpeedLimit { get; init; }
    public bool StartPaused { get; init; }
}

public sealed record Settings
{
    public const uint MaxConnections = 32;
    public const uint MaxConcurrentDownloads = 20;
    public const uint MaxRetryAttempts = 100;

    public string DownloadDir { get; init; } = "";
    public uint Connections { get; init; } = 8;
    public uint MaxConcurrent { get; init; } = 3;
    /// <summary>Bytes per second across all downloads; 0 means unlimited.</summary>
    public ulong SpeedLimit { get; init; }
    public uint MaxRetries { get; init; } = 8;
}

/// <summary>Null leaves a setting as it is.</summary>
public sealed record SettingsPatch
{
    public string? DownloadDir { get; init; }
    public uint? Connections { get; init; }
    public uint? MaxConcurrent { get; init; }
    public ulong? SpeedLimit { get; init; }
    public uint? MaxRetries { get; init; }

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
