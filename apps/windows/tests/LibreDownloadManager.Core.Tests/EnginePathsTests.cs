using LibreDownloadManager.Core.Engine;

namespace LibreDownloadManager.Core.Tests;

public class EnginePathsTests
{
    private static readonly string Root = Path.GetTempPath();
    private static readonly string Pipe = OperatingSystem.IsWindows() ? @"\\.\pipe\ldm-test" : Path.Combine(Root, "pipe");

    private static EnginePaths From(params (string Name, string Value)[] variables) => EnginePaths.From(
        name => variables.FirstOrDefault(variable => variable.Name == name).Value, () => "regular pipe", "regular state");

    [Fact]
    public void Uses_the_regular_engine_by_default()
    {
        var paths = From();
        Assert.Equal(("regular pipe", "regular state", false), (paths.Pipe, paths.StateDirectory, paths.IsIsolated));
        Assert.Equal(Path.Combine(AppContext.BaseDirectory, "ldmd.exe"), paths.Program);
    }

    [Fact]
    public void Variables_override_the_defaults()
    {
        var (state, program) = (Path.Combine(Root, "state"), Path.Combine(Root, "ldmd"));
        var paths = From(("LDM_STATE_DIR", state), ("LDM_SOCKET", Pipe), ("LDM_DAEMON", program));
        Assert.Equal(new EnginePaths(Pipe, state, program, IsIsolated: true), paths);
    }

    [Fact]
    public void An_isolated_state_never_meets_the_regular_engine()
    {
        var error = Assert.Throws<InvalidOperationException>(() => From(("LDM_STATE_DIR", Root)));
        Assert.Contains("LDM_SOCKET", error.Message, StringComparison.Ordinal);
    }

    [Fact]
    public void Only_a_regular_engine_shows_notifications()
    {
        var paths = From();
#pragma warning disable CA1416 // These two do not call Windows.
        Assert.Equal(["--detach", "--notify"], WindowsEngineLauncher.Arguments(paths));
        Assert.Equal(["--detach"], WindowsEngineLauncher.Arguments(paths with { IsIsolated = true }));
        var block = WindowsEngineLauncher.EnvironmentBlock(paths);
#pragma warning restore CA1416
        Assert.Contains("LDM_SOCKET=regular pipe\0LDM_STATE_DIR=regular state\0", block, StringComparison.Ordinal);
        Assert.EndsWith("\0\0", block, StringComparison.Ordinal);
    }
}
