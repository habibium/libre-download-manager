using System.Text;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Something to add, with a name for messages about it.</summary>
public sealed record Item(string Name, AddRequest Request);

/// <summary>What has become of several downloads that were added at once.</summary>
/// <param name="Known">Are in the list already, and were refused for that.</param>
internal sealed record Outcome(
    int Total, IReadOnlyList<Item> Known, IReadOnlyList<(Item Item, EngineException Reason)> Failures)
{
    private const int ShownFailures = 3;

    public bool IsComplete => Known.Count == 0 && Failures.Count == 0;

    public bool LacksTools => Failures.Any(failure => failure.Reason.Code == ErrorCodes.NeedsTools);

    public string Question => Total == 1
        ? "Already in the list. Download again?"
        : $"{Known.Count:N0} of {Total:N0} are already in the list. Download them again?";

    /// <summary>Names the downloads only if there is more than one it could be about.</summary>
    public string Describe()
    {
        if (Failures.Count == 0)
        {
            return "";
        }
        if (Total == 1)
        {
            return Failures[0].Reason.Message;
        }
        var text = new StringBuilder($"{Failures.Count:N0} of {Total:N0} downloads could not be added:");
        foreach (var (item, reason) in Failures.Take(ShownFailures))
        {
            text.Append('\n').Append(item.Name).Append(": ").Append(reason.Message);
        }
        if (Failures.Count > ShownFailures)
        {
            text.Append($"\n… and {Failures.Count - ShownFailures:N0} more");
        }
        return text.ToString();
    }
}

/// <summary>Adds downloads one after the other, so that they keep their order in the queue.</summary>
internal sealed class Submission(IEngine engine)
{
    /// <summary>The downloads that were added, the newest last.</summary>
    public List<ulong> Added { get; } = [];

    /// <param name="advance">Is told how many are done. Returns false to stop.</param>
    public async Task<Outcome> RunAsync(IReadOnlyList<Item> items, IfKnown ifKnown, Func<int, bool> advance)
    {
        var known = new List<Item>();
        var failures = new List<(Item, EngineException)>();
        for (var done = 0; done < items.Count && advance(done); done++)
        {
            var item = items[done];
            try
            {
                Added.Add((await engine.AddAsync(item.Request with { IfKnown = ifKnown })).Id);
            }
            catch (EngineException refusal) when (refusal.Code == ErrorCodes.Known)
            {
                known.Add(item);
            }
            catch (EngineException refusal)
            {
                failures.Add((item, refusal));
            }
        }
        return new Outcome(items.Count, known, failures);
    }
}
