using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using WinRT;

namespace LibreDownloadManager;

/// <summary>The files of a torrent, to be chosen one by one or by folder.</summary>
public sealed partial class FilesView : UserControl
{
    public FilesView() => InitializeComponent();

    public FilesViewModel? Files
    {
        get;
        set
        {
            field = value;
            Rows.ItemsSource = value?.Rows;
            Bindings.Update();
        }
    }

    private static Thickness PaddingFor(double indent) => new(indent, 0, 4, 0);

    private static string ToggleLabel(bool isExpanded, string name) => $"{(isExpanded ? "Close" : "Open")} {name}";

    private static bool? AllMark(bool areAllChosen, ulong chosenSize) =>
        areAllChosen ? true : chosenSize == 0 ? false : null;

    private void Toggle_Click(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row)
        {
            Files?.Toggle(row);
        }
    }

    /// <summary>The check mark itself follows the model, where a folder can be chosen in part.</summary>
    private void Choice_Click(object sender, RoutedEventArgs e)
    {
        if (RowOf(sender) is { } row)
        {
            Files?.Choose(row, row.IsChosen != true);
        }
    }

    private void All_Click(object sender, RoutedEventArgs e) => Files?.ChooseAll();

    /// <summary>An ItemsRepeater sets no DataContext for templates with x:Bind.</summary>
    [DynamicWindowsRuntimeCast(typeof(FrameworkElement))]
    private static FileRow? RowOf(object sender) => ((FrameworkElement)sender).Tag as FileRow;
}
