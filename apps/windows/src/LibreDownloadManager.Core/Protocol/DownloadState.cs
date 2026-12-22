using System.Text.Json;
using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

[JsonConverter(typeof(DownloadStateConverter))]
public enum DownloadState
{
    Queued,
    Connecting,
    Downloading,
    Retrying,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

public sealed class DownloadStateConverter()
    : JsonStringEnumConverter<DownloadState>(JsonNamingPolicy.SnakeCaseLower, allowIntegerValues: false);

/// <summary>The same rules as <c>DownloadState</c> in <c>crates/ldm-types</c>.</summary>
public static class DownloadStates
{
    extension(DownloadState state)
    {
        public bool IsActive =>
            state is DownloadState.Connecting or DownloadState.Downloading or DownloadState.Retrying;

        public bool IsFinished =>
            state is DownloadState.Completed or DownloadState.Failed or DownloadState.Cancelled;

        public bool CanPause => state.IsActive || state == DownloadState.Queued;

        public bool CanResume =>
            state is DownloadState.Paused or DownloadState.Failed or DownloadState.Cancelled;

        public bool CanCancel =>
            state.IsActive || state is DownloadState.Queued or DownloadState.Paused or DownloadState.Failed;
    }
}
