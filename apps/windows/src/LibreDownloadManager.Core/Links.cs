using System.Text.RegularExpressions;

namespace LibreDownloadManager.Core;

/// <summary>
/// Finds web and magnet links in text from the clipboard, a drop, the command line or the add dialog.
/// </summary>
public static partial class Links
{
    private const string MagnetStart = "magnet:?";
    private static readonly string[] Beginnings = ["http://", "https://", "ftp://", "ftps://", "magnet:"];

    public static bool IsLink(string text) => IsFileLink(text) || IsMagnet(text);

    /// <summary>What the engine can fetch a file from.</summary>
    public static bool IsFileLink(string text) => IsWebLink(text) || HasScheme(text, "ftp", "ftps");

    /// <summary>Whether a line has a link of a known kind in it, also with other words around it.</summary>
    public static bool HoldsLink(string line) =>
        Beginnings.Any(beginning => line.Contains(beginning, StringComparison.OrdinalIgnoreCase));

    /// <summary>Whether it names a torrent, not just any magnet link.</summary>
    public static bool IsMagnet(string text) =>
        text.StartsWith(MagnetStart, StringComparison.OrdinalIgnoreCase)
        && !text.Any(c => char.IsWhiteSpace(c) || char.IsControl(c))
        && Parameters(text).Any(part => part.StartsWith("xt=urn:bt", StringComparison.OrdinalIgnoreCase)
            && part.Length > "xt=urn:btih:".Length);

    /// <summary>A link that leads to a torrent, as far as one can tell.</summary>
    public static bool IsTorrent(string text) => IsMagnet(text)
        || (IsWebLink(text) && text.Split('?', '#')[0].EndsWith(TorrentFiles.Extension, StringComparison.OrdinalIgnoreCase));

    /// <summary>For the eyes only: "ftp://ada:•••@files.example.org/a".</summary>
    public static string WithoutPassword(string link) => Password().Replace(link, "$1:•••@");

    [GeneratedRegex(@"^([^:/?#]+://[^:/?#@]*):[^/?#]+@")]
    private static partial Regex Password();

    /// <summary>The name that a magnet link gives its download, or else the link as it may be shown.</summary>
    public static string NameOf(string link)
    {
        var name = IsMagnet(link)
            ? Parameters(link).FirstOrDefault(part => part.StartsWith("dn=", StringComparison.OrdinalIgnoreCase))
            : null;
        name = name is null ? "" : Uri.UnescapeDataString(name[3..].Replace('+', ' ')).Trim();
        return name.Length > 0 ? name : WithoutPassword(link);
    }

    public static bool IsWebLink(string text) => HasScheme(text, "http", "https");

    private static bool HasScheme(string text, params ReadOnlySpan<string> schemes)
    {
        var separator = text.IndexOf("://", StringComparison.Ordinal);
        if (separator < 0 || text.Any(c => char.IsWhiteSpace(c) || char.IsControl(c)))
        {
            return false;
        }
        var scheme = text[..separator];
        var rest = text.AsSpan(separator + 3);
        if (rest.Length == 0 || rest[0] is '/' or '?' or '#')
        {
            return false;
        }
        foreach (var known in schemes)
        {
            if (scheme.Equals(known, StringComparison.OrdinalIgnoreCase))
            {
                return true;
            }
        }
        return false;
    }

    /// <summary>The site of a link, or the link itself if it has none.</summary>
    public static string HostOf(string link) =>
        Uri.TryCreate(link, UriKind.Absolute, out var address) && address.Host.Length > 0 ? address.Host : link;

    /// <summary>The host, with its port if that is not the usual one.</summary>
    public static string SiteOf(string link) =>
        Uri.TryCreate(link, UriKind.Absolute, out var address) && address.Host.Length > 0
            ? address.IsDefaultPort ? address.Host : $"{address.Host}:{address.Port}"
            : "";

    /// <summary>Every link in the text, without duplicates.</summary>
    public static IReadOnlyList<string> Find(string text) =>
        [.. text.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries).Where(IsLink).Distinct()];

    /// <summary>
    /// The links if the text consists of nothing else, so that prose which merely mentions a link is
    /// left alone. Otherwise empty.
    /// </summary>
    public static IReadOnlyList<string> OnlyLinks(string text)
    {
        var lines = Lines(text);
        return lines.All(IsLink) ? lines : [];
    }

    /// <summary>
    /// What the user typed, one entry per line. Not checked: the engine decides what it accepts and
    /// explains why not.
    /// </summary>
    public static IReadOnlyList<string> Lines(string text) =>
        [.. text.Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries).Distinct()];

    private static string[] Parameters(string magnet) => magnet[MagnetStart.Length..].Split('&');
}
