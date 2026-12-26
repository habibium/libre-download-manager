using System.ComponentModel;
using LibreDownloadManager.Core;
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

/// <summary>What the page asks of the window around it.</summary>
public interface IDownloadsHost
{
    void AddTorrentFiles();
    void ShowStatistics();
    void ShowBrowserHelp();
    void ShowPlanSettings();
    void ShowShortcuts();
    /// <summary>The way back from the details has appeared or gone.</summary>
    void DetailsChanged();
}

/// <summary>
/// The list, and next to it the details of the chosen download. Without room for both, the details
/// take the place of the list.
/// </summary>
public sealed partial class DownloadsPage : UserControl
{
    private const double ListMargin = 12;
    private const double RoomForBoth = 860;
    /// <summary>With less, the search gets a line of its own.</summary>
    private const double RoomForSearch = 560;

    private const VirtualKey Plus = (VirtualKey)0xBB;
    private const VirtualKey Minus = (VirtualKey)0xBD;

    private IDownloadsHost? host;
    private AppMemory? memory;
    private bool hasRoom;
    private bool hasDownloads;

    public DownloadsPage() => InitializeComponent();

    public MainViewModel? ViewModel { get; private set; }

    /// <summary>The details cover the list, and there is a way back.</summary>
    public bool IsInDetails { get; private set; }

    public void Connect(MainViewModel viewModel, IDownloadsHost host, AppMemory memory)
    {
        this.host = host;
        this.memory = memory;
        ViewModel = viewModel;
        List.ItemsSource = viewModel.List.Visible;
        viewModel.Reveal += Reveal;
        viewModel.List.PropertyChanged += (_, change) =>
        {
            if (change.PropertyName == nameof(DownloadList.Filter))
            {
                FilterBar.SelectedItem = FilterBar.Items[(int)viewModel.List.Filter];
            }
        };
        viewModel.List.Changed += FollowList;
        viewModel.Plans.PropertyChanged += (_, _) => ShowPlans();
        Details.Connect(viewModel.Details, command => Run(Chosen, command), ShowMenu);
        ShowDetails.IsChecked = !memory.Memories.HidesDetails;
        Bindings.Update();
        ShowPlans();
    }

    public void FocusSearch() => SearchBox.Focus(FocusState.Keyboard);

    public void FocusContent()
    {
        if (IsInDetails || !List.Focus(FocusState.Programmatic))
        {
            App.FocusInside(this);
        }
    }

    public void LeaveDetails()
    {
        IsInDetails = false;
        Arrange();
        FocusContent();
    }

    /// <summary>Shows or hides the details next to the list, or opens them where there is no room.</summary>
    public void ToggleDetails()
    {
        if (hasRoom)
        {
            memory!.Change(memories => memories with { HidesDetails = !memories.HidesDetails });
        }
        else
        {
            IsInDetails = !IsInDetails && Chosen.Count > 0;
        }
        Arrange();
        if (IsInDetails)
        {
            FocusContent();
        }
    }

    private IReadOnlyList<DownloadViewModel> Chosen => ViewModel?.Chosen ?? [];

    // Layout

    private void Page_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        hasRoom = e.NewSize.Width >= RoomForBoth;
        Arrange();
    }

    private void ListSide_SizeChanged(object sender, SizeChangedEventArgs e)
    {
        var isNarrow = e.NewSize.Width < RoomForSearch;
        Grid.SetRow(SearchBox, isNarrow ? 1 : 0);
        Grid.SetColumn(SearchBox, isNarrow ? 0 : 3);
        Grid.SetColumnSpan(SearchBox, isNarrow ? 4 : 1);
        // The symbol says the same.
        CategoryText.Visibility = WhenNot(isNarrow);
    }

    private void Arrange()
    {
        // Next to an empty list, they would only take its room.
        var isBeside = hasRoom && hasDownloads && memory?.Memories.HidesDetails == false;
        if (hasRoom)
        {
            IsInDetails = false;
        }
        var isShown = isBeside || IsInDetails;
        ListSide.Visibility = WhenNot(IsInDetails);
        DetailsSide.Visibility = WhenNot(!isShown);
        DetailsSide.BorderThickness = new Thickness(isBeside ? 1 : 0, 0, 0, 0);
        ListColumn.Width = IsInDetails ? new GridLength(0) : new GridLength(1, GridUnitType.Star);
        DetailsColumn.Width = IsInDetails ? new GridLength(1, GridUnitType.Star)
            : new GridLength(isBeside ? Math.Clamp(ActualWidth * 0.46, 400, 720) : 0);
        ShowDetails.IsChecked = memory?.Memories.HidesDetails == false;
        if (ViewModel is not null)
        {
            ViewModel.Details.IsOpen = isShown;
        }
        ChooseSomething();
        host?.DetailsChanged();
    }

    private void FollowList()
    {
        if (ViewModel!.HasDownloads != hasDownloads)
        {
            hasDownloads = !hasDownloads;
            Arrange();
        }
        else
        {
            ChooseSomething();
        }
    }

    /// <summary>Details next to the list are always about something.</summary>
    private void ChooseSomething()
    {
        if (hasRoom && DetailsSide.Visibility == Visibility.Visible && List.SelectedItem is null
            && ViewModel?.List.Visible is [var first, ..])
        {
            List.SelectedItem = first;
        }
        if (IsInDetails && Chosen.Count == 0)
        {
            LeaveDetails();
        }
    }

    public static Style ProgressStyle(bool isActive) =>
        App.StyleOf(isActive ? "RunningProgressStyle" : "IdleProgressStyle");

    public static Style SummaryStyle(bool showsFailure) =>
        App.StyleOf(showsFailure ? "FailedSummaryStyle" : "SummaryStyle");

    private static string CategoryGlyph(string? id) => id is null ? Glyphs.AllTypes : Glyphs.OfCategory(id);

    private static string CategorySpoken(string label) => $"Type of files: {label}";

    private static string SlowAction(bool isByHand) => isByHand ? "Turn off" : "Change hours";

    private static Visibility When(bool condition) => condition ? Visibility.Visible : Visibility.Collapsed;

    private static Visibility WhenNot(bool condition) => When(!condition);

    private static bool IsStarting(MainContent content) => content == MainContent.Starting;

    private static Visibility WhenList(MainContent content) => When(content == MainContent.List);

    private static Visibility WhenStatus(MainContent content) =>
        When(content is MainContent.Failed or MainContent.Empty or MainContent.NoMatch);

    private static Visibility WhenAction(MainContent content) =>
        When(content is MainContent.Failed or MainContent.Empty);

    private static Visibility WhenBrowserHint(MainContent content, bool isWanted) =>
        When(content == MainContent.Empty && isWanted);

    private static string StatusGlyph(MainContent content) => content switch
    {
        MainContent.Failed => Glyphs.Error,
        MainContent.NoMatch => Glyphs.Search,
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
        _ => "Copy a link and press Ctrl+V here, or drop links and torrent files onto the window.",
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

    private async void Add_Click(object sender, RoutedEventArgs e) =>
        await ViewModel!.OpenAddDialogAsync(Offer.Nothing);

    private void AddTorrent_Click(object sender, RoutedEventArgs e) => host?.AddTorrentFiles();

    private async void PageLinks_Click(object sender, RoutedEventArgs e) => await ViewModel!.OpenPageLinksAsync();

    private async void PauseAll_Click(object sender, RoutedEventArgs e) => await ViewModel!.PauseAllAsync();

    private async void ResumeAll_Click(object sender, RoutedEventArgs e) => await ViewModel!.ResumeAllAsync();

    private void ClearFinished_Click(object sender, RoutedEventArgs e) => ViewModel!.ClearFinished();

    private async void QuitAndStop_Click(object sender, RoutedEventArgs e) => await ViewModel!.QuitAndStopAsync();

    private void ShowDetails_Click(object sender, RoutedEventArgs e) => ToggleDetails();

    private void Shortcuts_Click(object sender, RoutedEventArgs e) => host?.ShowShortcuts();

    private void Reconnect_Click(object sender, RoutedEventArgs e) => ViewModel!.RetryNow();

    private void FreeSpace_Click(object sender, RoutedEventArgs e) => ViewModel!.FreeSpace();

    private void Total_Click(object sender, RoutedEventArgs e) => host?.ShowStatistics();

    private void Browser_Click(object sender, RoutedEventArgs e) => host?.ShowBrowserHelp();

    private void BrowserHint_Closed(InfoBar sender, InfoBarClosedEventArgs args)
    {
        if (args.Reason == InfoBarCloseReason.CloseButton)
        {
            ViewModel!.ForgetBrowserHint();
        }
    }

    // Plans and the clipboard

    private void ShowPlans()
    {
        var plans = ViewModel!.Plans;
        SlowMode.IsChecked = plans.IsSlowByHand;
        WhenDoneNothing.IsChecked = plans.WhenDone == WhenDone.Nothing;
        WhenDoneSleep.IsChecked = plans.WhenDone == WhenDone.Sleep;
        WhenDoneShutDown.IsChecked = plans.WhenDone == WhenDone.ShutDown;
    }

    private async void SlowMode_Click(object sender, RoutedEventArgs e) =>
        await ViewModel!.Plans.SetSlowAsync(SlowMode.IsChecked == true);

    private async void EndSlowMode_Click(object sender, RoutedEventArgs e)
    {
        if (ViewModel!.Plans.IsSlowByHand)
        {
            await ViewModel.Plans.SetSlowAsync(false);
        }
        else
        {
            host?.ShowPlanSettings();
        }
    }

    private void PlanSettings_Click(object sender, RoutedEventArgs e) => host?.ShowPlanSettings();

    [DynamicWindowsRuntimeCast(typeof(FrameworkElement))]
    private async void WhenDone_Click(object sender, RoutedEventArgs e) =>
        await ViewModel!.Plans.SetWhenDoneAsync(((FrameworkElement)sender).Tag switch
        {
            "Sleep" => WhenDone.Sleep,
            "ShutDown" => WhenDone.ShutDown,
            _ => WhenDone.Nothing,
        });

    private async void CancelCountdown_Click(object sender, RoutedEventArgs e) =>
        await ViewModel!.Plans.SetWhenDoneAsync(WhenDone.Nothing);

    private async void AddFromClipboard_Click(object sender, RoutedEventArgs e)
    {
        if (ViewModel!.TakeClipboardOffer() is { } offer)
        {
            await ViewModel.OpenAddDialogAsync(offer);
        }
    }

    private void ClipboardOffer_Closed(InfoBar sender, InfoBarClosedEventArgs args)
    {
        if (args.Reason == InfoBarCloseReason.CloseButton)
        {
            ViewModel!.TakeClipboardOffer();
        }
    }

    // Filters

    private void CategoryMenu_Opening(object sender, object e)
    {
        var list = ViewModel!.List;
        CategoryMenu.Items.Clear();
        CategoryMenu.Items.Add(CategoryItem(null, "All types", Glyphs.AllTypes));
        foreach (var tab in list.Categories)
        {
            CategoryMenu.Items.Add(CategoryItem(tab.Id, $"{tab.Name} {tab.Count}", Glyphs.OfCategory(tab.Id)));
        }

        RadioMenuFlyoutItem CategoryItem(string? id, string label, string glyph)
        {
            var item = new RadioMenuFlyoutItem
            {
                Text = label,
                Icon = new FontIcon { Glyph = glyph },
                GroupName = "Categories",
                IsChecked = list.Category == id,
            };
            item.Click += (_, _) => list.Category = id;
            return item;
        }
    }

    private void FilterBar_SelectionChanged(SelectorBar sender, SelectorBarSelectionChangedEventArgs args)
    {
        if (ViewModel is not null && sender.SelectedItem is { } item)
        {
            ViewModel.List.Filter = (Filter)sender.Items.IndexOf(item);
        }
    }

    // Several downloads

    private void SelectSeveral_Click(object sender, RoutedEventArgs e) =>
        List.SelectionMode = SelectSeveral.IsChecked == true ? ListViewSelectionMode.Multiple : ListViewSelectionMode.Extended;

    private void EndSelection_Click(object sender, RoutedEventArgs e) => EndSelection();

    public bool IsSelecting => SelectSeveral.IsChecked == true || Chosen.Count > 1;

    /// <summary>Keeps the one whose details are shown.</summary>
    public void EndSelection()
    {
        var kept = Chosen.Count > 0 ? Chosen[0] : null;
        SelectSeveral.IsChecked = false;
        List.SelectionMode = ListViewSelectionMode.Extended;
        List.SelectedItem = kept;
    }

    private void PauseChosen_Click(object sender, RoutedEventArgs e) => Run(Chosen, DownloadCommand.Pause);

    private void ResumeChosen_Click(object sender, RoutedEventArgs e) => Run(Chosen, DownloadCommand.Resume);

    private void RemoveChosen_Click(object sender, RoutedEventArgs e) => Run(Chosen, DownloadCommand.Remove);

    private void PriorityMenu_Opening(object sender, object e)
    {
        PriorityMenu.Items.Clear();
        foreach (var entry in DownloadMenu.For(Chosen).SelectMany(group => group.Entries).Where(entry => entry.Priority is not null))
        {
            PriorityMenu.Items.Add(PriorityItem(entry, Chosen));
        }
    }

    private void List_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        var latest = e.AddedItems.OfType<DownloadViewModel>().LastOrDefault();
        var chosen = List.SelectedItems.OfType<DownloadViewModel>().ToList();
        // The details show the one that was clicked last.
        ViewModel!.Chosen = latest is null ? chosen : [latest, .. chosen.Where(download => download != latest)];
    }

    // List

    private void Reveal(DownloadViewModel download)
    {
        IsInDetails = false;
        Arrange();
        List.SelectedItem = download;
        List.ScrollIntoView(download);
    }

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

    /// <summary>Without room for the details next to the list, a click leads there.</summary>
    private void List_Tapped(object sender, TappedRoutedEventArgs e)
    {
        var isPlainClick = List.SelectionMode == ListViewSelectionMode.Extended && Chosen.Count == 1;
        if (!hasRoom && isPlainClick && !IsInButton(e.OriginalSource) && DownloadAt(e.OriginalSource) is not null)
        {
            ToggleDetails();
        }
    }

    private void List_DoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (!IsInButton(e.OriginalSource) && DownloadAt(e.OriginalSource) is { } download)
        {
            Run(Only(download), download.DefaultCommand);
        }
    }

    /// <summary>Before the list itself, which takes Enter for choosing a row.</summary>
    [DynamicWindowsRuntimeCast(typeof(ListViewItem))]
    private async void List_PreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        // A button inside the row handles its own keys.
        if (e.OriginalSource is not ListViewItem || DownloadAt(e.OriginalSource) is not { } download)
        {
            return;
        }
        var downloads = Chosen.Contains(download) ? Chosen : Only(download);
        switch (e.Key)
        {
            case VirtualKey.Enter when e.KeyStatus.IsMenuKeyDown:
                e.Handled = true;
                List.SelectedItem = download;
                ToggleDetails();
                break;
            case VirtualKey.Enter:
                e.Handled = true;
                Run(Only(download), download.DefaultCommand);
                break;
            case VirtualKey.F2:
                e.Handled = true;
                Run(Only(download), DownloadCommand.Rename);
                break;
            case VirtualKey.Up when e.KeyStatus.IsMenuKeyDown:
                e.Handled = true;
                Run(downloads, DownloadCommand.MoveUp);
                break;
            case VirtualKey.Down when e.KeyStatus.IsMenuKeyDown:
                e.Handled = true;
                Run(downloads, DownloadCommand.MoveDown);
                break;
            case VirtualKey.Delete:
                e.Handled = true;
                Run(downloads, DownloadCommand.Remove);
                break;
            case Plus or VirtualKey.Add:
                e.Handled = true;
                await ViewModel!.ShiftPriorityAsync(downloads, 1);
                break;
            case Minus or VirtualKey.Subtract:
                e.Handled = true;
                await ViewModel!.ShiftPriorityAsync(downloads, -1);
                break;
        }
    }

    /// <summary>A right click, a long press, the menu key or Shift+F10.</summary>
    private void List_ContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (RowAt(args.OriginalSource) is not { } container
            || List.ItemFromContainer(container) is not DownloadViewModel download)
        {
            return;
        }
        if (!Chosen.Contains(download))
        {
            List.SelectedItem = download;
        }
        var options = new FlyoutShowOptions();
        if (args.TryGetPosition(container, out var position))
        {
            options.Position = position;
        }
        MenuFor(Chosen).ShowAt(container, options);
        args.Handled = true;
    }

    [DynamicWindowsRuntimeCast(typeof(Button))]
    private void MoreButton_Click(object sender, RoutedEventArgs e)
    {
        if (DownloadAt(sender) is { } download)
        {
            ShowMenu((Button)sender, Only(download));
        }
    }

    private void MainButton_Click(object sender, RoutedEventArgs e)
    {
        if (DownloadAt(sender) is { } download)
        {
            Run(Only(download), download.MainCommand);
        }
    }

    // Menus

    private void ShowMenu(FrameworkElement button)
    {
        if (ViewModel?.Details.Download is { } download)
        {
            ShowMenu(button, Only(download));
        }
    }

    private void ShowMenu(FrameworkElement button, IReadOnlyList<DownloadViewModel> downloads) =>
        MenuFor(downloads).ShowAt(button, new FlyoutShowOptions { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight });

    private MenuFlyout MenuFor(IReadOnlyList<DownloadViewModel> downloads)
    {
        var menu = new MenuFlyout();
        var items = new List<(MenuFlyoutItem Item, DownloadCommand Command)>();
        foreach (var group in DownloadMenu.For(downloads))
        {
            if (group.Title is { } title)
            {
                var isPriority = group.Entries[0].Priority is not null;
                var sub = new MenuFlyoutSubItem
                {
                    Text = title, Icon = new FontIcon { Glyph = isPriority ? Glyphs.Priority : Glyphs.Queue },
                };
                foreach (var entry in group.Entries)
                {
                    sub.Items.Add(isPriority ? PriorityItem(entry, downloads) : CommandItem(entry));
                }
                menu.Items.Add(sub);
                continue;
            }
            if (menu.Items.Count > 0)
            {
                menu.Items.Add(new MenuFlyoutSeparator());
            }
            foreach (var entry in group.Entries)
            {
                menu.Items.Add(CommandItem(entry));
            }
        }
        // An open menu must not offer what is no longer possible.
        foreach (var download in downloads)
        {
            download.PropertyChanged += Follow;
        }
        menu.Closed += (_, _) =>
        {
            foreach (var download in downloads)
            {
                download.PropertyChanged -= Follow;
            }
        };
        return menu;

        MenuFlyoutItem CommandItem(MenuEntry entry)
        {
            var command = entry.Command!.Value;
            var item = new MenuFlyoutItem
            {
                Text = entry.Label,
                Icon = new FontIcon { Glyph = Glyphs.Of(command, downloads[0].IsPaused) },
                KeyboardAcceleratorTextOverride = command switch
                {
                    DownloadCommand.Remove => "Del",
                    DownloadCommand.Rename => "F2",
                    DownloadCommand.MoveUp => "Alt+Up",
                    DownloadCommand.MoveDown => "Alt+Down",
                    _ => "",
                },
            };
            item.Click += (_, _) => Run(downloads, command);
            items.Add((item, command));
            return item;
        }

        void Follow(object? sender, PropertyChangedEventArgs change)
        {
            if (change.PropertyName == nameof(DownloadViewModel.MainCommand))
            {
                foreach (var (item, command) in items)
                {
                    item.IsEnabled = downloads.Any(download => download.Allows(command));
                }
            }
        }
    }

    private ToggleMenuFlyoutItem PriorityItem(MenuEntry entry, IReadOnlyList<DownloadViewModel> downloads)
    {
        var item = new ToggleMenuFlyoutItem { Text = entry.Label, IsChecked = entry.IsChecked };
        item.Click += async (_, _) => await ViewModel!.SetPriorityAsync(downloads, entry.Priority!.Value);
        return item;
    }

    private async void Run(IReadOnlyList<DownloadViewModel> downloads, DownloadCommand command) =>
        await ViewModel!.RunAsync(downloads, command);

    private static List<DownloadViewModel> Only(DownloadViewModel download) => [download];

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
            if (change.PropertyName is nameof(DownloadViewModel.Filename) or nameof(DownloadViewModel.Spoken))
            {
                Describe();
            }
        }

        private void Describe()
        {
            AutomationProperties.SetName(container, download.Filename);
            AutomationProperties.SetItemStatus(container, download.Spoken);
        }
    }
}
