using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>The speed of everything, with a small graph of the last minute.</summary>
public sealed class TotalViewModel : Observable
{
    private string speed = "";
    private string sent = "";
    private string summary = "";
    private SpeedFigure? graph;

    public string Speed { get => speed; private set => Set(ref speed, value); }
    /// <summary>Empty while nothing is sent.</summary>
    public string Sent { get => sent; private set => Set(ref sent, value); }
    /// <summary>"3 running, 2 waiting · 4 min left"</summary>
    public string Summary { get => summary; private set => Set(ref summary, value); }
    public string Spoken => $"All downloads: {Speed} received, {(Sent.Length > 0 ? $"{Sent} sent, " : "")}{Summary}";
    public SpeedFigure? Graph { get => graph; private set => Set(ref graph, value); }

    public void Show(Stats stats, IEnumerable<DownloadInfo> downloads)
    {
        Speed = Format.Speed(stats.Speed);
        Sent = stats.UploadSpeed > 0 ? Format.Speed(stats.UploadSpeed) : "";
        Summary = Describe([.. downloads], stats.Speed);
        Graph = new SpeedFigure
        {
            Received = [.. stats.SpeedHistory.TakeLast(SpeedFigure.CompactSeconds)],
            Sent = [.. stats.UploadHistory.TakeLast(SpeedFigure.CompactSeconds)],
            IsCompact = true,
        };
        Notify(nameof(Spoken));
    }

    internal static string Describe(IReadOnlyList<DownloadInfo> downloads, ulong speed)
    {
        var running = downloads.Where(info => info.State.IsActive).ToList();
        var waiting = downloads.Where(info => info.State == DownloadState.Queued).ToList();
        var counts = new (int Count, string Name)[]
        {
            (running.Count, "running"),
            (waiting.Count, "waiting"),
            (downloads.Count(info => info.State == DownloadState.Seeding), "seeding"),
        };
        var text = string.Join(", ", counts.Where(count => count.Count > 0).Select(count => $"{count.Count} {count.Name}"));
        var queue = running.Concat(waiting).ToList();
        var missing = queue.Aggregate(0UL, (sum, info) => sum + info.Missing);
        // A guess without one of the lengths would be too short.
        return missing > 0 && speed > 0 && queue.All(info => info.Total is not null)
            ? $"{text} · {Format.Duration(Math.Max(missing / speed, 1))} left"
            : text;
    }
}
