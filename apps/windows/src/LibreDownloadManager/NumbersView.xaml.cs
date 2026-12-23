using System.Collections.ObjectModel;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

/// <summary>Figures in a row, each above what it means.</summary>
public sealed partial class NumbersView : UserControl
{
    public NumbersView() => InitializeComponent();

    public ObservableCollection<NumberRow>? Numbers
    {
        get;
        set
        {
            field = value;
            Items.ItemsSource = value;
        }
    }
}
