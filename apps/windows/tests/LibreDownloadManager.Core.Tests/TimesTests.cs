using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

public class TimesTests
{
    private static readonly DateTimeOffset Now = new(2026, 12, 26, 20, 30, 0, TimeSpan.FromHours(6));

    [Theory]
    [InlineData("2026-12-26T23:00+06:00", "23:00")]
    [InlineData("2026-12-27T01:00+06:00", "01:00")]
    [InlineData("2026-12-26T19:00Z", "01:00")]
    [InlineData("2026-12-27T20:00+06:00", "Sunday 20:00")]
    [InlineData("2027-01-08T07:05+06:00", "8 Jan 2027, 07:05")]
    public void A_moment_says_as_much_as_it_has_to(string at, string text) =>
        Assert.Equal(text, Moment.Describe(DateTimeOffset.Parse(at, null), Now));

    [Fact]
    public void A_plan_starts_with_the_next_full_hour()
    {
        var clock = new Clock(Now);
        var moment = new MomentViewModel(clock: clock);
        Assert.Equal(new DateTimeOffset(2026, 12, 26, 21, 0, 0, Now.Offset), DateTimeOffset.FromUnixTimeSeconds(moment.Value));
        Assert.Equal("Starts in 30 min", moment.Note);
        moment.Time = new TimeSpan(20, 0, 0);
        Assert.Equal((true, "This time has passed, so it starts at once"), (moment.IsOver, moment.Note));
        moment.Day = null;
        moment.Day = moment.Day!.Value.AddDays(1);
        Assert.Equal("Starts in 23 h 30 min", moment.Note);
        var known = new MomentViewModel(moment.Value, clock);
        Assert.Equal((moment.Day, moment.Time, moment.Value), (known.Day, known.Time, known.Value));
    }

    [Fact]
    public void Hours_are_described_and_keep_at_least_one_day()
    {
        var hours = new TimeWindowViewModel();
        var changes = 0;
        hours.Changed += () => changes++;
        hours.Load(new TimeWindow { From = 23 * 60, To = 7 * 60 });
        Assert.Equal(("Every day, 23:00 to 07:00 of the next day", 0), (hours.Summary, changes));
        hours.Days[5].IsChosen = false;
        hours.Days[6].IsChosen = false;
        hours.To = hours.From;
        Assert.Equal(("Monday to Friday, the whole day", 3), (hours.Summary, changes));
        foreach (var day in hours.Days)
        {
            day.IsChosen = false;
        }
        Assert.Equal(("Fri, the whole day", (byte)0b001_0000), (hours.Summary, hours.Value.Days));
    }

    [Theory]
    [InlineData("""C:\a.exe {file}""", new[] { @"C:\a.exe", "{file}" })]
    [InlineData(""" "C:\Program Files\a.exe"  --name "" x """, new[] { @"C:\Program Files\a.exe", "--name", "", "x" })]
    [InlineData("", new string[0])]
    public void Command_lines_survive_the_way_back(string text, string[] parts)
    {
        Assert.Equal(parts, CommandLine.Split(text));
        Assert.Equal(parts, CommandLine.Split(CommandLine.Join(parts)));
    }

    private sealed class Clock(DateTimeOffset now) : TimeProvider
    {
        public override DateTimeOffset GetUtcNow() => now.ToUniversalTime();
        public override TimeZoneInfo LocalTimeZone =>
            TimeZoneInfo.CreateCustomTimeZone("test", now.Offset, "test", "test");
    }
}
