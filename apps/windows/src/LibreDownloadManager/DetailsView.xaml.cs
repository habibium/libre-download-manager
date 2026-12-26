using System.ComponentModel;
using LibreDownloadManager.Core;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class DetailsView : UserControl
{
    private Action<DownloadCommand> run = _ => { };
    private Action<FrameworkElement> showMenu = _ => { };
    private IReadOnlyList<Remedy> shownRemedies = new List<Remedy>();

    public DetailsView() => InitializeComponent();

    public DetailsViewModel? ViewModel { get; private set; }

    public void Connect(DetailsViewModel viewModel, Action<DownloadCommand> run, Action<FrameworkElement> showMenu)
    {
        this.run = run;
        this.showMenu = showMenu;
        ViewModel = viewModel;
        Sources.ItemsSource = viewModel.Sources;
        Peers.ItemsSource = viewModel.Peers;
        Facts.ItemsSource = viewModel.Facts;
        viewModel.PropertyChanged += Follow;
        Bindings.Update();
        ShowButtons();
    }

    private static Visibility WhenNot(bool condition) => condition ? Visibility.Collapsed : Visibility.Visible;

    private static Visibility WhenText(string text) => WhenNot(text.Length == 0);

    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(DetailsViewModel.Download))
        {
            Scroller.ChangeView(null, 0, null, disableAnimation: true);
        }
        if (change.PropertyName == nameof(DetailsViewModel.Remedies))
        {
            ShowButtons();
        }
    }

    private void ShowButtons()
    {
        var download = ViewModel?.Download;
        OpenButton.Visibility = WhenNot(download?.Allows(DownloadCommand.Open) != true);
        // After a failure, its place is next to the reason.
        MainButton.Visibility = WhenNot(download is null || download.HasFailed);

        var remedies = ViewModel?.Remedies ?? [];
        if (remedies.SequenceEqual(shownRemedies))
        {
            return;
        }
        shownRemedies = remedies;
        Remedies.Children.Clear();
        foreach (var remedy in remedies)
        {
            var content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
            content.Children.Add(new FontIcon { FontSize = 14, Glyph = Glyphs.Of(remedy.Command, isPaused: false) });
            content.Children.Add(new TextBlock { Text = remedy.Label });
            var button = new Button { Content = content };
            Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(button, remedy.Label);
            if (Remedies.Children.Count == 0)
            {
                button.Style = App.StyleOf("AccentButtonStyle");
            }
            button.Click += (_, _) => run(remedy.Command);
            Remedies.Children.Add(button);
        }
    }

    private void Open_Click(object sender, RoutedEventArgs e) => run(DownloadCommand.Open);

    private void Main_Click(object sender, RoutedEventArgs e)
    {
        if (ViewModel?.Download is { } download)
        {
            run(download.MainCommand);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void More_Click(object sender, RoutedEventArgs e) => showMenu((Button)sender);

    private void Peers_Click(object sender, RoutedEventArgs e) => ViewModel?.ToggleAllPeers();

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void Folder_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is FactRow fact)
        {
            ViewModel?.OpenFolder(fact);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void Copy_Click(object sender, RoutedEventArgs e)
    {
        if (((Button)sender).Tag is FactRow fact)
        {
            ViewModel?.Copy(fact);
        }
    }
}
