using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.Graphics;
using Windows.System;
using WinRT;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace LibreDownloadManager;

public sealed partial class MainWindow : Window, IShell
{
    private const int DefaultWidth = 860;
    private const int DefaultHeight = 640;
    private const int MinimumWidth = 380;
    private const int MinimumHeight = 320;
    private static readonly TimeSpan NoticeTime = TimeSpan.FromSeconds(6);

    private readonly EngineSession engine;
    private readonly MainViewModel viewModel;
    private readonly DispatcherQueueTimer noticeTimer;
    /// <summary>WinUI shows one dialog at a time and throws at a second one.</summary>
    private readonly SemaphoreSlim dialogTurn = new(1);
    /// <summary>The engine can answer before there is anything to show a dialog on.</summary>
    private readonly TaskCompletionSource loaded = new();
    private readonly nint handle;
    private SettingsPage? settingsPage;

    public MainWindow(EngineSession engine)
    {
        this.engine = engine;
        viewModel = new MainViewModel(engine, this);
        InitializeComponent();
        Main.Connect(viewModel, OpenSettings, () => _ = ShowAsync(new ShortcutsDialog()));

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(AppTitleBar);
        AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "AppIcon.ico"));
        handle = Microsoft.UI.Win32Interop.GetWindowFromWindowId(AppWindow.Id);
        SetInitialSize();
        AddShortcuts();

        noticeTimer = DispatcherQueue.CreateTimer();
        noticeTimer.Interval = NoticeTime;
        noticeTimer.IsRepeating = false;
        noticeTimer.Tick += (_, _) => Notice.IsOpen = false;

        viewModel.RevealFirst += CloseSettings;
        viewModel.PropertyChanged += FollowSettings;
        VisibilityChanged += (_, change) => viewModel.IsVisible = change.Visible;
        Closed += (_, _) => Finish();
        Listen();
    }

    /// <summary>Opens the add dialog if there are links.</summary>
    public void Open(IReadOnlyList<string> links)
    {
        if (links.Count > 0)
        {
            _ = viewModel.OpenAddDialogAsync(links);
        }
    }

    /// <summary>The user has opened the app again.</summary>
    [DynamicWindowsRuntimeCast(typeof(OverlappedPresenter))]
    public void ComeBack(IReadOnlyList<string> links)
    {
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
        {
            presenter.Restore();
        }
        Activate();
        NativeMethods.SetForegroundWindow(handle);
        viewModel.ReconnectIfLost();
        Open(links);
    }

    private async void Listen() => await viewModel.ListenAsync();

    private void Finish()
    {
        _ = settingsPage?.ViewModel.FlushAsync();
        engine.Finish();
        engine.Dispose();
    }

    // Size

    private void SetInitialSize()
    {
        var size = InPixels(DefaultWidth, DefaultHeight);
        // Scaled up, a small screen can be smaller than that.
        var screen = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        AppWindow.Resize(new SizeInt32(Math.Min(size.Width, screen.Width), Math.Min(size.Height, screen.Height)));
    }

    private void Root_Loaded(object sender, RoutedEventArgs e)
    {
        loaded.TrySetResult();
        LimitSize();
        Root.XamlRoot.Changed += (_, _) => LimitSize();
        Main.FocusContent();
    }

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

    // Keyboard, clipboard and drops

    private void AddShortcuts()
    {
        const VirtualKeyModifiers control = VirtualKeyModifiers.Control;
        const VirtualKey comma = (VirtualKey)0xBC;
        Add(VirtualKey.N, control, () => AddDownload());
        Add(VirtualKey.V, control, () => Paste());
        Add(VirtualKey.F, control, () => { CloseSettings(); Main.FocusSearch(); });
        Add(comma, control, () => OpenSettings());
        Add(VirtualKey.F1, VirtualKeyModifiers.None, () => _ = ShowAsync(new ShortcutsDialog()));
        Add(VirtualKey.W, control, () => Close());
        Add(VirtualKey.Escape, VirtualKeyModifiers.None, () => CloseSettings(), () => settingsPage is not null);

        void Add(VirtualKey key, VirtualKeyModifiers modifiers, Action run, Func<bool>? applies = null)
        {
            var shortcut = new KeyboardAccelerator { Key = key, Modifiers = modifiers };
            shortcut.Invoked += (_, invocation) =>
            {
                var isDialogOpen = dialogTurn.CurrentCount == 0;
                // Text fields paste by themselves.
                var isTextPaste = key == VirtualKey.V && IsTyping();
                if (isDialogOpen || isTextPaste || applies?.Invoke() == false)
                {
                    return;
                }
                invocation.Handled = true;
                run();
            };
            Root.KeyboardAccelerators.Add(shortcut);
        }
    }

    /// <summary>A text field would take Alt+Left for itself and move its cursor.</summary>
    private void Root_PreviewKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Left && e.KeyStatus.IsMenuKeyDown && settingsPage is not null)
        {
            e.Handled = true;
            CloseSettings();
        }
    }

    [DynamicWindowsRuntimeCast(typeof(TextBox))]
    private bool IsTyping() => FocusManager.GetFocusedElement(Root.XamlRoot) is TextBox;

    private void AddDownload()
    {
        if (viewModel.CanAdd)
        {
            _ = viewModel.OpenAddDialogAsync([]);
        }
    }

    private async void Paste() =>
        viewModel.Offer(await ReadClipboardAsync(), "There is no web link in the clipboard");

    /// <summary>Empty if there is no text or another program is holding the clipboard.</summary>
    public static async Task<string> ReadClipboardAsync()
    {
        try
        {
            var content = Clipboard.GetContent();
            return content.Contains(StandardDataFormats.Text) ? await content.GetTextAsync() : "";
        }
        catch (Exception error) when (error is COMException or UnauthorizedAccessException)
        {
            return "";
        }
    }

    private void Root_DragOver(object sender, DragEventArgs e)
    {
        var isWelcome = dialogTurn.CurrentCount > 0
            && (e.DataView.Contains(StandardDataFormats.Text) || e.DataView.Contains(StandardDataFormats.WebLink));
        // Browsers offer links to copy or to link, not always both.
        e.AcceptedOperation = !isWelcome ? DataPackageOperation.None
            : e.AllowedOperations.HasFlag(DataPackageOperation.Copy) ? DataPackageOperation.Copy
            : DataPackageOperation.Link;
        if (isWelcome)
        {
            e.DragUIOverride.Caption = "Add download";
        }
    }

    private async void Root_Drop(object sender, DragEventArgs e)
    {
        var deferral = e.GetDeferral();
        var text = "";
        try
        {
            text = e.DataView.Contains(StandardDataFormats.WebLink)
                ? (await e.DataView.GetWebLinkAsync()).AbsoluteUri
                : await e.DataView.GetTextAsync();
        }
        catch (COMException)
        {
            // The other program has withdrawn its data.
        }
        finally
        {
            deferral.Complete();
        }
        Activate();
        viewModel.Offer(text, "This is not a web link");
    }

    // Settings

    private void OpenSettings()
    {
        if (settingsPage is not null || viewModel.Settings is not { } settings)
        {
            return;
        }
        settingsPage = new SettingsPage(new SettingsViewModel(engine, this, settings), this, AppWindow.Id);
        SettingsHost.Child = settingsPage;
        Main.Visibility = Visibility.Collapsed;
        AppTitleBar.IsBackButtonVisible = true;
        settingsPage.Loaded += (_, _) => settingsPage?.Focus(FocusState.Programmatic);
    }

    private void CloseSettings()
    {
        if (settingsPage is null)
        {
            return;
        }
        _ = settingsPage.ViewModel.FlushAsync();
        settingsPage = null;
        SettingsHost.Child = null;
        Main.Visibility = Visibility.Visible;
        AppTitleBar.IsBackButtonVisible = false;
        Main.FocusContent();
    }

    private void FollowSettings(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(MainViewModel.Settings) && viewModel.Settings is { } settings)
        {
            settingsPage?.ViewModel.Load(settings);
        }
    }

    private void AppTitleBar_BackRequested(TitleBar sender, object args) => CloseSettings();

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

    public Task ShowAddDialogAsync(AddViewModel add) => ShowAsync(new AddDialog(add, AppWindow.Id));

    public void ShowMessage(string text, bool isError = true)
    {
        // A message is only read aloud when the bar opens.
        Notice.IsOpen = false;
        Notice.Message = text;
        Notice.Severity = isError ? InfoBarSeverity.Error : InfoBarSeverity.Informational;
        Notice.IsOpen = true;
        noticeTimer.Start();
    }

    // Other programs

    public void CopyText(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
        // Without this, the text is gone once the app has closed.
        Clipboard.Flush();
    }

    public void OpenFile(string path) => Launch(path);

    public void OpenFolder(string path) => Launch(path);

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
