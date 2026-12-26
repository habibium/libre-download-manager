using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

public abstract record EngineMessage
{
    private EngineMessage() { }

    /// <summary>Replaces everything known before.</summary>
    public sealed record Snapshot(Protocol.Snapshot Value) : EngineMessage;
    public sealed record Added(DownloadInfo Download) : EngineMessage;
    public sealed record Updated(DownloadInfo Download) : EngineMessage;
    public sealed record Removed(ulong Id) : EngineMessage;
    public sealed record SettingsChanged(Settings Settings) : EngineMessage;
    public sealed record StatusChanged(EngineStatus Status) : EngineMessage;

    /// <summary>The connection is lost and will be restored without further ado.</summary>
    public sealed record Lost(string Reason) : EngineMessage;
    /// <summary>Somebody stopped the engine on purpose, so it is not started again unasked.</summary>
    public sealed record Stopped : EngineMessage;
}
