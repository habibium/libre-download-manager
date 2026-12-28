using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A form that adds downloads and stays open until the engine has accepted all of them.</summary>
public abstract class AddingViewModel(IEngine engine) : Observable
{
    private readonly Submission submission = new(engine);
    private Task<bool> running = Task.FromResult(true);
    private IReadOnlyList<Item> known = [];
    private string question = "";
    private string error = "";
    private string busyNote = "";
    private bool isBusy;

    protected IEngine Engine { get; } = engine;

    /// <summary>The downloads that were added, the newest last.</summary>
    public IReadOnlyList<ulong> Added => submission.Added;

    public abstract bool CanSubmit { get; }

    public bool IsBusy
    {
        get => isBusy;
        private set
        {
            if (Set(ref isBusy, value))
            {
                Notify(nameof(CanEdit));
                Notify(nameof(CanSubmit));
            }
        }
    }

    public bool CanEdit => !IsBusy;

    /// <summary>"34 of 120 added", or empty for a few.</summary>
    public string BusyNote
    {
        get => busyNote;
        private set
        {
            if (Set(ref busyNote, value))
            {
                Notify(nameof(HasBusyNote));
            }
        }
    }

    public bool HasBusyNote => BusyNote.Length > 0;

    public string Error
    {
        get => error;
        protected set
        {
            if (Set(ref error, value))
            {
                Notify(nameof(HasError));
            }
        }
    }

    public bool HasError => Error.Length > 0;

    /// <summary>"Already in the list. Download again?", or empty.</summary>
    public string KnownQuestion
    {
        get => question;
        private set
        {
            if (Set(ref question, value))
            {
                Notify(nameof(HasKnownQuestion));
            }
        }
    }

    public bool HasKnownQuestion => KnownQuestion.Length > 0;

    /// <summary>Returns whether the form is done. Otherwise it shows what went wrong or asks something.</summary>
    public Task<bool> SubmitAsync() => CanSubmit ? running = RunAsync(ItemsAsync, IfKnown.Refuse) : Task.FromResult(false);

    /// <summary>The answer to <see cref="KnownQuestion"/>. Returns whether the form is done.</summary>
    public Task<bool> AddKnownAsync()
    {
        var again = known;
        return IsBusy || again.Count == 0
            ? Task.FromResult(false)
            : running = RunAsync(() => Task.FromResult<IReadOnlyList<Item>?>(again), IfKnown.Add);
    }

    /// <summary>
    /// Adds nothing more, except what the engine is already working on. Returns what went wrong with
    /// that, since the form can no longer show it.
    /// </summary>
    public async Task<string?> CloseAsync()
    {
        IsClosed = true;
        StopLooking();
        return !running.IsCompleted && !await running && HasError ? Error : null;
    }

    /// <summary>What was submitted before is still added, but nobody can be asked any more.</summary>
    protected bool IsClosed { get; private set; }

    /// <summary>What is to be added right now. Null if the user has to look at something new first.</summary>
    protected abstract Task<IReadOnlyList<Item>?> ItemsAsync();

    /// <summary>Some were added. Leaves the others in the form.</summary>
    protected abstract void Keep(IReadOnlyList<Item> rest);

    protected abstract void StopLooking();

    protected virtual void LackTools()
    {
    }

    /// <summary>The user has changed what is to be added.</summary>
    protected void Forget()
    {
        Error = "";
        KnownQuestion = "";
        known = [];
    }

    private async Task<bool> RunAsync(Func<Task<IReadOnlyList<Item>?>> itemsAsync, IfKnown ifKnown)
    {
        Forget();
        IsBusy = true;
        if (await itemsAsync() is not { } items)
        {
            IsBusy = false;
            return false;
        }
        var outcome = await submission.RunAsync(items, ifKnown, done =>
        {
            BusyNote = items.Count > 5 ? $"{done:N0} of {items.Count:N0} added" : "";
            return !IsClosed;
        });
        BusyNote = "";
        IsBusy = false;
        if (outcome.IsComplete)
        {
            return true;
        }
        Item[] rest = [.. outcome.Known, .. outcome.Failures.Select(failure => failure.Item)];
        if (rest.Length < items.Count)
        {
            Keep(rest);
        }
        known = outcome.Known;
        KnownQuestion = known.Count > 0 ? outcome.Question : "";
        Error = outcome.Describe();
        if (outcome.LacksTools)
        {
            LackTools();
        }
        return false;
    }
}
