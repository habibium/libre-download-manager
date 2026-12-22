using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class SettingsPage : UserControl
{
    private readonly IShell shell;
    private readonly WindowId window;

    public SettingsPage(SettingsViewModel viewModel, IShell shell, WindowId window)
    {
        ViewModel = viewModel;
        this.shell = shell;
        this.window = window;
        InitializeComponent();
    }

    public SettingsViewModel ViewModel { get; }

    private static string ExtensionFolder => SettingsViewModel.ExtensionFolder;

    private static string Version =>
        $"Version {typeof(SettingsPage).Assembly.GetName().Version!.ToString(3)}, licensed under GPL-3.0-or-later";

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e)
    {
        if (await Folders.PickAsync(window, ViewModel.DownloadFolder) is { } folder)
        {
            ViewModel.PickFolder(folder);
        }
    }

    private void OpenExtensionFolder_Click(object sender, RoutedEventArgs e) => shell.OpenFolder(ExtensionFolder);

    private void CopyExtensionFolder_Click(object sender, RoutedEventArgs e)
    {
        shell.CopyText(ExtensionFolder);
        shell.ShowMessage("Path copied", isError: false);
    }
}
