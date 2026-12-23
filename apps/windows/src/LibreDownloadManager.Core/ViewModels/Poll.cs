using LibreDownloadManager.Core.Engine;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Asks the engine once a second, but only while somebody looks at the answer.</summary>
public sealed class Poll(Func<Task> ask)
{
    private static readonly TimeSpan Interval = TimeSpan.FromSeconds(1);

    private int run;

    public bool IsActive
    {
        get;
        set
        {
            if (field == value)
            {
                return;
            }
            field = value;
            run++;
            if (value)
            {
                Repeat(run);
            }
        }
    }

    /// <summary>Asks at once, because the answer to the last question is about something else.</summary>
    public void Restart()
    {
        if (IsActive)
        {
            Repeat(++run);
        }
    }

    private async void Repeat(int current)
    {
        while (current == run)
        {
            try
            {
                await ask();
            }
            catch (EngineException)
            {
                // The last answer stays in view. A lost engine is told elsewhere.
            }
            await Task.Delay(Interval);
        }
    }
}
