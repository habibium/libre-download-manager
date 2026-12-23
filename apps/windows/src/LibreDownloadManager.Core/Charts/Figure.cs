namespace LibreDownloadManager.Core.Charts;

/// <param name="Ink">Names the series that the value belongs to, if there are several.</param>
public sealed record ReadoutRow(string Value, string Label = "", Ink? Ink = null);

/// <summary>The exact values of one point.</summary>
public sealed record Readout(string Title, IReadOnlyList<ReadoutRow> Rows)
{
    /// <summary>For screen readers.</summary>
    public string Spoken =>
        string.Join(", ", Rows.Select(row => $"{row.Value} {row.Label}".TrimEnd()).Prepend(Title));
}

/// <summary>Data that knows how to draw itself. Knows nothing about XAML, so that it can be tested.</summary>
public abstract record Figure
{
    /// <summary>Between the plot and its labels.</summary>
    protected const double Gap = 8;

    public abstract double Height(double width, IRuler ruler);

    /// <param name="marked">The point whose readout is shown.</param>
    public abstract Picture Draw(double width, IRuler ruler, int? marked);

    /// <summary>How many points have a readout.</summary>
    public abstract int Points { get; }

    public abstract int? PointAt(Area plot, double x, double y);

    /// <summary>Where the readout of a point belongs.</summary>
    public abstract double CenterOf(Area plot, int point);

    /// <summary>How far the page keys go.</summary>
    public virtual int Leap(Area plot) => 10;

    public abstract Readout ReadoutOf(int point);

    /// <summary>The essence, for screen readers.</summary>
    public abstract string Description { get; }

    /// <summary>A plot with values at the right and one line of labels below.</summary>
    protected static Area LabelledPlot(double width, double height, IRuler ruler, double widestLabel) => new(
        0, ruler.LineHeight / 2, Math.Max(width - widestLabel - Gap, 1), height - ruler.LineHeight * 1.5 - Gap / 2);

    protected static double LabelledHeight(double plot, IRuler ruler) => plot + ruler.LineHeight * 1.5 + Gap / 2;
}
