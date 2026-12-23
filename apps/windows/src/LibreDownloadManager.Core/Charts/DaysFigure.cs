namespace LibreDownloadManager.Core.Charts;

/// <summary>One bar for each day, the oldest first, today last.</summary>
public sealed record DaysFigure : Figure
{
    private const double PlotHeight = 140;
    private const double WidestBar = 24;
    private const double SmallestSpace = 2;
    private const int Week = 7;
    private static readonly int[] Distances = [1, 2, Week, 2 * Week];

    public IReadOnlyList<Day> Days { get; init; } = [];

    public override double Height(double width, IRuler ruler) => LabelledHeight(PlotHeight, ruler);

    public override Picture Draw(double width, IRuler ruler, int? marked)
    {
        var scale = Scale.UpTo(Days.Select(day => day.Downloaded).DefaultIfEmpty().Max());
        var values = scale.Lines.Select(value => (Value: value, Text: Scale.Label(value))).ToList();
        var plot = LabelledPlot(width, Height(width, ruler), ruler, values.Max(value => ruler.WidthOf(value.Text)));
        var labels = new List<Label>();
        var grid = new PathData();
        foreach (var (value, text) in values)
        {
            var y = plot.Bottom - scale.Fraction(value) * plot.Height;
            grid.Move(plot.X, y).Line(plot.Right, y);
            labels.Add(new Label(text, plot.Right + Gap, y - ruler.LineHeight / 2));
        }
        var (bars, lifted) = (new PathData(), new PathData());
        for (var day = 0; day < Days.Count; day++)
        {
            if (Days[day].Downloaded > 0)
            {
                // Little is not nothing.
                var height = Math.Max(scale.Fraction(Days[day].Downloaded) * plot.Height, 2);
                var bar = BarOf(plot, day) with { Y = plot.Bottom - height, Height = height };
                (day == marked ? lifted : bars).Block(bar, 4, isRoundOnTopOnly: true);
            }
        }
        foreach (var day in LabelledDays(plot, ruler))
        {
            var text = NameOf(day);
            var bar = BarOf(plot, day);
            var textWidth = ruler.WidthOf(text);
            var x = Math.Clamp(bar.X + (bar.Width - textWidth) / 2, 0, Math.Max(width - textWidth, 0));
            labels.Add(new Label(text, x, plot.Bottom + Gap / 2));
        }
        var ground = new PathData().Move(plot.X, plot.Bottom).Line(plot.Right, plot.Bottom);
        return new Picture(
            [
                new(LayerStyle.Line, Ink.Grid, grid.ToString(), 1),
                new(LayerStyle.Fill, Ink.Received, bars.ToString(), Opacity: marked is null ? 1 : 0.45),
                new(LayerStyle.Fill, Ink.Received, lifted.ToString()),
                new(LayerStyle.Line, Ink.Dim, ground.ToString(), 1),
            ],
            labels, plot);
    }

    public override int Points => Days.Count;

    public override int? PointAt(Area plot, double x, double y) =>
        x >= plot.X && x < plot.Right ? (int)((x - plot.X) / plot.Width * Days.Count) : null;

    public override double CenterOf(Area plot, int point)
    {
        var bar = BarOf(plot, point);
        return bar.X + bar.Width / 2;
    }

    public override int Leap(Area plot) => Week;

    public override Readout ReadoutOf(int point)
    {
        var day = Days[point];
        var rows = new List<ReadoutRow> { new(Format.Size(day.Downloaded), "downloaded") };
        if (day.Uploaded > 0)
        {
            rows.Add(new ReadoutRow(Format.Size(day.Uploaded), "sent"));
        }
        if (day.Files > 0)
        {
            rows.Add(new ReadoutRow($"{day.Files}", day.Files == 1 ? "file" : "files"));
        }
        return new Readout(day.Name, rows);
    }

    public override string Description
    {
        get
        {
            var today = Days.Count > 0 ? Days[^1].Downloaded : 0;
            var text = $"Downloaded each day: {Format.Size(today)} today, "
                + $"{Format.Size(Day.Sum(Days).Downloaded)} in {Days.Count} days";
            return Days.MaxBy(day => day.Downloaded) is { Downloaded: > 0 } most
                ? $"{text}, most on {most.Name} with {Format.Size(most.Downloaded)}"
                : text;
        }
    }

    private string NameOf(int day) => day == Days.Count - 1 ? "Today" : Days[day].ShortName;

    /// <summary>Bars get narrower before they touch.</summary>
    private Area BarOf(Area plot, int day)
    {
        var slot = plot.Width / Math.Max(Days.Count, 1);
        var width = Math.Clamp(Math.Min(slot - SmallestSpace, slot * 0.7), 1, WidestBar);
        return new Area(plot.X + slot * day + (slot - width) / 2, plot.Y, width, plot.Height);
    }

    /// <summary>Counted from today, so that today always has one.</summary>
    private IEnumerable<int> LabelledDays(Area plot, IRuler ruler)
    {
        if (Days.Count == 0)
        {
            return [];
        }
        var slot = plot.Width / Days.Count;
        var widest = Enumerable.Range(0, Days.Count).Max(day => ruler.WidthOf(NameOf(day)));
        var apart = Distances.FirstOrDefault(days => slot * days >= widest + Gap, Days.Count);
        return Enumerable.Range(0, Days.Count).Where(day => (Days.Count - 1 - day) % apart == 0);
    }
}
