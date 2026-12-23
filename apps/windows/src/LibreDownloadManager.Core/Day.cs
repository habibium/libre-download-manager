using System.Globalization;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core;

/// <summary>The traffic of a day in the time zone of the user.</summary>
public sealed record Day(DateOnly Date, ulong Downloaded = 0, ulong Uploaded = 0, uint Files = 0)
{
    /// <summary>"Mon 21 December"</summary>
    public string Name => Date.ToString("ddd d MMMM", CultureInfo.InvariantCulture);
    /// <summary>"21 Dec"</summary>
    public string ShortName => Date.ToString("d MMM", CultureInfo.InvariantCulture);

    /// <summary>The last days, today last, also those without any traffic.</summary>
    public static IReadOnlyList<Day> Last(int count, IEnumerable<Traffic> hours, DateTimeOffset now, TimeZoneInfo zone)
    {
        var today = DateIn(now);
        var days = Enumerable.Range(0, count).Select(index => new Day(today.AddDays(index + 1 - count))).ToArray();
        foreach (var hour in hours)
        {
            var index = DateIn(DateTimeOffset.FromUnixTimeSeconds(hour.Hour)).DayNumber - days[0].Date.DayNumber;
            if (index >= 0 && index < count)
            {
                days[index] += hour;
            }
        }
        return days;

        DateOnly DateIn(DateTimeOffset time) => DateOnly.FromDateTime(TimeZoneInfo.ConvertTime(time, zone).DateTime);
    }

    public static Day Sum(IEnumerable<Day> days) => days.Aggregate(
        new Day(default(DateOnly)), (sum, day) => sum with
        {
            Downloaded = sum.Downloaded + day.Downloaded,
            Uploaded = sum.Uploaded + day.Uploaded,
            Files = sum.Files + day.Files,
        });

    public static Day operator +(Day day, Traffic hour) => day with
    {
        Downloaded = day.Downloaded + hour.Downloaded,
        Uploaded = day.Uploaded + hour.Uploaded,
        Files = day.Files + hour.Files,
    };
}
