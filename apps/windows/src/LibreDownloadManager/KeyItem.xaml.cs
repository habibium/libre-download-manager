using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using WinRT;

namespace LibreDownloadManager;

/// <summary>Explains a colour or shape of a chart.</summary>
public sealed partial class KeyItem : UserControl
{
    public static readonly DependencyProperty FillProperty = DependencyProperty.Register(
        nameof(Fill), typeof(Brush), typeof(KeyItem), new PropertyMetadata(null));

    public static readonly DependencyProperty OutlineProperty = DependencyProperty.Register(
        nameof(Outline), typeof(Brush), typeof(KeyItem), new PropertyMetadata(null));

    public KeyItem() => InitializeComponent();

    public Brush? Fill
    {
        [DynamicWindowsRuntimeCast(typeof(Brush))]
        get => (Brush?)GetValue(FillProperty);
        set => SetValue(FillProperty, value);
    }

    public Brush? Outline
    {
        [DynamicWindowsRuntimeCast(typeof(Brush))]
        get => (Brush?)GetValue(OutlineProperty);
        set => SetValue(OutlineProperty, value);
    }

    public double FillOpacity { get; set; } = 1;
    public string Text { get; set; } = "";
}
