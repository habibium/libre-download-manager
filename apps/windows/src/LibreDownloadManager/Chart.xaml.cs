using LibreDownloadManager.Core.Charts;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using Windows.System;
using WinRT;
using Path = Microsoft.UI.Xaml.Shapes.Path;

namespace LibreDownloadManager;

/// <summary>
/// Shows any figure: its shapes as vectors, which stay sharp at every scale, and exact values at the
/// pointer or, with the arrow keys, one by one.
/// </summary>
public sealed partial class Chart : UserControl, IRuler
{
    private readonly List<(Path Path, Layer Shown)> layers = [];
    private readonly List<TextBlock> labels = [];
    private readonly TextBlock ruler = new() { Style = App.StyleOf("SecondaryTextStyle") };
    private readonly Dictionary<string, double> widths = [];
    private Area plot;
    private Point? pointer;
    /// <summary>With the keyboard.</summary>
    private int? chosen;
    private int? marked;

    public Chart() => InitializeComponent();

    public Figure? Figure
    {
        get;
        set
        {
            field = value;
            IsTabStop = value is { Points: > 0 };
            Draw();
        }
    }

    double IRuler.LineHeight
    {
        get
        {
            Measure("0");
            return ruler.DesiredSize.Height;
        }
    }

    double IRuler.WidthOf(string text) => Measure(text);

    protected override AutomationPeer OnCreateAutomationPeer() => new ChartPeer(this);

    private double Measure(string text)
    {
        if (!widths.TryGetValue(text, out var width))
        {
            // Texts with a time in them come and go.
            if (widths.Count > 200)
            {
                widths.Clear();
            }
            ruler.Text = text;
            ruler.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            widths[text] = width = ruler.DesiredSize.Width;
        }
        return width;
    }

    private void Draw()
    {
        var width = ActualWidth;
        if (Figure is not { } figure || width <= 0)
        {
            return;
        }
        // The point under a resting pointer changes when the time goes on.
        var point = (pointer is { } at ? figure.PointAt(plot, at.X, at.Y) : null) ?? chosen;
        marked = point < figure.Points ? point : null;
        var picture = figure.Draw(width, this, marked);
        plot = picture.Plot;
        Surface.Height = figure.Height(width, this);
        for (var index = 0; index < Math.Max(picture.Layers.Count, layers.Count); index++)
        {
            Show(index, index < picture.Layers.Count ? picture.Layers[index] : default);
        }
        for (var index = 0; index < Math.Max(picture.Labels.Count, labels.Count); index++)
        {
            Show(index, index < picture.Labels.Count ? picture.Labels[index] : default);
        }
        ShowValues(figure);
    }

    /// <summary>Only what has changed reaches the elements, because every change costs a layout.</summary>
    private void Show(int index, Layer layer)
    {
        if (index == layers.Count)
        {
            var added = new Path { StrokeLineJoin = PenLineJoin.Round, IsHitTestVisible = false };
            layers.Add((added, default));
            Surface.Children.Add(added);
        }
        var (path, shown) = layers[index];
        if (layer == shown)
        {
            return;
        }
        layers[index] = (path, layer);
        if (string.IsNullOrEmpty(layer.Data))
        {
            path.Data = null;
            return;
        }
        if ((layer.Ink, layer.Style) != (shown.Ink, shown.Style) || shown.Data is null)
        {
            path.Style = App.StyleOf($"{layer.Ink}{(layer.Style == LayerStyle.Fill ? "Fill" : "Line")}Style");
            // In units of the thickness.
            path.StrokeDashArray = layer.Style == LayerStyle.Dashes ? [4, 2.7] : null;
        }
        path.StrokeThickness = layer.Thickness;
        path.Opacity = layer.Opacity;
        if (layer.Data != shown.Data || path.Data is null)
        {
            path.Data = Parse(layer.Data);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(Geometry))]
    private static Geometry Parse(string data) => (Geometry)XamlBindingHelper.ConvertValue(typeof(Geometry), data);

    private void Show(int index, Label label)
    {
        if (index == labels.Count)
        {
            var added = new TextBlock { Style = App.StyleOf("SecondaryTextStyle"), IsHitTestVisible = false };
            // The name of the chart says what matters.
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetAccessibilityView(added, AccessibilityView.Raw);
            labels.Add(added);
            Surface.Children.Add(added);
        }
        var text = labels[index];
        if (text.Text != (label.Text ?? ""))
        {
            text.Text = label.Text ?? "";
        }
        Canvas.SetLeft(text, label.X);
        Canvas.SetTop(text, label.Y);
    }

    private void ShowValues(Figure figure)
    {
        Bubble.Visibility = marked is null ? Visibility.Collapsed : Visibility.Visible;
        if (marked is not { } point)
        {
            return;
        }
        var readout = figure.ReadoutOf(point);
        Values.Children.Clear();
        Values.Children.Add(new TextBlock { Text = readout.Title, Style = App.StyleOf("SecondaryTextStyle") });
        foreach (var row in readout.Rows)
        {
            var text = new TextBlock { Style = App.StyleOf("CaptionTextBlockStyle") };
            text.Inlines.Add(new Run { Text = row.Value, FontWeight = FontWeights.SemiBold });
            if (row.Label.Length > 0)
            {
                text.Inlines.Add(new Run { Text = $"  {row.Label}" });
            }
            Values.Children.Add(text);
        }
        Bubble.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        var size = Bubble.DesiredSize;
        var center = figure.CenterOf(plot, point);
        // Beside the point, so that the pointer and the bubble do not cover it.
        var right = center + 12;
        var left = right + size.Width <= ActualWidth ? right : Math.Max(center - 12 - size.Width, 0);
        Canvas.SetLeft(Bubble, left);
        Canvas.SetTop(Bubble, Math.Min(plot.Y, Math.Max(Surface.Height - size.Height, 0)));
    }

    private void Chart_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        if (e.NewSize.Width != e.PreviousSize.Width)
        {
            widths.Clear();
            Draw();
        }
    }

    private void Chart_PointerMoved(object sender, PointerRoutedEventArgs e)
    {
        pointer = e.GetCurrentPoint(Surface).Position;
        var point = Figure?.Points > 0 ? Figure.PointAt(plot, pointer.Value.X, pointer.Value.Y) : null;
        if ((point ?? chosen) != marked)
        {
            Draw();
        }
    }

    private void Chart_PointerExited(object sender, PointerRoutedEventArgs e)
    {
        pointer = null;
        Draw();
    }

    private void Chart_LostFocus(object sender, RoutedEventArgs e)
    {
        chosen = null;
        Draw();
    }

    private void Chart_KeyDown(object sender, KeyRoutedEventArgs e)
    {
        // With Alt, the arrows belong to the window.
        if (Figure is not { Points: > 0 } figure || e.KeyStatus.IsMenuKeyDown)
        {
            return;
        }
        var last = figure.Points - 1;
        var forward = FlowDirection == FlowDirection.RightToLeft ? VirtualKey.Left : VirtualKey.Right;
        var from = chosen ?? last;
        (bool IsOurs, int? Point) step = e.Key switch
        {
            VirtualKey.Escape when chosen is not null => (true, null),
            VirtualKey.Home => (true, 0),
            VirtualKey.End => (true, last),
            VirtualKey.Left or VirtualKey.Right when chosen is null => (true, last),
            VirtualKey.Left or VirtualKey.Right => (true, from + (e.Key == forward ? 1 : -1)),
            VirtualKey.PageUp => (true, from - figure.Leap(plot)),
            VirtualKey.PageDown => (true, from + figure.Leap(plot)),
            _ => (false, null),
        };
        if (!step.IsOurs)
        {
            return;
        }
        e.Handled = true;
        chosen = step.Point is { } point ? Math.Clamp(point, 0, last) : null;
        pointer = null;
        Draw();
        if (chosen is { } spoken)
        {
            FrameworkElementAutomationPeer.FromElement(this)?.RaiseNotificationEvent(
                AutomationNotificationKind.Other, AutomationNotificationProcessing.MostRecent,
                figure.ReadoutOf(spoken).Spoken, "ChartValue");
        }
    }

    /// <summary>Reads the essence of the chart to those who cannot see it.</summary>
    private sealed partial class ChartPeer(Chart owner) : FrameworkElementAutomationPeer(owner)
    {
        protected override string GetNameCore() => owner.Figure?.Description ?? "";
        protected override string GetClassNameCore() => nameof(Chart);
        protected override AutomationControlType GetAutomationControlTypeCore() => AutomationControlType.Image;
    }
}
