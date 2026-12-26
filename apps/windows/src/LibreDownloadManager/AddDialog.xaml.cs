using LibreDownloadManager.Core;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Windows.UI.Core;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class AddDialog : ContentDialog
{
    private readonly Func<Task<Offer>> pickTorrents;

    public AddDialog(AddViewModel viewModel, Func<Task<Offer>> pickTorrents)
    {
        ViewModel = viewModel;
        this.pickTorrents = pickTorrents;
        InitializeComponent();
        Torrents.ItemsSource = viewModel.Torrents;
    }

    public AddViewModel ViewModel { get; }

    private static bool? Checked(bool value) => value;

    private void SetStartPaused(bool? value) => ViewModel.StartPaused = value == true;

    private void SetStartsLater(bool? value) => ViewModel.StartsLater = value == true;

    private void SetUnpack(bool? value) => ViewModel.Unpack = value == true;

    private async void Dialog_Opened(ContentDialog sender, ContentDialogOpenedEventArgs args)
    {
        LinksBox.Focus(FocusState.Programmatic);
        if (ViewModel.Suggest(await Dropped.ReadClipboardTextAsync()))
        {
            // Typing replaces the suggestion.
            LinksBox.SelectAll();
        }
    }

    private void Dialog_PrimaryButtonClick(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        // Stays open until the engine has accepted every link.
        args.Cancel = true;
        Submit();
    }

    private async void Submit()
    {
        if (!ViewModel.CanSubmit)
        {
            return;
        }
        if (await ViewModel.SubmitAsync())
        {
            Hide();
        }
        else
        {
            LinksBox.Focus(FocusState.Programmatic);
        }
    }

    private async void AddAgain_Click(object sender, RoutedEventArgs e)
    {
        if (await ViewModel.AddKnownAsync())
        {
            Hide();
        }
    }

    /// <summary>Enter submits a single link, but starts a new line once there are several.</summary>
    private void LinksBox_PreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var submits = IsDown(VirtualKey.Control) || (!IsDown(VirtualKey.Shift) && !LinksBox.Text.Contains('\r'));
        if (e.Key == VirtualKey.Enter && submits)
        {
            e.Handled = true;
            Submit();
        }

        static bool IsDown(VirtualKey key) =>
            InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);
    }

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e) => await ViewModel.PickFolderAsync();

    private async void TorrentFile_Click(object sender, RoutedEventArgs e) =>
        await ViewModel.TakeAsync(await pickTorrents());

    private void Content_DragOver(object sender, DragEventArgs e) => Dropped.Welcome(e, ViewModel.CanEdit);

    private async void Content_Drop(object sender, DragEventArgs e)
    {
        var deferral = e.GetDeferral();
        var offer = await Dropped.ReadAsync(e.DataView);
        deferral.Complete();
        await ViewModel.TakeAsync(offer);
    }

    private static string DropLabel(string name) => $"Leave out {name}";

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void Drop_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is TorrentSource torrent)
        {
            ViewModel.Drop(torrent);
        }
    }
}
