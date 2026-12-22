using System.ComponentModel;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class MainPage : UserControl
{
    private const double ListMargin = 12;

    private Action openSettings = () => { };
    private Action showShortcuts = () => { };

    public MainPage() => InitializeComponent();

    public MainViewModel? ViewModel { get; private set; }

    public void Connect(MainViewModel viewModel, Action openSettings, Action showShortcuts)
    {
        this.openSettings = openSettings;
        this.showShortcuts = showShortcuts;
        ViewModel = viewModel;
        List.ItemsSource = viewModel.Visible;
        viewModel.RevealFirst += () => List.ScrollIntoView(viewModel.Visible.FirstOrDefault());
        viewModel.PropertyChanged += (_, change) =>
        {
            if (change.PropertyName == nameof(MainViewModel.Filter))
            {
                FilterBar.SelectedItem = FilterBar.Items[(int)viewModel.Filter];
            }
        };
        Bindings.Update();
    }

    public void FocusSearch() => SearchBox.Focus(FocusState.Keyboard);

    public void FocusContent()
    {
        if (!List.Focus(FocusState.Programmatic))
        {
            Focus(FocusState.Programmatic);
        }
    }

    public static Style SummaryStyle(bool hasFailed) =>
        App.StyleOf(hasFailed ? "FailedSummaryStyle" : "SummaryStyle");

    // What the area below the toolbar shows

    private static bool HasSettings(Settings? settings) => settings is not null;

    private static bool IsStarting(MainContent content) => content == MainContent.Starting;

    private static Visibility WhenList(MainContent content) => When(content == MainContent.List);

    private static Visibility WhenStatus(MainContent content) =>
        When(content is MainContent.Failed or MainContent.Empty or MainContent.NoMatch);

    private static Visibility WhenAction(MainContent content) =>
        When(content is MainContent.Failed or MainContent.Empty);

    private static Visibility When(bool condition) => condition ? Visibility.Visible : Visibility.Collapsed;

    private static string StatusGlyph(MainContent content, string noMatchText) => content switch
    {
        MainContent.Failed => Glyphs.Error,
        MainContent.NoMatch when noMatchText.Length > 0 => Glyphs.Search,
        _ => Glyphs.Download,
    };

    private static string StatusTitle(MainContent content, string lost, string noMatch) => content switch
    {
        MainContent.Failed => lost,
        MainContent.NoMatch => noMatch,
        _ => "No downloads",
    };

    private static string StatusText(MainContent content, string lost, string noMatch) => content switch
    {
        MainContent.Failed => lost,
        MainContent.NoMatch => noMatch,
        _ => "Paste a link or drop it here",
    };

    private static string StatusAction(MainContent content, string lost) =>
        content == MainContent.Failed ? lost : "Add download";

    private void StatusAction_Click(object sender, RoutedEventArgs e)
    {
        if (ViewModel!.Content == MainContent.Failed)
        {
            ViewModel.RetryNow();
        }
        else
        {
            Add_Click(sender, e);
        }
    }

    // Toolbar

    private async void Add_Click(object sender, RoutedEventArgs e) => await ViewModel!.OpenAddDialogAsync([]);

    private async void PauseAll_Click(object sender, RoutedEventArgs e) => await ViewModel!.PauseAllAsync();

    private async void ResumeAll_Click(object sender, RoutedEventArgs e) => await ViewModel!.ResumeAllAsync();

    private async void ClearFinished_Click(object sender, RoutedEventArgs e) => await ViewModel!.ClearFinishedAsync();

    private async void QuitAndStop_Click(object sender, RoutedEventArgs e) => await ViewModel!.QuitAndStopAsync();

    private void Settings_Click(object sender, RoutedEventArgs e) => openSettings();

    private void Shortcuts_Click(object sender, RoutedEventArgs e) => showShortcuts();

    private void Reconnect_Click(object sender, RoutedEventArgs e) => ViewModel!.RetryNow();

    private void FilterBar_SelectionChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (ViewModel is not null && sender.SelectedItem is { } item)
        {
            ViewModel.Filter = (Filter)sender.Items.IndexOf(item);
        }
    }

    // List

    /// <summary>Keeps rows readable in a wide window, while all of it scrolls the list.</summary>
    private void List_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        var width = (double)Application.Current.Resources["ContentMaxWidth"];
        var side = Math.Max(ListMargin, (e.NewSize.Width - width) / 2 + ListMargin);
        List.Padding = new Thickness(side, 0, side, ListMargin);
    }

    /// <summary>Screen readers read the name and state of a row, not the parts it is made of.</summary>
    private void List_ContainerContentChanging(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        var container = args.ItemContainer;
        if (container.Tag is RowDescription old)
        {
            old.Dispose();
            container.Tag = null;
        }
        if (!args.InRecycleQueue && args.Item is DownloadViewModel download)
        {
            container.Tag = new RowDescription(container, download);
        }
    }

    /// <summary>Only a name that does not fit needs a tooltip.</summary>
    [DynamicWindowsRuntimeCast(typeof(ToolTip))]
    private void Name_IsTextTrimmedChanged(TextBlock sender, IsTextTrimmedChangedEventArgs args) =>
        ((ToolTip)ToolTipService.GetToolTip(sender)).IsEnabled = sender.IsTextTrimmed;

    private void List_DoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (!IsInButton(e.OriginalSource) && DownloadAt(e.OriginalSource) is { } download)
        {
            Run(download, download.DefaultCommand);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(ListViewItem))]
    private void List_KeyDown(object sender, KeyRoutedEventArgs e)
    {
        // A button inside the row handles its own keys.
        if (e.OriginalSource is not ListViewItem || DownloadAt(e.OriginalSource) is not { } download)
        {
            return;
        }
        switch (e.Key)
        {
            case VirtualKey.Enter:
                Run(download, download.DefaultCommand);
                break;
            case VirtualKey.Delete:
                Run(download, DownloadCommand.Remove);
                break;
            default:
                return;
        }
        e.Handled = true;
    }

    /// <summary>A right click, a long press, the menu key or Shift+F10.</summary>
    private void List_ContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (RowAt(args.OriginalSource) is not { } container
            || List.ItemFromContainer(container) is not DownloadViewModel download)
        {
            return;
        }
        List.SelectedItem = download;
        var options = new FlyoutShowOptions();
        if (args.TryGetPosition(container, out var position))
        {
            options.Position = position;
        }
        MenuFor(download).ShowAt(container, options);
        args.Handled = true;
    }

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void MoreButton_Click(object sender, RoutedEventArgs e)
    {
        if (DownloadAt(sender) is { } download)
        {
            var options = new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight };
            MenuFor(download).ShowAt((Button)sender, options);
        }
    }

    private void MainButton_Click(object sender, RoutedEventArgs e)
    {
        if (DownloadAt(sender) is { } download)
        {
            Run(download, download.MainCommand);
        }
    }

    private MenuFlyout MenuFor(DownloadViewModel download)
    {
        var menu = new MenuFlyout();
        var items = new List<(MenuFlyoutItem Item, DownloadCommand Command)>();
        foreach (var group in download.Menu)
        {
            if (menu.Items.Count > 0)
            {
                menu.Items.Add(new MenuFlyoutSeparator());
            }
            foreach (var (command, label) in group)
            {
                var item = new MenuFlyoutItem
                {
                    Text = label,
                    Icon = new FontIcon { Glyph = Glyphs.Of(command, download.IsPaused) },
                    KeyboardAcceleratorTextOverride = command == DownloadCommand.Remove ? "Del" : "",
                };
                item.Click += (_, _) => Run(download, command);
                menu.Items.Add(item);
                items.Add((item, command));
            }
        }
        // An open menu must not offer what is no longer possible.
        download.PropertyChanged += Follow;
        menu.Closed += (_, _) => download.PropertyChanged -= Follow;
        return menu;

        void Follow(object? sender, PropertyChangedEventArgs change)
        {
            if (change.PropertyName == nameof(DownloadViewModel.MainCommand))
            {
                foreach (var (item, command) in items)
                {
                    item.IsEnabled = download.Allows(command);
                }
            }
        }
    }

    private async void Run(DownloadViewModel download, DownloadCommand command) =>
        await ViewModel!.RunAsync(download, command);

    private DownloadViewModel? DownloadAt(object element) =>
        RowAt(element) is { } row ? List.ItemFromContainer(row) as DownloadViewModel : null;

    [DynamicWindowsRuntimeCast(typeof(ListViewItem))]
    private static ListViewItem? RowAt(object element) =>
        Ancestors(element).Select(ancestor => ancestor as ListViewItem).FirstOrDefault(row => row is not null);

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private static bool IsInButton(object element) => Ancestors(element).Any(ancestor => ancestor is Button);

    /// <summary>The element itself comes first.</summary>
    [DynamicWindowsRuntimeCast(typeof(DependencyObject))]
    private static IEnumerable<DependencyObject> Ancestors(object element)
    {
        for (var current = element as DependencyObject; current is not null; current = VisualTreeHelper.GetParent(current))
        {
            yield return current;
        }
    }

    private sealed partial class RowDescription : IDisposable
    {
        private readonly SelectorItem container;
        private readonly DownloadViewModel download;

        public RowDescription(SelectorItem container, DownloadViewModel download)
        {
            this.container = container;
            this.download = download;
            download.PropertyChanged += Follow;
            Describe();
        }

        public void Dispose() => download.PropertyChanged -= Follow;

        private void Follow(object? sender, PropertyChangedEventArgs change)
        {
            if (change.PropertyName is nameof(DownloadViewModel.Filename) or nameof(DownloadViewModel.Status))
            {
                Describe();
            }
        }

        private void Describe()
        {
            AutomationProperties.SetName(container, download.Filename);
            AutomationProperties.SetItemStatus(container, download.Status);
        }
    }
}
