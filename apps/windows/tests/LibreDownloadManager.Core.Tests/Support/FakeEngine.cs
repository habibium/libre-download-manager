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

    public Task<DownloadInfo> AddAsync(AddRequest request) => CallAsync(Methods.Add, request);

    public Task ShutDownAsync() => CallAsync(Methods.Shutdown, new Empty());

    public void RetryNow() => Retries++;

    public static EngineException Refusal(string message) => new(EngineFailure.Refused, message);
}
