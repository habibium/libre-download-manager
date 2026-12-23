using System.Text;

namespace LibreDownloadManager.Core;

/// <summary>What the user wants to add, wherever it comes from.</summary>
/// <param name="TorrentPaths">Torrent files on this computer.</param>
public sealed record Offer(IReadOnlyList<string> Links, IReadOnlyList<string> TorrentPaths)
{
    public static readonly Offer Nothing = new([], []);

    public bool IsEmpty => Links.Count == 0 && TorrentPaths.Count == 0;

    public static Offer FromText(string text) => Nothing with { Links = Core.Links.Find(text) };

    /// <summary>From files that were dropped or chosen. Others than torrent files are left out.</summary>
    public static Offer FromFiles(IEnumerable<string> paths) =>
        Nothing with { TorrentPaths = [.. paths.Where(TorrentFiles.IsTorrent)] };

    public static Offer FromArguments(IEnumerable<string> arguments)
    {
        var all = arguments.ToList();
        return new Offer(
            [.. all.Where(Core.Links.IsLink)], [.. all.Where(argument => !Core.Links.IsLink(argument)).Where(TorrentFiles.IsTorrent)]);
    }

    /// <summary>The second start passes on its command line as one text.</summary>
    public static Offer FromCommandLine(string commandLine)
    {
        var arguments = new List<string>();
        var current = new StringBuilder();
        var isQuoted = false;
        foreach (var character in commandLine.Append(' '))
        {
            if (character == '"')
            {
                isQuoted = !isQuoted;
            }
            else if (character != ' ' || isQuoted)
            {
                current.Append(character);
            }
            else if (current.Length > 0)
            {
                arguments.Add(current.ToString());
                current.Clear();
            }
        }
        return FromArguments(arguments);
    }
}
