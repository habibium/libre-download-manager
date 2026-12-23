using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class StatisticsPage : UserControl
{
    private readonly Action freeSpace;

    public StatisticsPage(StatisticsViewModel viewModel, Action freeSpace)
    {
        ViewModel = viewModel;
        this.freeSpace = freeSpace;
        InitializeComponent();
    }

    public StatisticsViewModel ViewModel { get; }

    private void FreeSpace_Click(object sender, RoutedEventArgs e) => freeSpace();
}
