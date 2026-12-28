namespace LibreDownloadManager.Core;

/// <summary>What the user wants to add, wherever it comes from.</summary>
/// <param name="TorrentPaths">Torrent files on this computer.</param>
public sealed record Offer(IReadOnlyList<string> Links, IReadOnlyList<string> TorrentPaths)
{
    public static readonly Offer Nothing = new([], []);

    /// <summary>There should be a video on the page of the only link, even if nobody can tell by the link.</summary>
    public bool WantsVideo { get; init; }

    public bool IsEmpty => Links.Count == 0 && TorrentPaths.Count == 0;

    /// <summary>For what comes one after the other before anybody could look at it.</summary>
    public Offer And(Offer other) => new([.. Links.Union(other.Links)], [.. TorrentPaths.Union(other.TorrentPaths)])
    {
        WantsVideo = WantsVideo || other.WantsVideo,
    };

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
    public static Offer FromCommandLine(string commandLine) => FromArguments(CommandLine.Split(commandLine));
}
