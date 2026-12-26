using System.ComponentModel;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace LibreDownloadManager;

/// <summary>Everything that a page leads to, with check marks.</summary>
public sealed partial class PageDialog : ContentDialog
{
    public PageDialog(PageLinksViewModel viewModel)
    {
        ViewModel = viewModel;
        InitializeComponent();
        viewModel.PropertyChanged += Follow;
    }

    public PageLinksViewModel ViewModel { get; }

    private async void Dialog_Opened(ContentDialog sender, ContentDialogOpenedEventArgs args)
    {
        AddressBox.Focus(FocusState.Programmatic);
        if (ViewModel.Suggest(await Dropped.ReadClipboardTextAsync()))
        {
            // Typing replaces the suggestion.
            AddressBox.SelectAll();
        }
    }

    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(PageLinksViewModel.Kinds))
        {
            Pickers.Fill(KindBox, ViewModel.Kinds, ViewModel.KindIndex);
        }
    }

    private void Kind_SelectionChanged(object sender, SelectionChangedEventArgs e) => ViewModel.KindIndex = KindBox.SelectedIndex;

    private void AddressBox_KeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter && ViewModel.CanLook)
        {
            e.Handled = true;
            Look_Click(sender, e);
        }
    }

    private async void Look_Click(object sender, RoutedEventArgs e) => await ViewModel.LookAsync();

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e) => await ViewModel.PickFolderAsync();

    private async void Dialog_PrimaryButtonClick(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        // Stays open until the engine has accepted every link.
        args.Cancel = true;
        if (await ViewModel.SubmitAsync())
        {
            Hide();
        }
    }

    private async void AddAgain_Click(object sender, RoutedEventArgs e)
    {
        if (await ViewModel.AddKnownAsync())
        {
            Hide();
        }
    }
}
