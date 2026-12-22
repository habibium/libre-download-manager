namespace LibreDownloadManager.Core.Tests;

public class SpeedTests
{
    [Theory]
    [InlineData("2.5", 1_000_000, 2_500_000)]
    [InlineData("2,5", 1_000_000, 2_500_000)]
    [InlineData("800", 500_000, 800_000)]
    [InlineData(" 800 ", 500_000, 800_000)]
    [InlineData("1.5 MB/s", 500_000, 1_500_000)]
    [InlineData("300k", 1_000_000, 300_000)]
    [InlineData("1MiB", 1_000_000, 1_048_576)]
    public void Reads_speeds_with_and_without_a_unit(string text, ulong current, ulong expected) =>
        Assert.Equal(expected, Speed.Parse(text, current));

    [Theory]
    [InlineData(1_000, "1.0 kB/s")]
    [InlineData(123_000, "123.0 kB/s")]
    [InlineData(999_950, "1.0 MB/s")]
    [InlineData(1_000_000, "1.0 MB/s")]
    [InlineData(2_500_000_000, "2.5 GB/s")]
    public void Formats_like_the_engine(ulong speed, string expected) => Assert.Equal(expected, Speed.Format(speed));

    [Theory]
    [InlineData(1_000)]
    [InlineData(123_000)]
    [InlineData(1_000_000)]
    [InlineData(2_500_000_000)]
    public void What_is_shown_parses_back(ulong speed) => Assert.Equal(speed, Speed.Parse(Speed.Format(speed), 1));

    [Theory]
    [InlineData("fast")]
    [InlineData("")]
    [InlineData("-5k")]
    [InlineData("1.2.3k")]
    [InlineData("NaN")]
    public void Refuses_nonsense(string text) => Assert.Null(Speed.Parse(text, 1_000_000));

    [Fact]
    public void Caps_extremes()
    {
        Assert.Equal(Speed.LowestLimit, Speed.Parse("0", 1_000_000));
        Assert.Equal(Speed.HighestLimit, Speed.Parse("99999 GB/s", 1_000_000));
    }
}
