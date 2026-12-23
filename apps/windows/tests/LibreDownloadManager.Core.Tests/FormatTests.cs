namespace LibreDownloadManager.Core.Tests;

public class FormatTests
{
    [Theory]
    [InlineData(0, "0 B")]
    [InlineData(999, "999 B")]
    [InlineData(1_000, "1.0 kB")]
    [InlineData(999_949, "999.9 kB")]
    [InlineData(999_950, "1.0 MB")]
    [InlineData(1_500_000_000, "1.5 GB")]
    [InlineData(ulong.MaxValue, "18446.7 PB")]
    public void Sizes_look_like_those_of_the_engine(ulong bytes, string expected) =>
        Assert.Equal(expected, Format.Size(bytes));

    [Theory]
    [InlineData(0, "0 s")]
    [InlineData(59, "59 s")]
    [InlineData(120, "2 min")]
    [InlineData(130, "2 min 10 s")]
    [InlineData(660, "11 min")]
    [InlineData(3_600, "1 h")]
    [InlineData(5_400, "1 h 30 min")]
    [InlineData(100_000, "1 d 3 h")]
    [InlineData(172_800, "2 d")]
    public void Durations_too(ulong seconds, string expected) => Assert.Equal(expected, Format.Duration(seconds));

    [Theory]
    [InlineData(0, "0\u00A0%")]
    [InlineData(0.004, "under 1\u00A0%")]
    [InlineData(0.999, "99\u00A0%")]
    [InlineData(1, "100\u00A0%")]
    public void Something_is_never_nothing_and_not_quite_all_is_never_all(double fraction, string expected) =>
        Assert.Equal(expected, Format.Percent(fraction));

    [Theory]
    [InlineData("2.5", 1_000_000, 2_500_000)]
    [InlineData("2,5", 1_000_000, 2_500_000)]
    [InlineData("800", 500_000, 800_000)]
    [InlineData(" 800 ", 500_000, 800_000)]
    [InlineData("1.5 MB/s", 500_000, 1_500_000)]
    [InlineData("300k", 1_000_000, 300_000)]
    [InlineData("1MiB", 1_000_000, 1_048_576)]
    public void Reads_speeds_with_and_without_a_unit(string text, ulong current, ulong expected) =>
        Assert.Equal(expected, SpeedInput.Parse(text, current));

    [Theory]
    [InlineData(1_000)]
    [InlineData(123_000)]
    [InlineData(1_000_000)]
    [InlineData(2_500_000_000)]
    public void What_is_shown_parses_back(ulong speed) => Assert.Equal(speed, SpeedInput.Parse(Format.Speed(speed), 1));

    [Theory]
    [InlineData("fast")]
    [InlineData("")]
    [InlineData("-5k")]
    [InlineData("1.2.3k")]
    [InlineData("NaN")]
    public void Refuses_nonsense(string text) => Assert.Null(SpeedInput.Parse(text, 1_000_000));

    [Fact]
    public void Caps_extremes()
    {
        Assert.Equal(SpeedInput.Lowest, SpeedInput.Parse("0", 1_000_000));
        Assert.Equal(SpeedInput.Highest, SpeedInput.Parse("99999 GB/s", 1_000_000));
    }
}
