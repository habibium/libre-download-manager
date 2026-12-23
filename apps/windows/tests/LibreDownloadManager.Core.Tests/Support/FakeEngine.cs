using System.Threading.Channels;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Tests.Support;

internal sealed class FakeEngine : IEngine
{
    private readonly Channel<EngineMessage> messages = Channel.CreateUnbounded<EngineMessage>();

    public List<(string Method, object? Params)> Calls { get; } = [];
    /// <summary>Set to have calls fail, or to keep them waiting.</summary>
    public Func<string, object?, Task<object>>? Answer { get; set; }
    public int Retries { get; private set; }
    public Stats Stats { get; set; } = new();
    public DownloadDetails Details { get; set; } = new();
    public List<InspectParams> Inspections { get; } = [];
    public Func<InspectParams, Task<TorrentPreview>>? Inspect { get; set; }

    /// <summary>The calls without those that views make on their own.</summary>
    public IEnumerable<string> Commands => Calls.Select(call => call.Method);

    public ChannelReader<EngineMessage> Messages => messages.Reader;

    public async Task<TResult> CallAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        Calls.Add((method.Name, parameters));
        if (Answer is not null)
        {
            return (TResult)await Answer(method.Name, parameters);
        }
        return typeof(TResult) == typeof(Empty) ? (TResult)(object)new Empty() : default!;
    }

    public Task<TResult> QueryAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters) =>
        method.Name == Methods.Stats.Name
            ? Task.FromResult((TResult)(object)Stats)
            : Task.FromResult((TResult)(object)Details);

    public async Task<TorrentPreview> InspectAsync(InspectParams parameters, CancellationToken cancellation)
    {
        Inspections.Add(parameters);
        return Inspect is null ? throw Refusal("unknown method torrent.inspect") : await Inspect(parameters);
    }

    public Task<DownloadInfo> AddAsync(AddRequest request) => CallAsync(Methods.Add, request);

    public Task ShutDownAsync() => CallAsync(Methods.Shutdown, new Empty());

    public void RetryNow() => Retries++;

    public static EngineException Refusal(string message) => new(EngineFailure.Refused, message);
}
