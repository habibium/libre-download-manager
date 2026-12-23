using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class SettingsPage : UserControl
{
    private readonly IShell shell;

    public SettingsPage(SettingsViewModel viewModel, IShell shell)
    {
        ViewModel = viewModel;
        this.shell = shell;
        InitializeComponent();
    }

    public SettingsViewModel ViewModel { get; }

    private static string ExtensionFolder => SettingsViewModel.ExtensionFolder;

    private static string Version =>
        $"Version {typeof(SettingsPage).Assembly.GetName().Version!.ToString(3)}, licensed under GPL-3.0-or-later";

    /// <summary>Scrolls to how downloads get here from the browser.</summary>
    public void ShowBrowserHelp() => Loaded += (_, _) => DispatcherQueue.TryEnqueue(() =>
        BrowserTitle.StartBringIntoView(new BringIntoViewOptions { VerticalAlignmentRatio = 0, AnimationDesired = false }));

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e) => await ViewModel.PickFolderAsync();

    /// <summary>For the end of the page or the app, when a field does not lose its focus any more.</summary>
    public Task FlushAsync()
    {
        // Before that, the field is empty.
        if (IsLoaded)
        {
            ViewModel.GithubProxies = ProxiesBox.Text;
        }
        return ViewModel.FlushAsync();
    }

    private void ProxiesBox_LostFocus(object sender, RoutedEventArgs e) => ViewModel.GithubProxies = ProxiesBox.Text;

    private void OpenExtensionFolder_Click(object sender, RoutedEventArgs e) => shell.OpenFile(ExtensionFolder);

    private void CopyExtensionFolder_Click(object sender, RoutedEventArgs e) => shell.Copy(ExtensionFolder, "Path copied");
}
