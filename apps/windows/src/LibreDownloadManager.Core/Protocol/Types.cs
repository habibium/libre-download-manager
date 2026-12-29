using System.Text.Json.Serialization;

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
    /// <summary><see cref="Protocol.Category.Id"/></summary>
    public string? Category { get; init; }
    /// <summary>Queued, but not before this time (Unix seconds).</summary>
    public long? StartAt { get; init; }
    /// <summary>The page on which the link was, for getting a new one.</summary>
    public string? Page { get; init; }
    /// <summary>Failed because the link does not work any more.</summary>
    public bool NeedsNewLink { get; init; }
    /// <summary>The next matching download from the browser gives it a new link.</summary>
    public bool AwaitsLink { get; init; }
    /// <summary>The finished file is a web page, although the link did not look like one.</summary>
    public bool IsPage { get; init; }
    /// <summary>Folder with the content of the finished archive.</summary>
    public string? Unpacked { get; init; }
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
    /// <summary>The page on which the link was. The engine tells servers only what they may know of it.</summary>
    public string? Referrer { get; init; }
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
    /// <summary>Makes <see cref="Url"/> a page with a video instead of a file.</summary>
    public MediaRequest? Media { get; init; }
    /// <summary>Name of a folder below the download folder, for what belongs together.</summary>
    public string? Folder { get; init; }
    /// <summary>Not before this time (Unix seconds).</summary>
    public long? StartAt { get; init; }
    /// <summary>Overrides <see cref="Settings.Unpack"/>.</summary>
    public bool? Unpack { get; init; }
    public IfKnown IfKnown { get; init; }
}

/// <summary>Whether to add what is in the list already.</summary>
[JsonConverter(typeof(SnakeCaseConverter<IfKnown>))]
public enum IfKnown
{
    Add,
    /// <summary>Fails with <see cref="ErrorCodes.Known"/>, so that the app can ask.</summary>
    Refuse,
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
    public bool ExtraTrackers { get; init; }
    public Sequence<string> TrackerLists { get; init; } = [];
    public ProxySettings Proxy { get; init; } = new();
    public Sequence<Category> Categories { get; init; } = [];
    /// <summary>Files go into the folder of their category.</summary>
    public bool SortIntoFolders { get; init; }
    public bool Unpack { get; init; }
    public bool DeleteUnpacked { get; init; }
    /// <summary>Outside of these hours, downloads wait.</summary>
    public TimeWindow DownloadHours { get; init; } = new();
    public TimeWindow SlowHours { get; init; } = new();
    public bool SlowNow { get; init; }
    /// <summary>Bytes per second.</summary>
    public ulong SlowLimit { get; init; } = 1_000_000;
    public bool KeepAwake { get; init; } = true;
    public bool StartAtLogin { get; init; }
    /// <summary>A program and its arguments, in which <c>{file}</c> stands for the finished file.</summary>
    public Sequence<string> RunAfter { get; init; } = [];
    public MediaSettings Media { get; init; } = new();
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
    public bool? ExtraTrackers { get; init; }
    public Sequence<string>? TrackerLists { get; init; }
    public ProxySettings? Proxy { get; init; }
    public Sequence<Category>? Categories { get; init; }
    public bool? SortIntoFolders { get; init; }
    public bool? Unpack { get; init; }
    public bool? DeleteUnpacked { get; init; }
    public TimeWindow? DownloadHours { get; init; }
    public TimeWindow? SlowHours { get; init; }
    public bool? SlowNow { get; init; }
    public ulong? SlowLimit { get; init; }
    public bool? KeepAwake { get; init; }
    public bool? StartAtLogin { get; init; }
    public Sequence<string>? RunAfter { get; init; }
    public MediaSettings? Media { get; init; }

    public bool IsEmpty => this == new SettingsPatch();
}

public sealed record Snapshot
{
    /// <summary>Oldest first.</summary>
    public required IReadOnlyList<DownloadInfo> Downloads { get; init; }
    public required Settings Settings { get; init; }
    public EngineStatus Status { get; init; } = new();
}

public sealed record EngineInfo(string Version, uint Protocol, uint Pid);

public sealed record RpcError(long Code, string Message, ErrorData? Data = null);

/// <param name="Id">The download that is there already.</param>
public sealed record ErrorData(ulong Id);

/// <summary>What the app reacts to; the rest is a message for the user.</summary>
public static class ErrorCodes
{
    public const long Known = 5;
    /// <summary>The programs for videos are missing.</summary>
    public const long NeedsTools = 6;
    public const long NoMedia = 7;
    public const long NeedsLogin = 8;
}

public sealed record Empty;

public sealed record IdParams(ulong Id);

public sealed record RemoveParams(ulong Id, bool DeleteFile);

public sealed record SpeedLimitParams(ulong Id, ulong SpeedLimit);

public sealed record PriorityParams(ulong Id, Priority Priority);

public sealed record SelectFilesParams(ulong Id, IReadOnlyList<uint> Files);

public sealed record MoveParams(ulong Id, QueueMove To);

/// <param name="StartAt">Unix seconds, or null for as soon as possible.</param>
public sealed record StartAtParams(ulong Id, [property: JsonIgnore(Condition = JsonIgnoreCondition.Never)] long? StartAt);

/// <summary>Null leaves the name or folder as it is.</summary>
public sealed record RelocateParams(ulong Id, string? Filename = null, string? Directory = null);

public sealed record RenewParams(ulong Id, string Url);

public sealed record AwaitLinkParams(ulong Id, bool Awaits);

public sealed record TextParams(string Text);

public sealed record PageParams(string Url);

/// <summary>One of the two: a link, or the content of a torrent file in Base64.</summary>
public sealed record InspectParams(string? Url = null, string? Torrent = null);
