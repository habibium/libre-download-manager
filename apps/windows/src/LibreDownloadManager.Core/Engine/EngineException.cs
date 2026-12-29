namespace LibreDownloadManager.Core.Engine;

public enum EngineFailure
{
    NotRunning,
    Disconnected,
    /// <summary>The engine answered with an error meant for the user.</summary>
    Refused,
    TimedOut,
    CannotStart,
    /// <summary>The pipe belongs to somebody else.</summary>
    Untrusted,
    Protocol,
}

/// <summary>The message can be shown to the user.</summary>
public sealed class EngineException(EngineFailure failure, string message, Exception? inner = null)
    : Exception(Format.Sentence(message), inner)
{
    public EngineFailure Failure { get; } = failure;

    /// <summary>One of <see cref="Protocol.ErrorCodes"/>, if the engine gave one.</summary>
    public long Code { get; init; }

    /// <summary>With <see cref="Protocol.ErrorCodes.Known"/>, the download that is in the list already.</summary>
    public ulong? Known { get; init; }

    /// <summary>The engine has exited or crashed, so a new one may take over.</summary>
    public bool IsGone => Failure is EngineFailure.NotRunning or EngineFailure.Disconnected;

    internal static EngineException NotRunning(Exception inner) =>
        new(EngineFailure.NotRunning, "the download engine is not running", inner);

    internal static EngineException Disconnected(Exception? inner = null) =>
        new(EngineFailure.Disconnected, "the download engine closed the connection", inner);

    internal static EngineException Protocol(string detail, Exception? inner = null) =>
        new(EngineFailure.Protocol, $"unexpected answer from the download engine: {detail}", inner);

}
