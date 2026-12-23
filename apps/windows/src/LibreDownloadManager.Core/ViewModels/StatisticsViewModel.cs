using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>All downloads together. Asks the engine only while it is visible.</summary>
public sealed class StatisticsViewModel : Observable
{
    private const int Days = 31;
    private const int Week = 7;

    private readonly Func<IEnumerable<DownloadInfo>> downloads;
    private readonly TimeZoneInfo zone;
    private readonly Poll poll;
    private bool isOpen;
    private bool isWindowVisible = true;

    public StatisticsViewModel(IEngine engine, Func<IEnumerable<DownloadInfo>> downloads, TimeZoneInfo? zone = null)
    {
        this.downloads = downloads;
        this.zone = zone ?? TimeZoneInfo.Local;
        poll = new Poll(async () => Show(await engine.QueryAsync(Methods.Stats, new Empty()), DateTimeOffset.Now));
    }

    public bool IsOpen
    {
        get => isOpen;
        set
        {
            isOpen = value;
            poll.IsActive = isOpen && isWindowVisible;
        }
    }

    internal bool IsWindowVisible
    {
        set
        {
            isWindowVisible = value;
            poll.IsActive = isOpen && isWindowVisible;
        }
    }

    public bool HasStats { get; private set; }
    public SpeedFigure? Speed { get; private set; }
    public ObservableCollection<NumberRow> SpeedNumbers { get; } = [];
    public DaysFigure? EachDay { get; private set; }
    public ObservableCollection<NumberRow> DayNumbers { get; } = [];
    public ObservableCollection<NumberRow> TotalNumbers { get; } = [];

    public bool KnowsSpace { get; private set; }
    public ObservableCollection<NumberRow> SpaceNumbers { get; } = [];
    /// <summary>How much of the free space the queue still needs, in percent.</summary>
    public double NeededShare { get; private set; }
    public bool IsShortOfSpace => SpaceWarning.Length > 0;
    public string SpaceWarning { get; private set; } = "";

    public void Show(Stats stats, DateTimeOffset now)
    {
        HasStats = true;
        Speed = new SpeedFigure { Received = stats.SpeedHistory, Sent = stats.UploadHistory };
        var isSending = Speed.IsSending;
        // The time in which nothing was running would only make it smaller.
        var running = stats.SpeedHistory.Where(speed => speed > 0).ToList();
        Number[] speeds =
        [
            new(Format.Speed(stats.Speed), isSending ? "Receiving" : "Now", isSending ? Ink.Received : null),
            .. isSending ? [new Number(Format.Speed(stats.UploadSpeed), "Sending", Ink.Sent)] : Array.Empty<Number>(),
            new(Format.Speed(running.Count > 0 ? (ulong)running.Average(speed => (double)speed) : 0), "Average"),
            new(Format.Speed(running.DefaultIfEmpty().Max()), "Highest"),
        ];
        Show(speeds, SpeedNumbers);

        var days = Day.Last(Days, stats.Hours, now, zone);
        EachDay = new DaysFigure { Days = days };
        var month = Day.Sum(days);
        Number[] sums =
        [
            new(Format.Size(days[^1].Downloaded), "Today"),
            new(Format.Size(Day.Sum(days.TakeLast(Week)).Downloaded), "7 days"),
            new(Format.Size(month.Downloaded), "31 days"),
            .. month.Uploaded > 0 ? [new Number(Format.Size(month.Uploaded), "Sent in 31 days")] : Array.Empty<Number>(),
        ];
        Show(sums, DayNumbers);
        Show(
            [
                new(Format.Size(stats.TotalDownloaded), "Downloaded"), new($"{stats.TotalFiles:N0}", "Files"),
                new(Format.Size(stats.TotalUploaded), "Sent"),
            ], TotalNumbers);
        ShowSpace(stats.FreeSpace);
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(HasStats), nameof(Speed), nameof(EachDay), nameof(KnowsSpace), nameof(NeededShare),
            nameof(SpaceWarning), nameof(IsShortOfSpace),
        ])
        {
            Notify(name);
        }
    }

    private void ShowSpace(ulong? free)
    {
        KnowsSpace = free is not null;
        if (free is not { } bytes)
        {
            return;
        }
        var needed = SpaceCheck.NeedsOf(downloads()).Values.Aggregate(0UL, (sum, need) => sum + need);
        Show([new(Format.Size(bytes), "Free"), new(Format.Size(needed), "Still needed by the queue")], SpaceNumbers);
        NeededShare = needed == 0 ? 0 : bytes == 0 ? 100 : Math.Min((double)needed / bytes * 100, 100);
        SpaceWarning = needed > bytes ? Format.Unbroken(
            $"{Format.Size(needed - bytes)} are missing. Free up space or remove downloads from the queue.") : "";
    }

    private static void Show(IReadOnlyList<Number> numbers, ObservableCollection<NumberRow> rows) =>
        Show(numbers, rows, () => new NumberRow(), (row, number) => row.Show(number));
}
