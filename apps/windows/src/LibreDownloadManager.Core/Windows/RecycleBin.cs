using System.Runtime.InteropServices;
using System.Runtime.Versioning;

namespace LibreDownloadManager.Core.Windows;

[SupportedOSPlatform("windows")]
public static unsafe partial class RecycleBin
{
    private const uint Delete = 3;
    private const ushort Silent = 0x4;
    private const ushort NoConfirmation = 0x10;
    private const ushort AllowUndo = 0x40;
    private const ushort NoErrorMessage = 0x400;
    /// <summary>Asks after all if something would be gone for good.</summary>
    private const ushort WarnIfPermanent = 0x4000;

    /// <summary>Drives in the network and sticks have none.</summary>
    public static Task<bool> ExistsForAsync(string folder) => Task.Run(() =>
    {
        try
        {
            return Path.GetPathRoot(folder) is { Length: > 0 } root && new DriveInfo(root).DriveType == DriveType.Fixed;
        }
        catch (ArgumentException)
        {
            // The name of a server is no drive.
            return false;
        }
    });

    /// <summary>Returns false if the file or folder is still there.</summary>
    public static Task<bool> MoveAsync(string path)
    {
        var done = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            // The list of names ends with an empty one.
            fixed (char* names = path + "\0\0")
            {
                var operation = new FileOperation
                {
                    Kind = Delete,
                    From = names,
                    Flags = Silent | NoConfirmation | AllowUndo | NoErrorMessage | WarnIfPermanent,
                };
                _ = SHFileOperation(&operation);
            }
            done.SetResult(!Path.Exists(path));
        });
        // Extensions of the shell expect it.
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return done.Task;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct FileOperation
    {
        public nint Window;
        public uint Kind;
        public char* From;
        public char* To;
        public ushort Flags;
        public int IsAborted;
        public nint NameMappings;
        public char* ProgressTitle;
    }

    [LibraryImport("shell32", EntryPoint = "SHFileOperationW")]
    private static partial int SHFileOperation(FileOperation* operation);
}
