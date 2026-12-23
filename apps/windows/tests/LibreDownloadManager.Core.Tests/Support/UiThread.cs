using System.Collections.Concurrent;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>Like the thread of a window: what a view model awaits continues on it.</summary>
internal sealed class UiThread : SynchronizationContext
{
    private readonly BlockingCollection<(SendOrPostCallback Run, object? State)> work = [];

    public override void Post(SendOrPostCallback d, object? state)
    {
        try
        {
            work.Add((d, state));
        }
        catch (InvalidOperationException)
        {
            // The test is over, but something still asks the engine once a second.
        }
    }

    public static Task RunAsync(Func<Task> test)
    {
        var context = TestContext.Current;
        return Task.Factory.StartNew(
            () =>
            {
                var thread = new UiThread();
                SetSynchronizationContext(thread);
                var running = test();
                _ = running.ContinueWith(_ => thread.work.CompleteAdding(), TaskScheduler.Default);
                foreach (var (run, state) in thread.work.GetConsumingEnumerable())
                {
                    run(state);
                }
                running.GetAwaiter().GetResult();
            },
            context.CancellationToken, TaskCreationOptions.LongRunning, TaskScheduler.Default);
    }
}
