using LibreDownloadManager.Core;
using LibreDownloadManager.Core.Engine;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using WinRT;

namespace LibreDownloadManager;

public sealed partial class App : Application
{
    private readonly EnginePaths paths;
    private readonly IReadOnlyList<string> links;
    private readonly DispatcherQueue dispatcher = DispatcherQueue.GetForCurrentThread();
    private MainWindow? window;

    /// <param name="links">Given on the command line.</param>
    public App(EnginePaths paths, IReadOnlyList<string> links)
    {
        this.paths = paths;
        this.links = links;
        InitializeComponent();
    }

    [DynamicWindowsRuntimeCast(typeof(Style))]
    public static Style StyleOf(string key) => (Style)Current.Resources[key];

    /// <summary>Opening the app again shows the window it has. Called on any thread.</summary>
    public void ActivateAgain(string commandLine) => dispatcher.TryEnqueue(() =>
        window?.ComeBack(Links.Find(commandLine.Replace('"', ' '))));

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        window = new MainWindow(EngineSession.Start(paths, new WindowsEngineLauncher()));
        window.Activate();
        window.Open(links);
    }
}
