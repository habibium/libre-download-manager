namespace LibreDownloadManager.Core.Charts;

/// <summary>An axis that starts at zero and ends at a round number, with two or three equal steps.</summary>
public readonly record struct Scale(ulong Top, ulong Step)
{
    /// <summary>Of an axis without any data.</summary>
    private const ulong EmptyTop = 1_000_000;
    private const ulong LowestTop = 1_000;
    private static readonly double[] Steps = [1, 2, 2.5, 5];

    /// <summary>The lowest one that has room for the value.</summary>
    public static Scale UpTo(ulong highest)
    {
        if (highest == 0)
        {
            return new Scale(EmptyTop, EmptyTop / 2);
        }
        highest = Math.Max(highest, LowestTop);
        for (double unit = 10; ; unit *= 10)
        {
            var best = default(Scale?);
            foreach (var step in Steps)
            {
                var size = (ulong)(step * unit);
                var count = Math.Max((highest + size - 1) / size, 2);
                if (count <= 3 && (best is null || size * count < best.Value.Top))
                {
                    best = new Scale(size * count, size);
                }
            }
            if (best is { } found)
            {
                return found;
            }
        }
    }

    /// <summary>Without the ground line, the lowest first.</summary>
    public IEnumerable<ulong> Lines
    {
        get
        {
            for (var line = Step; line <= Top; line += Step)
            {
                yield return line;
            }
        }
    }

    public double Fraction(ulong value) => Math.Min((double)value / Top, 1);

    /// <summary>"2 MB", because nothing on an axis needs "2.0 MB".</summary>
    public static string Label(ulong value) => Format.Size(value).Replace(".0 ", " ", StringComparison.Ordinal);
}
