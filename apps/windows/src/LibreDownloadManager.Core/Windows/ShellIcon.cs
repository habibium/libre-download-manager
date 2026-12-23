using System.Runtime.InteropServices;
using System.Runtime.Versioning;

namespace LibreDownloadManager.Core.Windows;

/// <param name="Pixels">Blue, green, red and alpha, with the colours multiplied by alpha.</param>
public sealed record IconImage(int Width, int Height, byte[] Pixels);

/// <summary>The icon that Explorer shows for a type of file.</summary>
[SupportedOSPlatform("windows")]
public static unsafe partial class ShellIcon
{
    private const uint UseFileAttributes = 0x10;
    private const uint SystemIconIndex = 0x4000;
    private const uint AttributeNormal = 0x80;
    private const uint AttributeDirectory = 0x10;
    /// <summary>48 pixels, enough for 24 units at 200 %.</summary>
    private const int ExtraLarge = 2;
    private const uint DrawTransparent = 1;
    private static readonly Guid ImageListId = new("46EB5926-582E-4017-9FDF-E8998DAA0950");

    /// <summary>Looks at the name only, so the file need not exist. Null if the shell has no answer.</summary>
    public static IconImage? Load(string filename, bool isFolder = false)
    {
        var info = default(FileInfo);
        var attributes = isFolder ? AttributeDirectory : AttributeNormal;
        if (SHGetFileInfo(filename, attributes, ref info, (uint)sizeof(FileInfo), UseFileAttributes | SystemIconIndex) == 0
            || SHGetImageList(ExtraLarge, ImageListId, out var list) < 0)
        {
            return null;
        }
        var icon = ImageList_GetIcon(list, info.IconIndex, DrawTransparent);
        Marshal.Release(list);
        if (icon == 0)
        {
            return null;
        }
        try
        {
            return ReadPixels(icon);
        }
        finally
        {
            DestroyIcon(icon);
        }
    }

    private static IconImage? ReadPixels(nint icon)
    {
        if (!GetIconInfo(icon, out var parts))
        {
            return null;
        }
        var screen = GetDC(0);
        try
        {
            var bitmap = default(Bitmap);
            if (parts.Color == 0 || GetObject(parts.Color, sizeof(Bitmap), &bitmap) == 0)
            {
                return null;
            }
            var pixels = new byte[bitmap.Width * bitmap.Height * 4];
            var mask = new byte[pixels.Length];
            if (!Read(screen, parts.Color, bitmap, pixels) || !Read(screen, parts.Mask, bitmap, mask))
            {
                return null;
            }
            Premultiply(pixels, mask);
            return new IconImage(bitmap.Width, bitmap.Height, pixels);
        }
        finally
        {
            _ = ReleaseDC(0, screen);
            DeleteObject(parts.Color);
            DeleteObject(parts.Mask);
        }
    }

    /// <summary>Icons from the time before alpha tell with a mask what is transparent.</summary>
    internal static void Premultiply(Span<byte> pixels, ReadOnlySpan<byte> mask)
    {
        var hasAlpha = false;
        for (var index = 3; index < pixels.Length && !hasAlpha; index += 4)
        {
            hasAlpha = pixels[index] != 0;
        }
        for (var index = 0; index < pixels.Length; index += 4)
        {
            var alpha = hasAlpha ? pixels[index + 3] : mask[index] == 0 ? 255 : 0;
            pixels[index] = (byte)(pixels[index] * alpha / 255);
            pixels[index + 1] = (byte)(pixels[index + 1] * alpha / 255);
            pixels[index + 2] = (byte)(pixels[index + 2] * alpha / 255);
            pixels[index + 3] = (byte)alpha;
        }
    }

    private static bool Read(nint screen, nint bitmap, Bitmap size, byte[] pixels)
    {
        // A negative height puts the first row on top.
        var header = new BitmapHeader
        {
            Size = sizeof(BitmapHeader), Width = size.Width, Height = -size.Height, Planes = 1, BitsPerPixel = 32,
        };
        fixed (byte* start = pixels)
        {
            return GetDIBits(screen, bitmap, 0, (uint)size.Height, start, &header, 0) == size.Height;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct FileInfo
    {
        public nint Icon;
        public int IconIndex;
        public uint Attributes;
        public fixed char DisplayName[260];
        public fixed char TypeName[80];
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct IconParts
    {
        public int IsIcon;
        public int HotspotX;
        public int HotspotY;
        public nint Mask;
        public nint Color;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Bitmap
    {
        public int Type;
        public int Width;
        public int Height;
        public int BytesPerRow;
        public ushort Planes;
        public ushort BitsPerPixel;
        public nint Bits;
    }

    /// <summary>The colours that follow the header are not used with 32 bits.</summary>
    [StructLayout(LayoutKind.Sequential)]
    private struct BitmapHeader
    {
        public int Size;
        public int Width;
        public int Height;
        public ushort Planes;
        public ushort BitsPerPixel;
        public uint Compression;
        public uint ImageSize;
        public int PixelsPerMeterX;
        public int PixelsPerMeterY;
        public uint ColorsUsed;
        public uint ColorsImportant;
    }

    [LibraryImport("shell32", EntryPoint = "SHGetFileInfoW", StringMarshalling = StringMarshalling.Utf16)]
    private static partial nint SHGetFileInfo(string path, uint attributes, ref FileInfo info, uint size, uint flags);

    [LibraryImport("shell32")]
    private static partial int SHGetImageList(int size, in Guid interfaceId, out nint list);

    [LibraryImport("comctl32")]
    private static partial nint ImageList_GetIcon(nint list, int index, uint flags);

    [LibraryImport("user32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DestroyIcon(nint icon);

    [LibraryImport("user32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetIconInfo(nint icon, out IconParts parts);

    [LibraryImport("user32")]
    private static partial nint GetDC(nint window);

    [LibraryImport("user32")]
    private static partial int ReleaseDC(nint window, nint context);

    [LibraryImport("gdi32", EntryPoint = "GetObjectW")]
    private static partial int GetObject(nint item, int size, void* result);

    [LibraryImport("gdi32")]
    private static partial int GetDIBits(
        nint context, nint bitmap, uint start, uint lines, void* bits, BitmapHeader* header, uint usage);

    [LibraryImport("gdi32")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool DeleteObject(nint item);
}
