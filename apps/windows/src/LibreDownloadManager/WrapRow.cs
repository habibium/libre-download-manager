using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Foundation;

namespace LibreDownloadManager;

/// <summary>Puts its children next to each other, and on another line where there is no room.</summary>
public sealed partial class WrapRow : Panel
{
    public double Spacing { get; set; } = 8;
    public double LineSpacing { get; set; } = 8;

    protected override Size MeasureOverride(Size availableSize)
    {
        foreach (var child in Children)
        {
            child.Measure(new Size(availableSize.Width, double.PositiveInfinity));
        }
        return Place(availableSize.Width, arrange: false);
    }

    protected override Size ArrangeOverride(Size finalSize)
    {
        Place(finalSize.Width, arrange: true);
        return finalSize;
    }

    private Size Place(double width, bool arrange)
    {
        var (x, y, line, widest) = (0.0, 0.0, 0.0, 0.0);
        foreach (var child in Children)
        {
            var size = child.DesiredSize;
            if (size.Width == 0)
            {
                continue;
            }
            // Layout rounding can take away a fraction of what was asked for.
            if (x > 0 && x + size.Width > width + 0.5)
            {
                (x, y, line) = (0, y + line + LineSpacing, 0);
            }
            if (arrange)
            {
                child.Arrange(new Rect(x, y, size.Width, size.Height));
            }
            widest = Math.Max(widest, x + size.Width);
            x += size.Width + Spacing;
            line = Math.Max(line, size.Height);
        }
        return new Size(widest, y + line);
    }
}
