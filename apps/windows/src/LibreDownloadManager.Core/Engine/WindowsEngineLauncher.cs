using System.Collections;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace LibreDownloadManager.Core.Engine;

/// <summary>
/// Starts an engine that outlives the app. <see cref="System.Diagnostics.Process"/> can neither
/// leave the job object of the app nor write the output of a process to a file.
/// </summary>
[SupportedOSPlatform("windows")]
public sealed partial class WindowsEngineLauncher : IEngineLauncher
{
    private const uint CreateNoWindow = 0x0800_0000;
    private const uint CreateBreakawayFromJob = 0x0100_0000;
    private const uint CreateUnicodeEnvironment = 0x0000_0400;
    private const uint ExtendedStartupInfoPresent = 0x0008_0000;
    private const int StartfUseStdHandles = 0x100;
    private const uint HandleFlagInherit = 1;
    private const nuint ProcThreadAttributeHandleList = 0x0002_0002;
    private const int ErrorAccessDenied = 5;

    public IEngineProcess Start(EnginePaths paths)
    {
        using var log = File.OpenHandle(
            paths.LogFile, FileMode.Create, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete);
        if (!SetHandleInformation(log, HandleFlagInherit, HandleFlagInherit))
        {
            throw new Win32Exception();
        }
        var command = $"\"{paths.Program}\" {string.Join(' ', Arguments(paths))}";
        var environment = EnvironmentBlock(Variables(paths));
        const uint flags = CreateNoWindow | CreateUnicodeEnvironment | ExtendedStartupInfoPresent;

        var error = Create(command, environment, log, flags | CreateBreakawayFromJob, out var process);
        if (error == ErrorAccessDenied)
        {
            // The job of the app does not let processes leave.
            error = Create(command, environment, log, flags, out process);
        }
        return error == 0
            ? new EngineProcess((int)process.ProcessId, new SafeProcessHandle(process.Process, ownsHandle: true))
            : throw new Win32Exception(error);
    }

    internal static string[] Arguments(EnginePaths paths) =>
        paths.IsIsolated ? ["--detach"] : ["--detach", "--notify"];

    internal static Dictionary<string, string> Variables(EnginePaths paths) => new()
    {
        ["LDM_STATE_DIR"] = paths.StateDirectory,
        ["LDM_SOCKET"] = paths.Pipe,
    };

    /// <summary>Windows expects the variables sorted, each ended by a zero and one more at the end.</summary>
    internal static string EnvironmentBlock(Dictionary<string, string> changes)
    {
        var variables = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (DictionaryEntry entry in Environment.GetEnvironmentVariables())
        {
            variables[(string)entry.Key] = (string?)entry.Value ?? "";
        }
        foreach (var (name, value) in changes)
        {
            variables[name] = value;
        }
        var block = new StringBuilder();
        foreach (var (name, value) in variables)
        {
            block.Append(name).Append('=').Append(value).Append('\0');
        }
        return block.Append('\0').ToString();
    }

    private static unsafe int Create(
        string command, string environment, SafeFileHandle log, uint flags, out ProcessInformation process)
    {
        process = default;
        var logHandle = log.DangerousGetHandle();
        nuint size = 0;
        InitializeProcThreadAttributeList(null, 1, 0, ref size);
        var attributes = NativeMemory.Alloc(size);
        try
        {
            if (!InitializeProcThreadAttributeList(attributes, 1, 0, ref size))
            {
                return Marshal.GetLastPInvokeError();
            }
            try
            {
                // Without the list the engine would inherit every inheritable handle of the app.
                if (!UpdateProcThreadAttribute(
                    attributes, 0, ProcThreadAttributeHandleList, &logHandle, (nuint)sizeof(nint), null, null))
                {
                    return Marshal.GetLastPInvokeError();
                }
                var startup = new StartupInfoEx
                {
                    Size = sizeof(StartupInfoEx),
                    Flags = StartfUseStdHandles,
                    StdError = logHandle,
                    AttributeList = attributes,
                };
                // Must be writable, and holding on to a folder would keep the user from deleting it.
                var writableCommand = (command + '\0').ToCharArray();
                var directory = Path.GetPathRoot(Environment.SystemDirectory);
                fixed (char* commandLine = writableCommand)
                fixed (char* environmentBlock = environment)
                {
                    return CreateProcess(
                        null, commandLine, null, null, true, flags, environmentBlock, directory, &startup, out process)
                        ? CloseThread(process)
                        : Marshal.GetLastPInvokeError();
                }
            }
            finally
            {
                DeleteProcThreadAttributeList(attributes);
            }
        }
        finally
        {
            NativeMemory.Free(attributes);
        }

        static int CloseThread(ProcessInformation process)
        {
            CloseHandle(process.Thread);
            return 0;
        }
    }

    private sealed class EngineProcess(int id, SafeProcessHandle handle) : IEngineProcess
    {
        public int Id => id;
        public bool HasExited => WaitForSingleObject(handle, 0) == 0;
        public void Kill() => TerminateProcess(handle, 1);
        public void Dispose() => handle.Dispose();
    }

    [StructLayout(LayoutKind.Sequential)]
    private unsafe struct StartupInfoEx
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
        public void* AttributeList;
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
        string? application, char* commandLine, void* processAttributes, void* threadAttributes,
        [MarshalAs(UnmanagedType.Bool)] bool inheritHandles, uint flags, void* environment, string? currentDirectory,
        StartupInfoEx* startup, out ProcessInformation process);

    [LibraryImport("kernel32", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static unsafe partial bool InitializeProcThreadAttributeList(
        void* list, int count, int flags, ref nuint size);

    [LibraryImport("kernel32", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static unsafe partial bool UpdateProcThreadAttribute(
        void* list, uint flags, nuint attribute, void* value, nuint size, void* previous, void* returnSize);

    [LibraryImport("kernel32")]
    private static unsafe partial void DeleteProcThreadAttributeList(void* list);

    [LibraryImport("kernel32", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool SetHandleInformation(SafeFileHandle handle, uint mask, uint flags);

    [LibraryImport("kernel32")]
    private static partial uint WaitForSingleObject(SafeProcessHandle handle, uint milliseconds);

    [LibraryImport("kernel32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool TerminateProcess(SafeProcessHandle handle, uint exitCode);

    [LibraryImport("kernel32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool CloseHandle(nint handle);
}
