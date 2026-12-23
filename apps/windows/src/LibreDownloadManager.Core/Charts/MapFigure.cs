using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Charts;

/// <summary>A map of a file: which stretches are there, and where the connections are.</summary>
public sealed record MapFigure : Figure
{
    private const double Space = 2;
    /// <summary>Leaves room for the outline of a connection.</summary>
    private const double Margin = 2;
    private const double SmallestPitch = 9;
    /// <summary>Between nothing and everything.</summary>
    private const int Shades = 8;
    private static readonly int[] RowLengths = [64, 32];

    /// <summary>In percent. All stretches have the same length.</summary>
    public IReadOnlyList<byte> Cells { get; init; } = [];
    public ulong Total { get; init; }
    public IReadOnlyList<Connection> Connections { get; init; } = [];

    public override double Height(double width, IRuler ruler)
    {
        var grid = GridFor(width);
        return Cells.Count == 0 ? 0 : grid.Rows * grid.Pitch - Space + 2 * Margin;
    }

    public override Picture Draw(double width, IRuler ruler, int? marked)
    {
        var grid = GridFor(width);
        var radius = Math.Min(grid.Pitch / 5, 4);
        var paths = Enumerable.Range(0, Shades + 1).Select(_ => new PathData()).ToArray();
        for (var cell = 0; cell < Cells.Count; cell++)
        {
            paths[ShadeOf(Cells[cell])].Block(grid.CellAt(cell), radius);
        }
        var layers = paths.Select((path, shade) => shade == 0
            ? new Layer(LayerStyle.Fill, Ink.Track, path.ToString())
            : new Layer(LayerStyle.Fill, Ink.Received, path.ToString(), Opacity: 0.25 + 0.75 * shade / Shades)).ToList();

        var outline = new PathData();
        foreach (var cell in Connections.Select(connection => CellOf(connection.Position)).Distinct().Order())
        {
            outline.Block(Around(cell), radius + 1);
        }
        layers.Add(new Layer(LayerStyle.Line, Ink.Strong, outline.ToString(), 2));
        if (marked is { } point)
        {
            var mark = new PathData().Block(Around(point), radius + 1);
            layers.Add(new Layer(LayerStyle.Line, Ink.Dim, mark.ToString(), 2));
        }
        return new Picture(layers, [], new Area(0, 0, width, Height(width, ruler)));

        Area Around(int cell)
        {
            var area = grid.CellAt(cell);
            return new Area(area.X - 1, area.Y - 1, area.Width + 2, area.Height + 2);
        }
    }

    public override int Points => Cells.Count;

    public override int? PointAt(Area plot, double x, double y)
    {
        var grid = GridFor(plot.Width);
        var (column, row) = ((int)Math.Floor((x - Margin) / grid.Pitch), (int)Math.Floor((y - Margin) / grid.Pitch));
        var cell = row * grid.Columns + column;
        return column >= 0 && column < grid.Columns && row >= 0 && cell < Cells.Count ? cell : null;
    }

    public override double CenterOf(Area plot, int point)
    {
        var area = GridFor(plot.Width).CellAt(point);
        return area.X + area.Width / 2;
    }

    public override int Leap(Area plot) => GridFor(plot.Width).Columns;

    public override Readout ReadoutOf(int point)
    {
        var (start, end) = (EdgeOf(point), EdgeOf(point + 1));
        var rows = Connections.Where(connection => CellOf(connection.Position) == point)
            .Select(connection => new ReadoutRow(Format.Speed(connection.Speed), "connection"))
            .Prepend(new ReadoutRow(Format.Percent(Cells[point] / 100.0), "there"));
        return new Readout($"{Format.Size(start)} to {Format.Size(end)}", [.. rows]);
    }

    public override string Description
    {
        get
        {
            var there = Cells.Count == 0 ? 0 : Cells.Average(cell => cell) / 100;
            var parts = new List<string> { $"{Format.Percent(there)} there" };
            var gaps = Cells.Where((cell, index) => cell < 100 && (index == 0 || Cells[index - 1] == 100)).Count();
            if (gaps > 0)
            {
                parts.Add(Format.Count(gaps, "gap", "gaps"));
            }
            if (Connections.Count > 0)
            {
                parts.Add(Format.Count(Connections.Count, "connection", "connections"));
            }
            return $"Map of the file: {string.Join(", ", parts)}";
        }
    }

    /// <summary>Beginnings are visible, and only complete stretches look complete.</summary>
    internal static int ShadeOf(byte percent) => percent switch
    {
        0 => 0,
        >= 100 => Shades,
        _ => 1 + percent * (Shades - 1) / 100,
    };

    internal int CellOf(ulong position) =>
        (int)UInt128.Min((UInt128)position * (uint)Cells.Count / Math.Max(Total, 1), (uint)Math.Max(Cells.Count - 1, 0));

    private ulong EdgeOf(int cell) => (ulong)((UInt128)Total * (uint)cell / (uint)Cells.Count);

    private Grid GridFor(double width)
    {
        var columns = RowLengths.FirstOrDefault(length => PitchFor(length) >= SmallestPitch, 16);
        return new Grid(columns, (Cells.Count + columns - 1) / columns, Math.Max(PitchFor(columns), Space + 1));

        double PitchFor(int columns) => (width - 2 * Margin + Space) / columns;
    }

    private readonly record struct Grid(int Columns, int Rows, double Pitch)
    {
        public Area CellAt(int index) => new(
            Margin + index % Columns * Pitch, Margin + index / Columns * Pitch, Pitch - Space, Pitch - Space);
    }
}
