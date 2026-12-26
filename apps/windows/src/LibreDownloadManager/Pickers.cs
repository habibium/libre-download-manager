using System.Collections.ObjectModel;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public static class Pickers
{
    /// <summary>In this order: a box without items forgets which one is chosen.</summary>
    public static void Fill(ComboBox box, ObservableCollection<string> items, int chosen)
    {
        box.ItemsSource = items;
        box.SelectedIndex = chosen < items.Count ? chosen : -1;
    }
}
