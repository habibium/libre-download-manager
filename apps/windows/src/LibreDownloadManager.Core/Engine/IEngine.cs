using System.Threading.Channels;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

/// <summary>What the view models need. Failed calls throw <see cref="EngineException"/>.</summary>
public interface IEngine
{
    ChannelReader<EngineMessage> Messages { get; }

    Task<TResult> CallAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters);

    /// <summary>For views that ask again and again, so that they never delay a command.</summary>
    Task<TResult> QueryAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters);

    /// <summary>Has a connection of its own, because a slow server can keep the engine waiting.</summary>
    Task<DownloadInfo> AddAsync(AddRequest request);

    /// <summary>Lists the files of a torrent. Takes a while for magnet links, so it can be cancelled.</summary>
    Task<TorrentPreview> InspectAsync(InspectParams parameters, CancellationToken cancellation);

    /// <summary>Stops the engine and keeps it stopped.</summary>
    Task ShutDownAsync();

    void RetryNow();
}
