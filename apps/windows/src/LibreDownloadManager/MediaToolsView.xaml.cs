using System.ComponentModel;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

/// <summary>What the programs for videos are, and the buttons to get or remove them.</summary>
public sealed partial class MediaToolsView : UserControl
{
    public MediaToolsView() => InitializeComponent();

    /// <summary>In the settings, each program is listed and can be removed.</summary>
    public bool ShowsAll { get; set; }

    public MediaToolsViewModel? ViewModel
    {
        get;
        set
        {
            if (value is null || value == field)
            {
                return;
            }
            field = value;
            Tools.ItemsSource = value.Rows;
            value.PropertyChanged += Follow;
            Bindings.Update();
            ShowAll();
        }
    }

    private static Visibility WhenMissing(bool isKnown, bool isReady) =>
        isKnown && !isReady ? Visibility.Visible : Visibility.Collapsed;

    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(MediaToolsViewModel.CanRemove))
        {
            ShowAll();
        }
    }

    private void ShowAll()
    {
        Tools.Visibility = ShowsAll && ViewModel?.IsKnown == true ? Visibility.Visible : Visibility.Collapsed;
        RemoveButton.Visibility = ShowsAll && ViewModel?.CanRemove == true ? Visibility.Visible : Visibility.Collapsed;
    }

    private async void Install_Click(object sender, RoutedEventArgs e) => await ViewModel!.InstallAsync();

    private async void Remove_Click(object sender, RoutedEventArgs e) => await ViewModel!.RemoveAsync();
}
