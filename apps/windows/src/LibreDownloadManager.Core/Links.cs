namespace LibreDownloadManager.Core;

/// <summary>Finds web links in text from the clipboard, a drop, the command line or the add dialog.</summary>
public static class Links
{
    public static bool IsLink(string text)
    {
        var separator = text.IndexOf("://", StringComparison.Ordinal);
        if (separator < 0 || text.Any(c => char.IsWhiteSpace(c) || char.IsControl(c)))
        {
            return false;
        }
        var scheme = text[..separator];
        var rest = text.AsSpan(separator + 3);
        return (scheme.Equals("http", StringComparison.OrdinalIgnoreCase)
                || scheme.Equals("https", StringComparison.OrdinalIgnoreCase))
            && rest.Length > 0 && rest[0] is not ('/' or '?' or '#');
    }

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
}
