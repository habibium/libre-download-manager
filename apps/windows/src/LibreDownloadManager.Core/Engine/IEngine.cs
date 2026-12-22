using System.Threading.Channels;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

/// <summary>What the view models need. Failed calls throw <see cref="EngineException"/>.</summary>
public interface IEngine
{
    ChannelReader<EngineMessage> Messages { get; }

    Task<TResult> CallAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters);

    /// <summary>Has a connection of its own, because a slow server can keep the engine waiting.</summary>
    Task<DownloadInfo> AddAsync(AddRequest request);

    /// <summary>Stops the engine and keeps it stopped.</summary>
    Task ShutDownAsync();

    void RetryNow();
}
