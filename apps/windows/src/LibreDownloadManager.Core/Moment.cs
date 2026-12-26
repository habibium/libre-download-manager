using System.Globalization;

namespace LibreDownloadManager.Core;

/// <summary>Times of day, for plans.</summary>
public static class Moment
{
    /// <summary>"01:00" if it is clear which one, or else with the day.</summary>
    public static string Describe(DateTimeOffset at, DateTimeOffset now)
    {
        at = at.ToOffset(now.Offset);
        var distance = at - now;
        var isClear = at.Date == now.Date || (distance > TimeSpan.Zero && distance < TimeSpan.FromHours(18));
        var pattern = isClear ? "HH:mm"
            : distance.Duration() < TimeSpan.FromDays(6) ? "dddd HH:mm"
            : "d MMM yyyy, HH:mm";
        return at.ToString(pattern, CultureInfo.InvariantCulture);
    }

    public static string Describe(long unixSeconds)
    {
        var at = DateTimeOffset.FromUnixTimeSeconds(unixSeconds).ToLocalTime();
        return Describe(at, DateTimeOffset.Now.ToOffset(at.Offset));
    }

    /// <summary>"07:00" for minutes since midnight.</summary>
    public static string OfDay(int minutes) =>
        TimeSpan.FromMinutes(minutes).ToString(@"hh\:mm", CultureInfo.InvariantCulture);
}
