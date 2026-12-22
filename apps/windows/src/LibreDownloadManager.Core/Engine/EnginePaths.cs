using System.Security.Principal;

namespace LibreDownloadManager.Core.Engine;

/// <param name="Pipe">Full path, such as <c>\\.\pipe\libre-download-manager-S-1-5-21-…</c>.</param>
/// <param name="StateDirectory">Holds cookies of unfinished downloads, so it must stay private to the user.</param>
/// <param name="IsIsolated">An engine with its own state directory, as used by tests and scripts.</param>
public sealed record EnginePaths(string Pipe, string StateDirectory, string Program, bool IsIsolated)
{
    private const string Name = "libre-download-manager";
    private const string PipePrefix = @"\\.\pipe\";

    public string LogFile => Path.Combine(StateDirectory, "engine.log");

    /// <exception cref="InvalidOperationException">The variables contradict each other.</exception>
    public static EnginePaths FromEnvironment() =>
        From(Environment.GetEnvironmentVariable, DefaultPipe, DefaultStateDirectory());

    internal static EnginePaths From(
        Func<string, string?> variable, Func<string> defaultPipe, string defaultStateDirectory)
    {
        var state = RootedPath("LDM_STATE_DIR");
        var pipe = RootedPath("LDM_SOCKET");
        if (state is not null && pipe is null)
        {
            // Otherwise this app would show and control the downloads of the regular engine.
            throw new InvalidOperationException(
                "LDM_STATE_DIR is set, but LDM_SOCKET is not. Set LDM_SOCKET to a pipe of its own, "
                + @"for example \\.\pipe\ldm-test.");
        }
        if (pipe is not null && OperatingSystem.IsWindows()
            && !pipe.StartsWith(PipePrefix, StringComparison.OrdinalIgnoreCase))
        {
            // Also keeps requests on this computer: a server name would lead to another one.
            throw new InvalidOperationException(@"LDM_SOCKET is not a pipe such as \\.\pipe\name.");
        }
        return new EnginePaths(
            pipe ?? defaultPipe(),
            state ?? defaultStateDirectory,
            RootedPath("LDM_DAEMON") ?? Path.Combine(AppContext.BaseDirectory, "ldmd.exe"),
            IsIsolated: state is not null);

        string? RootedPath(string name) =>
            variable(name) is { Length: > 0 } path && Path.IsPathFullyQualified(path) ? path : null;
    }

    private static string DefaultPipe()
    {
        if (!OperatingSystem.IsWindows())
        {
            throw new PlatformNotSupportedException();
        }
        using var user = WindowsIdentity.GetCurrent();
        return $"{PipePrefix}{Name}-{user.User}";
    }

    private static string DefaultStateDirectory() =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Name);
}
