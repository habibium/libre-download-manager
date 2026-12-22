using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Windows.UI.Core;

namespace LibreDownloadManager;

public sealed partial class AddDialog : ContentDialog
{
    private readonly WindowId window;

    public AddDialog(AddViewModel viewModel, WindowId window)
    {
        ViewModel = viewModel;
        this.window = window;
        InitializeComponent();
    }

    public AddViewModel ViewModel { get; }

    private static bool? Checked(bool value) => value;

    private void SetStartPaused(bool? value) => ViewModel.StartPaused = value == true;

    private async void Dialog_Opened(ContentDialog sender, ContentDialogOpenedEventArgs args)
    {
        LinksBox.Focus(FocusState.Programmatic);
        if (ViewModel.Text.Length == 0 && ViewModel.Suggest(await MainWindow.ReadClipboardAsync()))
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

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e)
    {
        if (await Folders.PickAsync(window, ViewModel.Folder) is { } folder)
        {
            ViewModel.PickFolder(folder);
        }
    }
}
