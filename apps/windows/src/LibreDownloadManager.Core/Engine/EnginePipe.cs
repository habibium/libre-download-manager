using System.ComponentModel;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Security.Principal;
using Microsoft.Win32.SafeHandles;

namespace LibreDownloadManager.Core.Engine;

/// <summary>Opens the address of the engine. Tries once and does not wait for an engine to appear.</summary>
internal static partial class EnginePipe
{
    public static Task<NamedPipeClientStream> ConnectAsync(string path, CancellationToken cancellation) =>
        OperatingSystem.IsWindows() ? OpenPipeAsync(path, cancellation) : OpenSocketAsync(path, cancellation);

    /// <summary>For tests on other systems: .NET takes a rooted path there for that of a Unix socket.</summary>
    private static async Task<NamedPipeClientStream> OpenSocketAsync(string path, CancellationToken cancellation)
    {
        var socket = new NamedPipeClientStream(".", path, PipeDirection.InOut, PipeOptions.Asynchronous);
        try
        {
            await socket.ConnectAsync(0, cancellation).ConfigureAwait(false);
            return socket;
        }
        catch (TimeoutException error)
        {
            await socket.DisposeAsync().ConfigureAwait(false);
            throw EngineException.NotRunning(error);
        }
    }

    // Windows. NamedPipeClientStream could not tell a busy pipe from one that does not exist.

    private const uint GenericReadWrite = 0xC000_0000;
    private const uint OpenExisting = 3;
    private const uint FileFlagOverlapped = 0x4000_0000;
    /// <summary>The other end may learn who we are, but not act in the user's name.</summary>
    private const uint SecurityIdentification = 0x0011_0000;
    private const int ErrorFileNotFound = 2;
    private const int ErrorAccessDenied = 5;
    private const int ErrorPipeBusy = 231;

    /// <summary>How long an engine is given that is between two clients or just shutting down.</summary>
    private static readonly TimeSpan BusyTimeout = TimeSpan.FromSeconds(2);
    private static readonly TimeSpan BusyPause = TimeSpan.FromMilliseconds(20);

    [SupportedOSPlatform("windows")]
    private static async Task<NamedPipeClientStream> OpenPipeAsync(string path, CancellationToken cancellation)
    {
        var started = TimeProvider.System.GetTimestamp();
        while (true)
        {
            var handle = CreateFile(
                path, GenericReadWrite, 0, 0, OpenExisting, FileFlagOverlapped | SecurityIdentification, 0);
            var error = Marshal.GetLastPInvokeError();
            if (!handle.IsInvalid)
            {
                return Trusted(new NamedPipeClientStream(PipeDirection.InOut, isAsync: true, isConnected: true, handle));
            }
            handle.Dispose();
            if (error == ErrorFileNotFound)
            {
                throw EngineException.NotRunning(new Win32Exception(error));
            }
            var isTransient = error is ErrorPipeBusy or ErrorAccessDenied;
            if (!isTransient || TimeProvider.System.GetElapsedTime(started) >= BusyTimeout)
            {
                throw error == ErrorAccessDenied
                    ? Untrusted()
                    : new EngineException(
                        EngineFailure.Protocol,
                        $"cannot talk to the download engine: {new Win32Exception(error).Message}");
            }
            await Task.Delay(BusyPause, cancellation).ConfigureAwait(false);
        }
    }

    /// <summary>Anybody can create a pipe with this name, and requests can carry credentials.</summary>
    [SupportedOSPlatform("windows")]
    private static NamedPipeClientStream Trusted(NamedPipeClientStream pipe)
    {
        using var identity = WindowsIdentity.GetCurrent();
        if (pipe.GetAccessControl().GetOwner(typeof(SecurityIdentifier)) is { } owner && owner.Equals(identity.User))
        {
            return pipe;
        }
        pipe.Dispose();
        throw Untrusted();
    }

    private static EngineException Untrusted() =>
        new(EngineFailure.Untrusted, "another user has taken the name of the download engine's pipe");

    [LibraryImport("kernel32", EntryPoint = "CreateFileW", SetLastError = true, StringMarshalling = StringMarshalling.Utf16)]
    private static partial SafePipeHandle CreateFile(
        string path, uint access, uint share, nint security, uint disposition, uint flags, nint template);
}
