namespace LibreDownloadManager.Core.Charts;

/// <summary>Speed over the last seconds, one sample per second, the latest last.</summary>
public sealed record SpeedFigure : Figure
{
    public const int CompactSeconds = 60;
    private const double PlotHeight = 120;
    private const double CompactHeight = 36;
    private static readonly int[] Spans = [60, 120, 300];

    public IReadOnlyList<ulong> Received { get; init; } = [];
    public IReadOnlyList<ulong> Sent { get; init; } = [];
    /// <summary>Bytes per second; 0 means unlimited.</summary>
    public ulong Limit { get; init; }
    public ulong? Average { get; init; }
    /// <summary>The last sample is of this moment, not of the time when the download stopped.</summary>
    public bool IsLive { get; init; } = true;
    /// <summary>Without labels and exact values, for a line of text next to it.</summary>
    public bool IsCompact { get; init; }

    public bool IsSending => Sent.Any(speed => speed > 0);

    /// <summary>A young download has a graph that is as long as its life, rounded up.</summary>
    private int Seconds
    {
        get
        {
            var longest = Math.Max(Received.Count, Sent.Count);
            return IsCompact ? CompactSeconds : Spans.FirstOrDefault(span => longest <= span, Spans[^1]);
        }
    }

    private Scale Scale
    {
        get
        {
            var highest = Math.Max(HighestOf(Received), HighestOf(Sent));
            // A limit far above the line would press it to the ground.
            var isLimitNear = highest == 0 || Limit <= highest * 2;
            return Scale.UpTo(isLimitNear ? Math.Max(highest, Limit) : highest);
        }
    }

    public override double Height(double width, IRuler ruler) =>
        IsCompact ? CompactHeight : LabelledHeight(PlotHeight, ruler);

    public override Picture Draw(double width, IRuler ruler, int? marked)
    {
        var scale = Scale;
        var labels = new List<Label>();
        var plot = new Area(0, 2, width, CompactHeight - 3);
        var grid = new PathData();
        if (!IsCompact)
        {
            var values = scale.Lines.Select(value => (Value: value, Text: $"{Scale.Label(value)}/s")).ToList();
            plot = LabelledPlot(width, Height(width, ruler), ruler, values.Max(value => ruler.WidthOf(value.Text)));
            grid.Move(plot.X, plot.Bottom).Line(plot.Right, plot.Bottom);
            foreach (var (value, text) in values)
            {
                var y = HeightOf(value);
                grid.Move(plot.X, y).Line(plot.Right, y);
                labels.Add(new Label(text, plot.Right + Gap, y - ruler.LineHeight / 2));
            }
            var end = IsLive ? "now" : "end";
            labels.Add(new Label(Moment(Seconds), plot.X, plot.Bottom + Gap / 2));
            labels.Add(new Label(end, plot.Right - ruler.WidthOf(end), plot.Bottom + Gap / 2));
        }

        var limit = new PathData();
        if (!IsCompact && Limit > 0 && Limit <= scale.Top)
        {
            var y = HeightOf(Limit);
            limit.Move(plot.X, y).Line(plot.Right, y);
            var above = y - ruler.LineHeight - 1;
            labels.Add(new Label($"Limit {Scale.Label(Limit)}/s", plot.X, above >= 0 ? above : y + 2));
        }

        var received = LineOf(Received);
        var sent = IsSending ? LineOf(Sent) : [];
        var ground = new PathData();
        if (received.Count > 1)
        {
            ground = PathOf(received).Line(received[^1].X, plot.Bottom).Line(received[0].X, plot.Bottom).Close();
        }
        var thickness = IsCompact ? 1.5 : 2;
        var layers = new List<Layer>
        {
            new(LayerStyle.Line, Ink.Grid, grid.ToString(), 1),
            new(LayerStyle.Fill, Ink.Received, ground.ToString(), Opacity: 0.16),
            new(LayerStyle.Dashes, Ink.Dim, limit.ToString(), 1.5),
            new(LayerStyle.Line, Ink.Sent, PathOf(sent).ToString(), thickness),
            new(LayerStyle.Line, Ink.Received, PathOf(received).ToString(), thickness),
        };
        if (marked is { } point && !IsCompact)
        {
            var x = CenterOf(plot, point);
            var line = new PathData().Move(x, plot.Y).Line(x, plot.Bottom);
            layers.Add(new Layer(LayerStyle.Line, Ink.Dim, line.ToString(), 1));
            layers.Add(new Layer(LayerStyle.Fill, Ink.Sent, IsSending ? DotOn(Sent) : ""));
            layers.Add(new Layer(LayerStyle.Fill, Ink.Received, DotOn(Received)));

            string DotOn(IReadOnlyList<ulong> samples) =>
                SampleAt(samples, point) is { } speed ? new PathData().Dot(x, HeightOf(speed), 4).ToString() : "";
        }
        return new Picture(layers, labels, plot);

        double HeightOf(ulong speed) => plot.Bottom - scale.Fraction(speed) * plot.Height;

        List<(double X, double Y)> LineOf(IReadOnlyList<ulong> samples)
        {
            var line = new List<(double, double)>();
            for (var point = 0; point < Seconds; point++)
            {
                if (SampleAt(samples, point) is { } speed)
                {
                    line.Add((CenterOf(plot, point), HeightOf(speed)));
                }
            }
            return line;
        }
    }

    public override int Points => IsCompact ? 0 : Seconds;

    public override int? PointAt(Area plot, double x, double y)
    {
        var isInside = x >= plot.X && x <= plot.Right + Gap;
        return isInside ? Math.Min((int)Math.Round((x - plot.X) / plot.Width * (Seconds - 1)), Seconds - 1) : null;
    }

    public override double CenterOf(Area plot, int point) => plot.X + (double)point / (Seconds - 1) * plot.Width;

    public override Readout ReadoutOf(int point)
    {
        var seconds = Seconds - 1 - point;
        var title = seconds > 0 ? Moment(seconds) : IsLive ? "Now" : "At the end";
        IReadOnlyList<ReadoutRow> rows = IsSending
            ? [new(ValueOf(Received), "received", Ink.Received), new(ValueOf(Sent), "sent", Ink.Sent)]
            : [new(ValueOf(Received))];
        return new Readout(title, rows);

        string ValueOf(IReadOnlyList<ulong> samples) =>
            SampleAt(samples, point) is { } speed ? Format.Speed(speed) : "Not running";
    }

    public override string Description
    {
        get
        {
            var parts = new List<string>();
            var now = Format.Speed(Received.Count > 0 ? Received[^1] : 0);
            parts.Add(IsLive ? now : $"{now} at the end");
            if (Average is { } average)
            {
                parts.Add($"{Format.Speed(average)} on average");
            }
            if (IsSending)
            {
                parts.Add($"{Format.Speed(Sent[^1])} sent");
            }
            if (Limit > 0)
            {
                parts.Add($"limited to {Format.Speed(Limit)}");
            }
            return $"Speed: {string.Join(", ", parts)}";
        }
    }

    private static PathData PathOf(List<(double X, double Y)> line)
    {
        var path = new PathData();
        // One point is no line.
        if (line.Count > 1)
        {
            path.Move(line[0].X, line[0].Y);
            foreach (var (x, y) in line.Skip(1))
            {
                path.Line(x, y);
            }
        }
        return path;
    }

    private string Moment(int seconds) =>
        $"{Format.Duration((ulong)seconds)} {(IsLive ? "ago" : "before the end")}";

    /// <summary>Null if the download was not there yet.</summary>
    private ulong? SampleAt(IReadOnlyList<ulong> samples, int point)
    {
        var index = samples.Count - Seconds + point;
        return index >= 0 && index < samples.Count ? samples[index] : null;
    }

    private ulong HighestOf(IReadOnlyList<ulong> samples) => samples.TakeLast(Seconds).DefaultIfEmpty().Max();
}
