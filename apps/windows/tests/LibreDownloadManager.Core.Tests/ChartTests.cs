using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;

namespace LibreDownloadManager.Core.Tests;

public class ChartTests
{
    private static readonly Svg.Ruler Ruler = new();

    [Theory]
    [InlineData(0, 1_000_000)]
    [InlineData(1, 1_000)]
    [InlineData(1_600_000, 2_000_000)]
    [InlineData(2_000_000, 2_000_000)]
    [InlineData(2_000_001, 3_000_000)]
    [InlineData(3_200_000, 4_000_000)]
    [InlineData(7_000_000, 7_500_000)]
    [InlineData(9_100_000, 10_000_000)]
    [InlineData(5_000_000_000_000, 5_000_000_000_000)]
    public void An_axis_ends_at_a_round_number(ulong highest, ulong top) => Assert.Equal(top, Scale.UpTo(highest).Top);

    [Fact]
    public void An_axis_has_two_or_three_lines()
    {
        foreach (var highest in Enumerable.Range(1, 60).Select(n => (ulong)n * 137_731).Concat<ulong>([0, 1, 999, 1_000_000_007]))
        {
            var scale = Scale.UpTo(highest);
            Assert.InRange(scale.Lines.Count(), 2, 3);
            Assert.Equal(scale.Top, scale.Lines.Last());
            Assert.True(scale.Top >= highest);
        }
        Assert.Equal(["2 MB", "7.5 MB", "500 B"], new ulong[] { 2_000_000, 7_500_000, 500 }.Select(Scale.Label));
    }

    // Speed

    private static ulong[] Wave(int seconds, double middle) =>
        [.. Enumerable.Range(0, seconds).Select(second => (ulong)(middle * (1 + 0.25 * Math.Sin(second / 9.0) + 0.1 * Math.Sin(second * 1.7))))];

    [Fact]
    public void A_young_download_has_a_short_graph()
    {
        SpeedFigure Of(int seconds) => new() { Received = Wave(seconds, 1e6) };
        Assert.Equal((60, 120, 300, 300), (Of(5).Points, Of(61).Points, Of(121).Points, Of(300).Points));
        Assert.Equal("Not running", Of(5).ReadoutOf(0).Rows[0].Value);
        Assert.Equal("Now", Of(5).ReadoutOf(59).Title);
        Assert.Equal("59 s ago", Of(5).ReadoutOf(0).Title);
    }

    [Fact]
    public void The_line_ends_now_and_stays_in_the_plot()
    {
        var figure = new SpeedFigure { Received = [0, 2_000_000, 1_000_000] };
        var picture = figure.Draw(400, Ruler, marked: null);
        var line = picture.Layers[^1].Data;
        Assert.EndsWith(
            FormattableString.Invariant($"L{picture.Plot.Right:0.##},{picture.Plot.Y + picture.Plot.Height / 2:0.##}"), line,
            StringComparison.Ordinal);
        Assert.Equal(["1 MB/s", "2 MB/s", "1 min ago", "now"], picture.Labels.Select(label => label.Text));
        Assert.All(picture.Labels, label => Assert.True(label.X + Ruler.WidthOf(label.Text) <= 400));
    }

    [Fact]
    public void Dots_are_no_line_and_nothing_is_nothing()
    {
        Assert.Equal("", new SpeedFigure { Received = [5] }.Draw(400, Ruler, null).Layers[^1].Data);
        Assert.Equal("Speed: 0 B/s", new SpeedFigure().Description);
    }

    [Fact]
    public void The_pointer_finds_the_second_it_is_on()
    {
        var figure = new SpeedFigure { Received = Wave(300, 1e6), Sent = Wave(300, 2e5) };
        var plot = figure.Draw(400, Ruler, null).Plot;
        foreach (var point in new[] { 0, 1, 150, 299 })
        {
            Assert.Equal(point, figure.PointAt(plot, figure.CenterOf(plot, point), 5));
        }
        Assert.Null(figure.PointAt(plot, -1, 5));
        Assert.Equal(["received", "sent"], figure.ReadoutOf(299).Rows.Select(row => row.Label));
    }

    [Fact]
    public void A_limit_is_shown_only_near_the_line()
    {
        var figure = new SpeedFigure { Received = Wave(60, 1e6), Limit = 1_500_000, Average = 900_000 };
        Assert.Contains(figure.Draw(400, Ruler, null).Labels, label => label.Text == "Limit 1.5 MB/s");
        Assert.DoesNotContain(
            (figure with { Limit = 90_000_000 }).Draw(400, Ruler, null).Labels,
            label => label.Text.StartsWith("Limit", StringComparison.Ordinal));
        Assert.EndsWith("900.0 kB/s on average, limited to 1.5 MB/s", figure.Description, StringComparison.Ordinal);
    }

    // Parts

    private static MapFigure Map(byte[] cells, ulong total, params ulong[] positions) => new()
    {
        Cells = cells, Total = total, Connections = [.. positions.Select(position => new Connection { Position = position })],
    };

    [Theory]
    [InlineData(280, 16)]
    [InlineData(312, 32)]
    [InlineData(760, 64)]
    [InlineData(4000, 64)]
    public void A_wide_map_has_longer_rows(double width, int columns) =>
        Assert.Equal(columns, Map(new byte[256], 1000).Leap(new Area(0, 0, width, 0)));

    [Fact]
    public void Positions_belong_to_the_stretch_they_are_in()
    {
        var huge = Map(new byte[256], 5_000_000_000_000);
        Assert.Equal([0, 255, 255], new ulong[] { 0, 4_999_999_999_999, 5_000_000_000_000 }.Select(huge.CellOf));
        Assert.Equal(85, Map(new byte[256], 3).CellOf(1));
        Assert.Equal(255, Map(new byte[256], 0).CellOf(7));
        Assert.Equal((0, 1, 7, 8), (MapFigure.ShadeOf(0), MapFigure.ShadeOf(1), MapFigure.ShadeOf(99), MapFigure.ShadeOf(100)));
    }

    [Fact]
    public void The_pointer_finds_the_cell_it_is_on()
    {
        var map = Map(new byte[256], 256_000);
        var plot = map.Draw(760, Ruler, null).Plot;
        Assert.Equal([0, 63, 64, 255], new[] { (3.0, 3.0), (756.0, 3.0), (3.0, 15.0), (756.0, 45.0) }
            .Select(at => map.PointAt(plot, at.Item1, at.Item2)));
        Assert.Null(map.PointAt(plot, 5, 500));
        Assert.Null(map.PointAt(plot, -5, 5));
    }

    [Fact]
    public void A_map_says_what_it_shows()
    {
        Assert.Equal("Map of the file: 100\u00A0% there", Map([100, 100], 100).Description);
        var map = Map([100, 0, 100, 20], 100, 30, 80);
        Assert.Equal("Map of the file: 55\u00A0% there, 2 gaps, 2 connections", map.Description);
        Assert.Equal("25 B to 50 B, 0\u00A0% there, 0 B/s connection", map.ReadoutOf(1).Spoken);
    }

    // Days

    private static DaysFigure Month(params ulong[] last) => new()
    {
        Days = [.. Enumerable.Range(0, 31).Select(day => new Day(
            new DateOnly(2026, 11, 23).AddDays(day), day >= 31 - last.Length ? last[day - 31 + last.Length] : 0, 0, 2))],
    };

    [Fact]
    public void Today_always_has_a_label()
    {
        foreach (var width in new[] { 300.0, 500, 1200 })
        {
            var labels = Month(5).Draw(width, Ruler, null).Labels.Where(label => label.Y > 140).ToList();
            Assert.Contains(labels, label => label.Text == "Today");
            Assert.All(labels.Zip(labels.Skip(1)), pair => Assert.True(pair.First.X + Ruler.WidthOf(pair.First.Text) < pair.Second.X));
        }
    }

    [Fact]
    public void Days_can_be_read_one_by_one()
    {
        var month = Month(1_000_000, 0, 3_000_000);
        Assert.Equal("Wed 23 December, 3.0 MB downloaded, 2 files", month.ReadoutOf(30).Spoken);
        Assert.Equal(
            "Downloaded each day: 3.0 MB today, 4.0 MB in 31 days, most on Wed 23 December with 3.0 MB", month.Description);
        var plot = month.Draw(500, Ruler, null).Plot;
        Assert.Equal(30, month.PointAt(plot, month.CenterOf(plot, 30), 0));
    }

    /// <summary>Pictures for people, see <see cref="Svg.Save"/>.</summary>
    [Fact]
    public void Can_be_looked_at()
    {
        var random = new Random(1);
        var cells = new byte[256];
        foreach (var part in Enumerable.Range(0, 8))
        {
            var length = 10 + part * 2;
            Array.Fill(cells, (byte)100, part * 32, length);
            cells[part * 32 + length] = (byte)(20 + part * 9);
        }
        ulong[] ends = [.. Enumerable.Range(0, 8).Select(part => (ulong)(part * 32 + 10 + part * 2) * 1_000_000)];
        foreach (var width in new[] { 330.0, 430, 900 })
        {
            Svg.Save($"speed-{width}", new SpeedFigure { Received = Wave(300, 14e6), Sent = Wave(300, 1.4e6) }, width, 200);
            Svg.Save($"speed-limit-{width}", new SpeedFigure { Received = Wave(75, 1.9e6), Limit = 2_000_000 }, width);
            Svg.Save($"map-{width}", Map(cells, 256_000_000, ends), width, 100);
            var days = Enumerable.Range(0, 31).Select(_ => (ulong)Math.Max(random.Next(-3000, 14_000), 0) * 1_000_000).ToArray();
            Svg.Save($"days-{width}", Month(days), width, width > 400 ? 12 : null);
        }
        Svg.Save("compact", new SpeedFigure { Received = Wave(60, 14e6), Sent = Wave(60, 3e6), IsCompact = true }, 160);
        Assert.Equal(36, new SpeedFigure { IsCompact = true }.Height(160, Ruler));
    }
}
