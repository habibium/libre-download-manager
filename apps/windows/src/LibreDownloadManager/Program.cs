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

        WinRT.ComWrappersSupport.InitializeComWrappers();
        // One window per engine, so that a test does not end up in the regular app.
        var key = Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(paths.Pipe)));
        var instance = AppInstance.FindOrRegisterForKey(key);
        if (!instance.IsCurrent)
        {
            Redirect(instance);
            return 0;
        }

        Application.Start(_ =>
        {
            SynchronizationContext.SetSynchronizationContext(
                new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            var app = new App(paths, arguments.Where(Links.IsLink).ToList());
            instance.Activated += (_, activation) =>
                app.ActivateAgain((activation.Data as ILaunchActivatedEventArgs)?.Arguments ?? "");
        });
        return 0;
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
