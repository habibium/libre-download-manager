using System.IO.Pipes;
using System.Runtime.Versioning;
using System.Security.Principal;

namespace LibreDownloadManager.Core.Engine;

internal static class EnginePipe
{
    private const string LocalPipes = @"\\.\pipe\";

    /// <summary>Tries once and does not wait for an engine to appear.</summary>
    public static async Task<NamedPipeClientStream> ConnectAsync(string path, CancellationToken cancellation = default)
    {
        var name = path.StartsWith(LocalPipes, StringComparison.OrdinalIgnoreCase) ? path[LocalPipes.Length..] : path;
        // Identification keeps a pipe of somebody else from acting in the user's name.
        var pipe = new NamedPipeClientStream(
            ".", name, PipeDirection.InOut, PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
        try
        {
            await pipe.ConnectAsync(0, cancellation).ConfigureAwait(false);
            if (OperatingSystem.IsWindows() && !IsOwnedByUser(pipe))
            {
                throw new EngineException(
                    EngineFailure.Untrusted, "another user has taken the address of the download engine");
            }
            return pipe;
        }
        catch (Exception error)
        {
            await pipe.DisposeAsync().ConfigureAwait(false);
            throw error switch
            {
                TimeoutException => EngineException.NotRunning(error),
                IOException or InvalidOperationException => EngineException.Disconnected(error),
                UnauthorizedAccessException => new EngineException(
                    EngineFailure.Untrusted, "the download engine belongs to another user or runs as administrator", error),
                _ => error,
            };
        }
    }

    [SupportedOSPlatform("windows")]
    private static bool IsOwnedByUser(NamedPipeClientStream pipe)
    {
        using var identity = WindowsIdentity.GetCurrent();
        var owner = pipe.GetAccessControl().GetOwner(typeof(SecurityIdentifier));
        // An elevated process owns what it creates through the administrators group.
        return owner is not null && (owner.Equals(identity.User) || owner.Equals(identity.Owner));
    }
}
