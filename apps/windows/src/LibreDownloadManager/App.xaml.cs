using LibreDownloadManager.Core;
using LibreDownloadManager.Core.Charts;
using LibreDownloadManager.Core.Engine;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.UI;
using Windows.UI.ViewManagement;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class App : Application
{
    private readonly EnginePaths paths;
    private readonly Offer offer;
    private readonly DispatcherQueue dispatcher = DispatcherQueue.GetForCurrentThread();
    private readonly UISettings system = new();
    private MainWindow? window;

    /// <param name="offer">Given on the command line.</param>
    public App(EnginePaths paths, Offer offer)
    {
        this.paths = paths;
        this.offer = offer;
        InitializeComponent();
    }

    [DynamicWindowsRuntimeCast(typeof(Style))]
    public static Style StyleOf(string key) => (Style)Current.Resources[key];

    /// <summary>A page takes no focus itself, and without any, a screen reader stays silent.</summary>
    [DynamicWindowsRuntimeCast(typeof(UIElement))]
    public static void FocusInside(DependencyObject page) =>
        (FocusManager.FindFirstFocusableElement(page) as UIElement)?.Focus(FocusState.Programmatic);

    /// <summary>Opening the app again shows the window it has. Called on any thread.</summary>
    public void ActivateAgain(string commandLine) =>
        dispatcher.TryEnqueue(() => window?.ComeBack(Offer.FromCommandLine(commandLine)));

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // Not in the constructor, which cannot read the resources yet.
        MatchAccentColor();
        system.ColorValuesChanged += (_, _) => dispatcher.TryEnqueue(MatchAccentColor);
        window = new MainWindow(
            EngineSession.Start(paths, new WindowsEngineLauncher()), AppMemory.Open(paths.StateDirectory));
        window.Activate();
        window.Open(offer);
    }

    private void MatchAccentColor()
    {
        var accent = system.GetColorValue(UIColorType.Accent);
        Match("Default", isDark: true);
        Match("Light", isDark: false);

        void Match(string theme, bool isDark)
        {
            var color = SecondColor.For(new Rgb(accent.R, accent.G, accent.B), isDark);
            BrushOf(theme, "SentBrush").Color = Color.FromArgb(255, color.Red, color.Green, color.Blue);
        }
    }

    [DynamicWindowsRuntimeCast(typeof(ResourceDictionary))]
    [DynamicWindowsRuntimeCast(typeof(SolidColorBrush))]
    private SolidColorBrush BrushOf(string theme, string key) =>
        (SolidColorBrush)((ResourceDictionary)Resources.ThemeDictionaries[theme])[key];
}
