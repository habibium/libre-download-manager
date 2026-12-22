using System.Collections;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace LibreDownloadManager.Core.Engine;

/// <summary>
/// Starts an engine that shares nothing with the app and outlives it, like <c>spawn_detached</c> in
/// <c>crates/ldm-windows</c>. <see cref="System.Diagnostics.Process"/> cannot leave the job object
/// of the app.
/// </summary>
[SupportedOSPlatform("windows")]
public sealed partial class WindowsEngineLauncher : IEngineLauncher
{
    private const uint DetachedProcess = 0x0000_0008;
    private const uint CreateNewProcessGroup = 0x0000_0200;
    private const uint CreateUnicodeEnvironment = 0x0000_0400;
    private const uint CreateBreakawayFromJob = 0x0100_0000;
    /// <summary>No busy cursor for a program that never shows anything.</summary>
    private const int StartfForceOffFeedback = 0x80;
    private const int ErrorAccessDenied = 5;

    public IEngineProcess Start(EnginePaths paths)
    {
        const uint flags = DetachedProcess | CreateNewProcessGroup | CreateUnicodeEnvironment;
        var error = Create(paths, flags | CreateBreakawayFromJob, out var process);
        if (error == ErrorAccessDenied)
        {
            // The job of the app does not let processes leave.
            error = Create(paths, flags, out process);
        }
        return error == 0
            ? new EngineProcess((int)process.ProcessId, new SafeProcessHandle(process.Process, ownsHandle: true))
            : throw new Win32Exception(error);
    }

    internal static string[] Arguments(EnginePaths paths) =>
        paths.IsIsolated ? ["--detach"] : ["--detach", "--notify"];

    /// <summary>Windows expects the variables sorted, each ended by a zero and one more at the end.</summary>
    internal static string EnvironmentBlock(EnginePaths paths)
    {
        var variables = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (DictionaryEntry entry in Environment.GetEnvironmentVariables())
        {
            variables[(string)entry.Key] = (string?)entry.Value ?? "";
        }
        variables["LDM_STATE_DIR"] = paths.StateDirectory;
        variables["LDM_SOCKET"] = paths.Pipe;
        var block = new StringBuilder();
        foreach (var (name, value) in variables)
        {
            block.Append(name).Append('=').Append(value).Append('\0');
        }
        return block.Append('\0').ToString();
    }

    private static unsafe int Create(EnginePaths paths, uint flags, out ProcessInformation process)
    {
        var startup = new StartupInfo { Size = sizeof(StartupInfo), Flags = StartfForceOffFeedback };
        // The function may write into it.
        var command = $"\"{paths.Program}\" {string.Join(' ', Arguments(paths))}\0".ToCharArray();
        fixed (char* commandLine = command)
        fixed (char* environment = EnvironmentBlock(paths))
        {
            // The engine must not keep the user from deleting the folder of the app.
            if (!CreateProcess(
                paths.Program, commandLine, null, null, false, flags, environment,
                Environment.GetFolderPath(Environment.SpecialFolder.Windows), &startup, out process))
            {
                return Marshal.GetLastPInvokeError();
            }
        }
        CloseHandle(process.Thread);
        return 0;
    }

    private sealed class EngineProcess(int id, SafeProcessHandle handle) : IEngineProcess
    {
        public int Id => id;
        public bool HasExited => WaitForSingleObject(handle, 0) == 0;
        public void Kill() => TerminateProcess(handle, 1);
        public void Dispose() => handle.Dispose();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo
    {
        public int Size;
        public nint Reserved;
        public nint Desktop;
        public nint Title;
        public int X;
        public int Y;
        public int Width;
        public int Height;
        public int WidthInCharacters;
        public int HeightInCharacters;
        public int FillAttribute;
        public int Flags;
        public short ShowWindow;
        public short Reserved2Size;
        public nint Reserved2;
        public nint StdInput;
        public nint StdOutput;
        public nint StdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInformation
    {
        public nint Process;
        public nint Thread;
        public uint ProcessId;
        public uint ThreadId;
    }

    [LibraryImport("kernel32", EntryPoint = "CreateProcessW", SetLastError = true, StringMarshalling = StringMarshalling.Utf16)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static unsafe partial bool CreateProcess(
        string application, char* commandLine, void* processAttributes, void* threadAttributes,
        [MarshalAs(UnmanagedType.Bool)] bool inheritHandles, uint flags, void* environment, string currentDirectory,
        StartupInfo* startup, out ProcessInformation process);

    [LibraryImport("kernel32")]
    private static partial uint WaitForSingleObject(SafeProcessHandle handle, uint milliseconds);

    [LibraryImport("kernel32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool TerminateProcess(SafeProcessHandle handle, uint exitCode);

    [LibraryImport("kernel32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool CloseHandle(nint handle);
}
