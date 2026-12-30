using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using LibreDownloadManager.Core;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.ViewModels;
using LibreDownloadManager.Core.Windows;
using Microsoft.UI.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.Windows.Storage.Pickers;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics;
using Windows.System;
using Windows.UI.Core;
using WinRT;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace LibreDownloadManager;

public sealed partial class MainWindow : Window, IShell, IDownloadsHost
{
    private const string Name = "Libre Download Manager";
    /// <summary>Has room for the details next to the list.</summary>
    private const int DefaultWidth = 1120;
    private const int DefaultHeight = 740;
    private const int MinimumWidth = 380;
    private const int MinimumHeight = 320;
    /// <summary>In a smaller window, the title would push the buttons next to it out of sight.</summary>
    private const double RoomForTitle = 520;
    private static readonly TimeSpan NoticeTime = TimeSpan.FromSeconds(6);
    /// <summary>As long as a removal can be undone.</summary>
    private static readonly TimeSpan ActionTime = TimeSpan.FromSeconds(8);
    /// <summary>A large folder takes a moment to get into the recycle bin.</summary>
    private static readonly TimeSpan RemovalPatience = TimeSpan.FromSeconds(10);

    /// <param name="IsForText">In a text field, the keys do what they do in every text field.</param>
    private sealed record Shortcut(
        VirtualKey Key, VirtualKeyModifiers Modifiers, Action Run, Func<bool>? Applies = null, bool IsForText = false);

    private readonly EngineSession engine;
    private readonly AppMemory memory;
    private readonly MainViewModel viewModel;
    private readonly DispatcherQueueTimer noticeTimer;
    private List<Shortcut> shortcuts = [];
    /// <summary>WinUI shows one dialog at a time and throws at a second one.</summary>
    private readonly SemaphoreSlim dialogTurn = new(1);
    /// <summary>The engine can answer before there is anything to show a dialog on.</summary>
    private readonly TaskCompletionSource loaded = new();
    private readonly nint handle;
    /// <summary>In front of the downloads.</summary>
    private UserControl? page;

    public MainWindow(EngineSession engine, AppMemory memory)
    {
        this.engine = engine;
        this.memory = memory;
        viewModel = new MainViewModel(engine, this, memory);
        InitializeComponent();
        viewModel.Reveal += _ => ClosePage();
        Downloads.Connect(viewModel, this, memory);

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "AppIcon.ico"));
        handle = Microsoft.UI.Win32Interop.GetWindowFromWindowId(AppWindow.Id);
        SetInitialSize();
        AddShortcuts();
        Root.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler(Root_PointerPressed), handledEventsToo: true);

        noticeTimer = DispatcherQueue.CreateTimer();
        noticeTimer.IsRepeating = false;
        noticeTimer.Tick += (_, _) => Notice.IsOpen = false;

        viewModel.PropertyChanged += FollowSettings;
        Activated += OfferClipboard;
        VisibilityChanged += (_, change) => viewModel.IsVisible = change.Visible;
        Closed += (_, _) => Finish();
        Listen();
    }

    /// <summary>Opens the dialog for adding if there is something to add.</summary>
    public void Open(Offer offer)
    {
        if (!offer.IsEmpty)
        {
            _ = viewModel.OpenAddDialogAsync(offer);
        }
    }

    /// <summary>The user has opened the app again.</summary>
    [DynamicWindowsRuntimeCast(typeof(OverlappedPresenter))]
    public void ComeBack(Offer offer)
    {
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
        {
            presenter.Restore();
        }
        Activate();
        NativeMethods.SetForegroundWindow(handle);
        viewModel.ReconnectIfLost();
        Open(offer);
    }

    private async void Listen() => await viewModel.ListenAsync();

    private void Finish()
    {
        RememberSize();
        _ = (page as SettingsPage)?.FlushAsync();
        viewModel.CommitRemovalAsync().Wait(RemovalPatience);
        engine.Finish();
        engine.Dispose();
    }

    // Size

    [DynamicWindowsRuntimeCast(typeof(OverlappedPresenter))]
    private void SetInitialSize()
    {
        var memories = memory.Memories;
        var size = InPixels(
            Math.Max(memories.WindowWidth ?? DefaultWidth, MinimumWidth),
            Math.Max(memories.WindowHeight ?? DefaultHeight, MinimumHeight));
        // Scaled up, a small screen can be smaller than that.
        var screen = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        AppWindow.Resize(new SizeInt32(Math.Min(size.Width, screen.Width), Math.Min(size.Height, screen.Height)));
        if (memories.IsMaximized && AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.Maximize();
        }
    }

    [DynamicWindowsRuntimeCast(typeof(OverlappedPresenter))]
    private void RememberSize()
    {
        if (AppWindow.Presenter is not OverlappedPresenter presenter)
        {
            return;
        }
        var scale = NativeMethods.GetDpiForWindow(handle) / 96.0;
        var size = AppWindow.Size;
        memory.Change(memories => presenter.State switch
        {
            // The size that it returns to is not the one it has now.
            OverlappedPresenterState.Maximized => memories with { IsMaximized = true },
            OverlappedPresenterState.Restored => memories with
            {
                IsMaximized = false,
                WindowWidth = (int)Math.Round(size.Width / scale),
                WindowHeight = (int)Math.Round(size.Height / scale),
            },
            _ => memories,
        });
    }

    private void Root_Loaded(object sender, RoutedEventArgs e)
    {
        loaded.TrySetResult();
        LimitSize();
        Root.XamlRoot.Changed += (_, _) => LimitSize();
        Downloads.FocusContent();
    }

    private void Root_SizeChanged(object sender, SizeChangedEventArgs e) =>
        AppTitleBar.Title = e.NewSize.Width < RoomForTitle ? "" : Name;

    [DynamicWindowsRuntimeCast(typeof(OverlappedPresenter))]
    private void LimitSize()
    {
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            var minimum = InPixels(MinimumWidth, MinimumHeight);
            presenter.PreferredMinimumWidth = minimum.Width;
            presenter.PreferredMinimumHeight = minimum.Height;
        }
    }

    /// <summary>The windowing API counts pixels, the design counts units of 1/96 inch.</summary>
    private SizeInt32 InPixels(int width, int height)
    {
        var scale = NativeMethods.GetDpiForWindow(handle) / 96.0;
        return new SizeInt32((int)Math.Ceiling(width * scale), (int)Math.Ceiling(height * scale));
    }

    // Keyboard and mouse

    private void AddShortcuts()
    {
        const VirtualKeyModifiers control = VirtualKeyModifiers.Control;
        const VirtualKeyModifiers none = VirtualKeyModifiers.None;
        const VirtualKey comma = (VirtualKey)0xBC;
        shortcuts =
        [
            new(VirtualKey.N, control, AddDownload),
            new(VirtualKey.O, control, AddTorrentFiles),
            new(VirtualKey.L, control, () => _ = viewModel.OpenPageLinksAsync()),
            new(VirtualKey.V, control, Paste, IsForText: true),
            new(VirtualKey.Z, control, viewModel.Undo, () => viewModel.CanUndo, IsForText: true),
            new(VirtualKey.F, control, () => { ClosePage(); Downloads.FocusSearch(); }),
            new(VirtualKey.D, control, Downloads.ToggleDetails, () => page is null),
            new(VirtualKey.Number1, control, ClosePage),
            new(VirtualKey.Number2, control, ShowStatistics),
            new(comma, control, () => ShowSettings()),
            new(VirtualKey.F1, none, ShowShortcuts),
            new(VirtualKey.W, control, Close),
            new(VirtualKey.Left, VirtualKeyModifiers.Menu, GoBack, () => HasWayBack),
            new(VirtualKey.Escape, none, EndSomething, () => HasWayBack || Downloads.IsSelecting),
        ];
        foreach (var shortcut in shortcuts)
        {
            var accelerator = new KeyboardAccelerator { Key = shortcut.Key, Modifiers = shortcut.Modifiers };
            accelerator.Invoked += (_, invocation) =>
                invocation.Handled = !(shortcut.IsForText && IsTyping()) && TryRun(shortcut);
            Root.KeyboardAccelerators.Add(accelerator);
        }
    }

    private bool TryRun(Shortcut shortcut)
    {
        if (dialogTurn.CurrentCount == 0 || shortcut.Applies?.Invoke() == false)
        {
            return false;
        }
        try
        {
            shortcut.Run();
        }
        // WinUI drops what a shortcut throws, and it would just seem to do nothing.
        catch (Exception error)
        {
            Program.Fail(error);
        }
        return true;
    }

    /// <summary>A text field takes some shortcuts for itself, such as Alt+Left to move its cursor.</summary>
    private void Root_PreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        var pressed = (IsDown(VirtualKey.Control) ? VirtualKeyModifiers.Control : 0)
            | (e.KeyStatus.IsMenuKeyDown ? VirtualKeyModifiers.Menu : 0)
            | (IsDown(VirtualKey.Shift) ? VirtualKeyModifiers.Shift : 0);
        if (pressed != VirtualKeyModifiers.None && IsTyping()
            && shortcuts.Find(shortcut => shortcut.Key == e.Key && shortcut.Modifiers == pressed) is { IsForText: false } found)
        {
            e.Handled = TryRun(found);
        }

        static bool IsDown(VirtualKey key) =>
            InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);
    }

    [DynamicWindowsRuntimeCast(typeof(TextBox))]
    private bool IsTyping() => FocusManager.GetFocusedElement(Root.XamlRoot) is TextBox;

    /// <summary>Many mice have a button for the way back.</summary>
    private void Root_PointerPressed(object sender, PointerRoutedEventArgs e)
    {
        if (HasWayBack && e.GetCurrentPoint(Root).Properties.IsXButton1Pressed)
        {
            e.Handled = true;
            GoBack();
        }
    }

    // Adding

    private void AddDownload()
    {
        if (viewModel.CanAdd)
        {
            _ = viewModel.OpenAddDialogAsync(Offer.Nothing);
        }
    }

    public async void AddTorrentFiles()
    {
        if (viewModel.CanAdd)
        {
            Open(await PickTorrentsAsync());
        }
    }

    private async Task<Offer> PickTorrentsAsync()
    {
        var picker = new FileOpenPicker(AppWindow.Id) { CommitButtonText = "Add" };
        picker.FileTypeFilter.Add(TorrentFiles.Extension);
        var files = await picker.PickMultipleFilesAsync();
        return Offer.FromFiles(files.Select(file => file.Path));
    }

    private async void Paste() =>
        viewModel.Take(await Dropped.ReadAsync(Clipboard.GetContent()), "There is no link in the clipboard");

    /// <summary>Only when the window gets the focus. Nobody is watched in the background.</summary>
    private async void OfferClipboard(object sender, Microsoft.UI.Xaml.WindowActivatedEventArgs args)
    {
        if (args.WindowActivationState != WindowActivationState.Deactivated && viewModel.OffersClipboard && dialogTurn.CurrentCount > 0)
        {
            await viewModel.OfferClipboardAsync(await Dropped.ReadClipboardTextAsync());
        }
    }

    private void Root_DragOver(object sender, DragEventArgs e) => Dropped.Welcome(e, dialogTurn.CurrentCount > 0);

    private async void Root_Drop(object sender, DragEventArgs e)
    {
        var deferral = e.GetDeferral();
        var offer = await Dropped.ReadAsync(e.DataView);
        deferral.Complete();
        Activate();
        viewModel.Take(offer, "Only links and torrent files can be added");
    }

    // Pages

    private bool HasWayBack => page is not null || Downloads.IsInDetails;

    public void ShowStatistics()
    {
        if (page is not StatisticsPage)
        {
            Show(new StatisticsPage(viewModel.Statistics, viewModel.FreeSpace));
            viewModel.Statistics.IsOpen = true;
        }
    }

    public void ShowBrowserHelp() => ShowSettings()?.ShowBrowserHelp();

    public void ShowPlanSettings() => ShowSettings()?.ShowPlans();

    public void ShowVideoPrograms() => ShowSettings()?.ShowVideoPrograms();

    public void ShowProxySettings() => ShowSettings()?.ShowNetwork();

    /// <summary>Null until the settings are known.</summary>
    private SettingsPage? ShowSettings()
    {
        if (page is SettingsPage known)
        {
            return known;
        }
        if (viewModel.Settings is not { } settings)
        {
            return null;
        }
        var opened = new SettingsPage(new SettingsViewModel(engine, this, settings, memory), this);
        Show(opened);
        return opened;
    }

    public void ShowShortcuts() => _ = ShowAsync(new ShortcutsDialog());

    /// <summary>The details have appeared in place of the list, or the other way round.</summary>
    public void DetailsChanged() => AppTitleBar.IsBackButtonVisible = HasWayBack;

    private void Show(UserControl opened)
    {
        LeavePage();
        page = opened;
        PageHost.Child = opened;
        Downloads.Visibility = Visibility.Collapsed;
        viewModel.IsListVisible = false;
        AppTitleBar.IsBackButtonVisible = true;
        opened.Loaded += (_, _) => App.FocusInside(opened);
    }

    private void LeavePage()
    {
        _ = (page as SettingsPage)?.FlushAsync();
        viewModel.Statistics.IsOpen = false;
        page = null;
    }

    private void ClosePage()
    {
        if (page is null)
        {
            return;
        }
        LeavePage();
        PageHost.Child = null;
        Downloads.Visibility = Visibility.Visible;
        viewModel.IsListVisible = true;
        AppTitleBar.IsBackButtonVisible = HasWayBack;
        Downloads.FocusContent();
    }

    private void GoBack()
    {
        if (page is not null)
        {
            ClosePage();
        }
        else if (Downloads.IsInDetails)
        {
            Downloads.LeaveDetails();
        }
    }

    private void EndSomething()
    {
        if (page is null && Downloads.IsSelecting)
        {
            Downloads.EndSelection();
        }
        else
        {
            GoBack();
        }
    }

    private void FollowSettings(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(MainViewModel.Settings) && viewModel.Settings is { } settings)
        {
            SettingsButton.IsEnabled = true;
            (page as SettingsPage)?.ViewModel.Load(settings);
        }
    }

    private void AppTitleBar_BackRequested(TitleBar sender, object args) => GoBack();

    private void Statistics_Click(object sender, RoutedEventArgs e) => ShowStatistics();

    private void Settings_Click(object sender, RoutedEventArgs e) => ShowSettings();

    // Dialogs and messages

    private async Task<ContentDialogResult> ShowAsync(ContentDialog dialog)
    {
        await loaded.Task;
        await dialogTurn.WaitAsync();
        try
        {
            dialog.XamlRoot = Root.XamlRoot;
            dialog.Style ??= App.StyleOf("DefaultContentDialogStyle");
            return await dialog.ShowAsync();
        }
        finally
        {
            dialogTurn.Release();
        }
    }

    public async Task<bool> ConfirmAsync(Question question)
    {
        var dialog = new ContentDialog
        {
            Title = question.Title,
            Content = new TextBlock { Text = question.Text, TextWrapping = TextWrapping.Wrap },
            PrimaryButtonText = question.Accept,
            CloseButtonText = question.Decline,
            DefaultButton = ContentDialogButton.Close,
        };
        return await ShowAsync(dialog) == ContentDialogResult.Primary;
    }

    public async Task<ulong?> AskSpeedLimitAsync(string filename, ulong current)
    {
        var limit = new SpeedLimitViewModel();
        limit.Load(current);
        var content = new StackPanel { Spacing = 16 };
        content.Children.Add(new TextBlock { Text = filename, TextWrapping = TextWrapping.Wrap });
        content.Children.Add(new SpeedLimitEditor { ViewModel = limit });
        var dialog = new ContentDialog
        {
            Title = "Speed limit",
            Content = content,
            PrimaryButtonText = "Apply",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        if (await ShowAsync(dialog) != ContentDialogResult.Primary)
        {
            return null;
        }
        limit.Commit();
        return limit.Value;
    }

    public async Task<string?> PickFolderAsync(string current)
    {
        var picker = new FolderPicker(AppWindow.Id) { CommitButtonText = "Select folder" };
        if (Directory.Exists(current))
        {
            picker.SuggestedFolder = current;
        }
        return (await picker.PickSingleFolderAsync())?.Path;
    }

    public async Task<string?> PickProgramAsync()
    {
        var picker = new FileOpenPicker(AppWindow.Id) { CommitButtonText = "Choose" };
        foreach (var type in (ReadOnlySpan<string>)[".exe", ".cmd", ".bat"])
        {
            picker.FileTypeFilter.Add(type);
        }
        return (await picker.PickSingleFileAsync())?.Path;
    }

    public async Task<string?> AskTextAsync(TextQuestion question)
    {
        var box = new TextBox
        {
            Header = question.Label,
            Text = question.Text,
            PlaceholderText = question.Placeholder,
            IsSpellCheckEnabled = false,
            MinWidth = 300,
            FlowDirection = question.IsLink ? FlowDirection.LeftToRight : Root.FlowDirection,
        };
        AutomationProperties.SetAutomationId(box, "Answer");
        var dialog = new ContentDialog
        {
            Title = question.Title,
            Content = box,
            PrimaryButtonText = question.Accept,
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        };
        Judge();
        box.TextChanged += (_, _) => Judge();
        dialog.Opened += (_, _) =>
        {
            box.Focus(FocusState.Programmatic);
            box.Select(0, question.SelectedLength);
        };
        return await ShowAsync(dialog) == ContentDialogResult.Primary ? box.Text : null;

        void Judge()
        {
            var problem = question.Problem(box.Text);
            dialog.IsPrimaryButtonEnabled = problem is null;
            box.Description = problem is not null && box.Text.Length > 0 ? problem : question.Hint;
        }
    }

    public async Task<bool> AskMomentAsync(string filename, MomentViewModel moment)
    {
        var content = new StackPanel { Spacing = 16 };
        content.Children.Add(new TextBlock { Text = filename, TextWrapping = TextWrapping.Wrap });
        content.Children.Add(new MomentEditor { ViewModel = moment });
        return await ShowAsync(new ContentDialog
        {
            Title = "Start later",
            Content = content,
            PrimaryButtonText = "Apply",
            CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Primary,
        }) == ContentDialogResult.Primary;
    }

    public Task ShowAddDialogAsync(AddViewModel add) => ShowAsync(new AddDialog(add, PickTorrentsAsync));

    public Task ShowPageLinksAsync(PageLinksViewModel links) => ShowAsync(new PageDialog(links));

    public async Task<bool> EditCategoryAsync(CategoryDraft category) =>
        await ShowAsync(new CategoryDialog(category)) == ContentDialogResult.Primary;

    public async Task<bool> EditLoginAsync(LoginDraft login) =>
        await ShowAsync(new LoginDialog(login)) == ContentDialogResult.Primary;

    public void Show(Notice? notice)
    {
        // A file that is on its way to the recycle bin reports from another thread.
        if (!DispatcherQueue.HasThreadAccess)
        {
            DispatcherQueue.TryEnqueue(() => Show(notice));
            return;
        }
        noticeTimer.Stop();
        // A message is only read aloud when the bar opens.
        Notice.IsOpen = false;
        if (notice is null)
        {
            return;
        }
        Notice.Message = notice.Text;
        Notice.Severity = notice.IsError ? InfoBarSeverity.Error : InfoBarSeverity.Informational;
        Notice.ActionButton = null;
        if (notice.Action is { } label)
        {
            var button = new Button { Content = label };
            AutomationProperties.SetAutomationId(button, "NoticeAction");
            button.Click += (_, _) => notice.Run?.Invoke();
            Notice.ActionButton = button;
        }
        Notice.IsOpen = true;
        noticeTimer.Interval = notice.Action is null ? NoticeTime : ActionTime;
        noticeTimer.Start();
    }

    // Other programs

    public bool CopyText(string text)
    {
        // It is no news to somebody who has copied it here.
        viewModel.IgnoreClipboard(text);
        try
        {
            var package = new DataPackage();
            package.SetText(text);
            Clipboard.SetContent(package);
            // Without this, the text is gone once the app has closed.
            Clipboard.Flush();
            return true;
        }
        catch (COMException)
        {
            // Another program is holding the clipboard.
            return false;
        }
    }

    public void OpenFile(string path) => Launch(path);

    public void OpenLink(string link) => Launch(link);

    public void SelectInExplorer(string path)
    {
        try
        {
            NativeMethods.SelectInExplorer(path);
        }
        catch (COMException)
        {
            Launch(Path.GetDirectoryName(path)!);
        }
    }

    public Task<bool> HasRecycleBinAsync(string folder) => RecycleBin.ExistsForAsync(folder);

    public Task<bool> MoveToRecycleBinAsync(string path) => RecycleBin.MoveAsync(path);

    private void Launch(string path)
    {
        try
        {
            // Windows asks how to open an unknown type, and explains errors itself.
            Process.Start(new ProcessStartInfo(path)
            {
                UseShellExecute = true,
                ErrorDialog = true,
                ErrorDialogParentHandle = handle,
            })?.Dispose();
        }
        catch (Win32Exception)
        {
        }
    }
}
