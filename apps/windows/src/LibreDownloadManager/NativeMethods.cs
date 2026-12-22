using System.Runtime.InteropServices;

namespace LibreDownloadManager;

internal static partial class NativeMethods
{
    private const uint IconError = 0x10;

    public static void ShowError(string text) => MessageBox(0, text, "Libre Download Manager", IconError);

    /// <summary>Opens the folder of a file and selects it, reusing a window that shows the folder already.</summary>
    /// <exception cref="COMException">The shell refuses.</exception>
    public static unsafe void SelectInExplorer(string path)
    {
        Marshal.ThrowExceptionForHR(SHParseDisplayName(path, null, out var item, 0, null));
        try
        {
            Marshal.ThrowExceptionForHR(SHOpenFolderAndSelectItems(item, 0, null, 0));
        }
        finally
        {
            Marshal.FreeCoTaskMem(item);
        }
    }

    [LibraryImport("user32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool AllowSetForegroundWindow(uint processId);

    [LibraryImport("user32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static partial bool SetForegroundWindow(nint window);

    [LibraryImport("user32")]
    public static partial uint GetDpiForWindow(nint window);

    [LibraryImport("user32", EntryPoint = "MessageBoxW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial int MessageBox(nint owner, string text, string caption, uint type);

    [LibraryImport("shell32", StringMarshalling = StringMarshalling.Utf16)]
    private static unsafe partial int SHParseDisplayName(
        string name, void* bindingContext, out nint item, uint attributesIn, uint* attributesOut);

    [LibraryImport("shell32")]
    private static unsafe partial int SHOpenFolderAndSelectItems(nint item, uint count, void* children, uint flags);
}
