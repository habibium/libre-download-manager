using System.Runtime.InteropServices.WindowsRuntime;
using LibreDownloadManager.Core.Windows;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;

namespace LibreDownloadManager;

/// <summary>One icon per type of file, however long the list is.</summary>
public static class FileIcons
{
    private const string Folder = "/";

    private static readonly Dictionary<string, WriteableBitmap?> Known = new(StringComparer.OrdinalIgnoreCase);

    public static ImageSource? Of(string filename, bool isFolder)
    {
        var type = isFolder ? Folder : Path.GetExtension(filename);
        if (!Known.TryGetValue(type, out var bitmap))
        {
            // The name of a file can be longer than what the shell takes.
            if (ShellIcon.Load(isFolder ? "folder" : $"file{type}", isFolder) is { } icon)
            {
                bitmap = new WriteableBitmap(icon.Width, icon.Height);
                icon.Pixels.CopyTo(bitmap.PixelBuffer);
                bitmap.Invalidate();
            }
            Known.Add(type, bitmap);
        }
        return bitmap;
    }
}
