using System.ComponentModel;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class SettingsPage : UserControl
{
    private readonly IShell shell;

    public SettingsPage(SettingsViewModel viewModel, IShell shell)
    {
        ViewModel = viewModel;
        this.shell = shell;
        InitializeComponent();
        Categories.ItemsSource = viewModel.Categories;
        Logins.ItemsSource = viewModel.Logins;
        Pickers.Fill(QualityBox, viewModel.VideoQualities, viewModel.VideoQualityIndex);
        viewModel.PropertyChanged += Follow;
        Loaded += async (_, _) => await ViewModel.LoadMoreAsync();
    }

    public SettingsViewModel ViewModel { get; }

    private static string ExtensionFolder => SettingsViewModel.ExtensionFolder;

    private static string Version =>
        $"Version {typeof(SettingsPage).Assembly.GetName().Version!.ToString(3)}, licensed under GPL-3.0-or-later";

    private static string EditLabel(string name) => $"Edit {name}";

    private static string RemoveLabel(string name) => $"Remove {name}";

    /// <summary>Scrolls to how downloads get here from the browser.</summary>
    public void ShowBrowserHelp() => Show(BrowserTitle);

    /// <summary>Scrolls to the slow mode and the hours.</summary>
    public void ShowPlans() => Show(PlansTitle);

    public void ShowVideoPrograms() => Show(VideosTitle);

    public void ShowNetwork() => Show(NetworkTitle);

    private void Show(FrameworkElement title)
    {
        if (IsLoaded)
        {
            Scroll();
        }
        else
        {
            Loaded += (_, _) => DispatcherQueue.TryEnqueue(Scroll);
        }

        void Scroll() => title.StartBringIntoView(
            new BringIntoViewOptions { VerticalAlignmentRatio = 0, AnimationDesired = false });
    }

    /// <summary>The settings may have changed elsewhere, and with them the list of qualities.</summary>
    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (string.IsNullOrEmpty(change.PropertyName))
        {
            Pickers.Fill(QualityBox, ViewModel.VideoQualities, ViewModel.VideoQualityIndex);
        }
    }

    private void Quality_SelectionChanged(object sender, SelectionChangedEventArgs e) =>
        ViewModel.VideoQualityIndex = QualityBox.SelectedIndex;

    private async void ChangeFolder_Click(object sender, RoutedEventArgs e) => await ViewModel.PickFolderAsync();

    /// <summary>For the end of the page or the app, when a field does not lose its focus any more.</summary>
    public Task FlushAsync()
    {
        // Before that, the field is empty.
        if (IsLoaded)
        {
            foreach (var box in (ReadOnlySpan<FieldBox>)[RunAfterBox, SubtitlesBox, ProxyBox, ProxyNameBox, BypassBox, ProxiesBox, TrackersBox])
            {
                box.Commit();
            }
            ViewModel.ProxyPassword = ProxyPasswordBox.Password;
        }
        ViewModel.Tools.Close();
        return ViewModel.FlushAsync();
    }

    private async void PickProgram_Click(object sender, RoutedEventArgs e) => await ViewModel.PickProgramAsync();

    private async void AddCategory_Click(object sender, RoutedEventArgs e) => await ViewModel.AddCategoryAsync();

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private async void EditCategory_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is Category category)
        {
            await ViewModel.EditCategoryAsync(category);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void RemoveCategory_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is Category category)
        {
            ViewModel.RemoveCategory(category);
        }
    }

    private async void AddLogin_Click(object sender, RoutedEventArgs e) => await ViewModel.AddLoginAsync();

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private async void RemoveLogin_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is Login login)
        {
            await ViewModel.RemoveLoginAsync(login);
        }
    }

    private void OpenExtensionFolder_Click(object sender, RoutedEventArgs e) => shell.OpenFile(ExtensionFolder);

    private void CopyExtensionFolder_Click(object sender, RoutedEventArgs e) => shell.Copy(ExtensionFolder, "Path copied");
}
