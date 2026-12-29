using System.Security.Cryptography;
using System.Text;
using LibreDownloadManager.Core;
using LibreDownloadManager.Core.Engine;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;
using Windows.ApplicationModel.Activation;

namespace LibreDownloadManager;

internal static class Program
{
    private static int hasReported;
    private static EnginePaths? own;

    [STAThread]
    private static int Main(string[] arguments)
    {
        EnginePaths paths;
        try
        {
            paths = EnginePaths.FromEnvironment();
        }
        catch (InvalidOperationException error)
        {
            NativeMethods.ShowError(error.Message);
            return 2;
        }

        own = paths;
        WinRT.ComWrappersSupport.InitializeComWrappers();
        // One window per engine, so that a test does not end up in the regular app.
        var key = Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(paths.Pipe)));
        var instance = AppInstance.FindOrRegisterForKey(key);
        if (!instance.IsCurrent)
        {
            Redirect(instance);
            return 0;
        }

        AppDomain.CurrentDomain.UnhandledException += (_, error) =>
            Report(paths, "", error.ExceptionObject as Exception);
        Application.Start(_ =>
        {
            SynchronizationContext.SetSynchronizationContext(
                new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            try
            {
                var app = new App(paths, Offer.FromArguments(arguments));
                app.UnhandledException += (_, error) => Report(paths, error.Message, error.Exception);
                instance.Activated += (_, activation) =>
                    app.ActivateAgain((activation.Data as ILaunchActivatedEventArgs)?.Arguments ?? "");
            }
            catch (Exception error)
            {
                Report(paths, "", error);
                throw;
            }
        });
        return 0;
    }

    /// <summary>Ends the app like an error that nobody has caught.</summary>
    public static void Fail(Exception error)
    {
        Report(own!, "", error);
        Environment.Exit(1);
    }

    /// <summary>Several places can hear of the same error, but the first one knows the most.</summary>
    private static void Report(EnginePaths paths, string message, Exception? error)
    {
        if (Interlocked.Exchange(ref hasReported, 1) != 0)
        {
            return;
        }
        var version = typeof(Program).Assembly.GetName().Version?.ToString(3) ?? "";
        var file = ErrorReport.Save(paths.StateDirectory, version, message, error);
        // A test would wait for somebody who closes this.
        if (!paths.IsIsolated)
        {
            NativeMethods.ShowError(
                "The app has to close because of an error. Your downloads continue."
                + (file is null ? "" : $"\n\nWhat has happened is written in\n{file}"));
        }
    }

    private static void Redirect(AppInstance instance)
    {
        // Only the program that the user has just started may bring a window to the front.
        NativeMethods.AllowSetForegroundWindow(instance.ProcessId);
        var activation = AppInstance.GetCurrent().GetActivatedEventArgs();
        // Waiting for it on this thread would keep the call from ever finishing.
        Task.Run(() => instance.RedirectActivationToAsync(activation).AsTask()).Wait();
    }
}
