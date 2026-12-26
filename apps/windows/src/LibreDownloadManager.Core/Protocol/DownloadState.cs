using System.Text.Json;
using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

[JsonConverter(typeof(SnakeCaseConverter<DownloadState>))]
public enum DownloadState
{
    Queued,
    Connecting,
    Downloading,
    Retrying,
    /// <summary>Everything is there and is being compared with a checksum.</summary>
    Checking,
    /// <summary>Everything is there; picture and sound are being joined, or an archive unpacked.</summary>
    Processing,
    Paused,
    /// <summary>A complete torrent that is still sent to others.</summary>
    Seeding,
    Completed,
    Failed,
    Cancelled,
}

[JsonConverter(typeof(SnakeCaseConverter<DownloadKind>))]
public enum DownloadKind
{
    Http,
    Torrent,
    /// <summary>A video or sound from a web page.</summary>
    Media,
}

/// <summary>In rising order.</summary>
[JsonConverter(typeof(SnakeCaseConverter<Priority>))]
public enum Priority
{
    Low,
    Normal,
    High,
}

public sealed class SnakeCaseConverter<T>()
    : JsonStringEnumConverter<T>(JsonNamingPolicy.SnakeCaseLower, allowIntegerValues: false) where T : struct, Enum;

/// <summary>The same rules as <c>DownloadState</c> in <c>crates/ldm-types</c>.</summary>
public static class DownloadStates
{
    extension(DownloadState state)
    {
        public bool IsActive => state is DownloadState.Connecting or DownloadState.Downloading
            or DownloadState.Retrying or DownloadState.Checking or DownloadState.Processing;

        public bool IsFinished =>
            state is DownloadState.Completed or DownloadState.Failed or DownloadState.Cancelled;

        /// <summary>The complete file is at its place.</summary>
        public bool HasFile => state is DownloadState.Seeding or DownloadState.Completed;

        public bool CanPause => state.IsActive || state is DownloadState.Queued or DownloadState.Seeding;

        public bool CanResume =>
            state is DownloadState.Paused or DownloadState.Failed or DownloadState.Cancelled;

        public bool CanCancel =>
            state.IsActive || state is DownloadState.Queued or DownloadState.Paused or DownloadState.Failed;
    }
}
