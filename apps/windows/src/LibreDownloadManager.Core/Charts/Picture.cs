using System.Globalization;
using System.Text;

namespace LibreDownloadManager.Core.Charts;

public readonly record struct Area(double X, double Y, double Width, double Height)
{
    public double Right => X + Width;
    public double Bottom => Y + Height;
}

/// <summary>What a colour means. The view knows the colours of the current theme.</summary>
public enum Ink
{
    Received,
    Sent,
    Grid,
    /// <summary>The neutral ground of the map.</summary>
    Track,
    Dim,
    Strong,
}

public enum LayerStyle
{
    Fill,
    Line,
    Dashes,
}

/// <param name="Data">In the path syntax that XAML and SVG share.</param>
public readonly record struct Layer(LayerStyle Style, Ink Ink, string Data, double Thickness = 0, double Opacity = 1);

public readonly record struct Label(string Text, double X, double Y);

/// <summary>A chart as shapes and texts in the order in which they are drawn.</summary>
public sealed record Picture(IReadOnlyList<Layer> Layers, IReadOnlyList<Label> Labels, Area Plot);

public interface IRuler
{
    /// <summary>Of a line of small text.</summary>
    double LineHeight { get; }

    double WidthOf(string text);
}

/// <summary>Writes shapes in the path syntax. Two decimals are finer than any screen.</summary>
internal sealed class PathData
{
    private readonly StringBuilder data = new();

    public PathData Move(double x, double y) => Add($"M{x:0.##},{y:0.##}");

    public PathData Line(double x, double y) => Add($"L{x:0.##},{y:0.##}");

    public PathData Close() => Add($"Z");

    public PathData Block(Area area, double radius, bool isRoundOnTopOnly = false)
    {
        radius = Math.Min(radius, Math.Min(area.Width, area.Height) / 2);
        var bottom = isRoundOnTopOnly ? 0 : radius;
        return Add($"M{area.X:0.##},{area.Bottom - bottom:0.##}V{area.Y + radius:0.##}")
            .Corner(radius, area.X + radius, area.Y).Add($"H{area.Right - radius:0.##}")
            .Corner(radius, area.Right, area.Y + radius).Add($"V{area.Bottom - bottom:0.##}")
            .Corner(bottom, area.Right - bottom, area.Bottom).Add($"H{area.X + bottom:0.##}")
            .Corner(bottom, area.X, area.Bottom - bottom).Close();
    }

    public PathData Dot(double x, double y, double radius) =>
        Add($"M{x - radius:0.##},{y:0.##}A{radius:0.##},{radius:0.##},0,1,1,{x + radius:0.##},{y:0.##}")
            .Add($"A{radius:0.##},{radius:0.##},0,1,1,{x - radius:0.##},{y:0.##}Z");

    public override string ToString() => data.ToString();

    private PathData Corner(double radius, double x, double y) =>
        radius > 0 ? Add($"A{radius:0.##},{radius:0.##},0,0,1,{x:0.##},{y:0.##}") : this;

    private PathData Add(FormattableString shape)
    {
        data.Append(shape.ToString(CultureInfo.InvariantCulture));
        return this;
    }
}
