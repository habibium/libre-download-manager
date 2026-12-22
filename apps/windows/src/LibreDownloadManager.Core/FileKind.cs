namespace LibreDownloadManager.Core;

public enum FileKind
{
    Other,
    Document,
    Picture,
    Audio,
    Video,
    Archive,
    Program,
    DiskImage,
}

public static class FileKinds
{
    public static FileKind Of(string filename) => Path.GetExtension(filename).ToLowerInvariant() switch
    {
        ".pdf" or ".txt" or ".md" or ".rtf" or ".doc" or ".docx" or ".odt" or ".xls" or ".xlsx" or ".ods" or ".csv"
            or ".ppt" or ".pptx" or ".odp" or ".epub" or ".mobi" => FileKind.Document,
        ".jpg" or ".jpeg" or ".png" or ".gif" or ".webp" or ".avif" or ".heic" or ".bmp" or ".tif" or ".tiff"
            or ".svg" or ".psd" => FileKind.Picture,
        ".mp3" or ".flac" or ".wav" or ".ogg" or ".opus" or ".m4a" or ".aac" or ".wma" => FileKind.Audio,
        ".mp4" or ".mkv" or ".webm" or ".avi" or ".mov" or ".wmv" or ".m4v" or ".mpg" or ".mpeg" => FileKind.Video,
        ".zip" or ".7z" or ".rar" or ".tar" or ".gz" or ".tgz" or ".bz2" or ".xz" or ".zst" or ".cab" => FileKind.Archive,
        ".exe" or ".msi" or ".msix" or ".msixbundle" or ".appx" or ".bat" or ".cmd" or ".ps1" or ".jar"
            or ".apk" => FileKind.Program,
        ".iso" or ".img" or ".vhd" or ".vhdx" or ".dmg" => FileKind.DiskImage,
        _ => FileKind.Other,
    };
}
