using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Tests;

public class DayTests
{
    private static readonly DateTimeOffset Now = new(2026, 12, 23, 1, 30, 0, TimeSpan.Zero);

    private static Traffic At(int day, int hour, ulong downloaded) => new()
    {
        Hour = new DateTimeOffset(2026, 12, day, hour, 0, 0, TimeSpan.Zero).ToUnixTimeSeconds(),
        Downloaded = downloaded,
        Uploaded = 1,
        Files = 1,
    };

    [Fact]
    public void Days_are_those_of_the_user()
    {
        Traffic[] hours = [At(21, 12, 1), At(22, 17, 10), At(22, 20, 100), At(23, 1, 1000)];
        var here = Day.Last(3, hours, Now, TimeZoneInfo.Utc);
        Assert.Equal([1UL, 110UL, 1000UL], here.Select(day => day.Downloaded));
        Assert.Equal(("Wed 23 December", "23 Dec"), (here[^1].Name, here[^1].ShortName));

        var dhaka = TimeZoneInfo.CreateCustomTimeZone("test", TimeSpan.FromHours(6), null, null);
        Assert.Equal([1UL, 10UL, 1100UL], Day.Last(3, hours, Now, dhaka).Select(day => day.Downloaded));

        // There it is still the day before.
        var newYork = TimeZoneInfo.CreateCustomTimeZone("test", TimeSpan.FromHours(-5), null, null);
        Assert.Equal([0UL, 1UL, 1110UL], Day.Last(3, hours, Now, newYork).Select(day => day.Downloaded));
    }

    [Fact]
    public void Sums_leave_nothing_out()
    {
        var days = Day.Last(31, [At(1, 0, 5), At(22, 0, 7)], Now, TimeZoneInfo.Utc);
        Assert.Equal(31, days.Count);
        var sum = Day.Sum(days);
        Assert.Equal((12UL, 2UL, 2U), (sum.Downloaded, sum.Uploaded, sum.Files));
    }
}
