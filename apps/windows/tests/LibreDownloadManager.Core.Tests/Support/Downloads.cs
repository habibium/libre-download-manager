using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Tests.Support;

internal static class Downloads
{
    public static DownloadInfo Info(ulong id, DownloadState state = DownloadState.Queued, ulong downloaded = 0) => new()
    {
        Id = id,
        Url = $"https://example.com/{id}",
        Filename = $"{id}.iso",
        Directory = "/downloads",
        State = state,
        Total = 100,
        Downloaded = downloaded,
        Text = new DisplayText { Status = state.ToString(), Summary = $"{state} · {downloaded} B" },
    };

    public static EngineMessage Snapshot(params IReadOnlyList<DownloadInfo> downloads) =>
        new EngineMessage.Snapshot(new Snapshot
        {
            Downloads = downloads,
            Settings = new Settings { DownloadDir = "/downloads" },
        });
}
