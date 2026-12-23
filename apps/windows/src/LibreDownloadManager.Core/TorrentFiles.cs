namespace LibreDownloadManager.Core;

/// <param name="Content">In Base64, as the engine wants it.</param>
public sealed record TorrentSource(string Name, string Content);

public static class TorrentFiles
{
    public const string Extension = ".torrent";

    /// <summary>A request holds the file in Base64, and the engine takes 16 MB.</summary>
    private const int LargestFile = 12_000_000;

    public static bool IsTorrent(string path) => path.EndsWith(Extension, StringComparison.OrdinalIgnoreCase);

    /// <exception cref="InvalidDataException">The message is fit for the user.</exception>
    public static async Task<TorrentSource> ReadAsync(string path)
    {
        var name = Path.GetFileName(path);
        byte[] content;
        try
        {
            if (new FileInfo(path).Length > LargestFile)
            {
                throw new InvalidDataException($"“{name}” is too large for a torrent file");
            }
            content = await File.ReadAllBytesAsync(path).ConfigureAwait(false);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            throw new InvalidDataException($"“{name}” cannot be read: {error.Message}", error);
        }
        // A dictionary whose first key has a length.
        if (content is not [(byte)'d', >= (byte)'0' and <= (byte)'9', ..])
        {
            throw new InvalidDataException($"“{name}” is not a torrent file");
        }
        return new TorrentSource(name, Convert.ToBase64String(content));
    }
}
