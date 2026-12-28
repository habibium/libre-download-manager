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
    /// <summary>The commands that got a connection of their own.</summary>
    public List<string> SlowCalls { get; } = [];
    public Stats Stats { get; set; } = new();
    public DownloadDetails Details { get; set; } = new();
    public List<InspectParams> Inspections { get; } = [];
    public Func<InspectParams, Task<TorrentPreview>>? Inspect { get; set; }

    public MediaTools Tools { get; set; } = new() { IsSupported = true, IsReady = true };
    /// <summary>What <c>links.read</c> answers. By default, every line is a file, a torrent or a page.</summary>
    public Func<string, Link[]> ReadLinks { get; set; } = text => [.. Links.Lines(text).Where(Links.HoldsLink).Select(ByName)];
    public Func<string, Task<MediaPreview>>? Video { get; set; }
    public Func<string, Task<PageLinks>>? Page { get; set; }
    /// <summary>Pages that somebody has asked about, for videos or links.</summary>
    public List<string> Pages { get; } = [];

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

    public Task<TResult> QueryAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        object answer = method.Name switch
        {
            "stats.get" => Stats,
            "download.details" => Details,
            "links.read" => ReadLinks(((TextParams)(object)parameters!).Text),
            "media.tools" => Tools,
            "media.install_tools" => Tools = Tools with { Progress = 0.5 },
            "media.remove_tools" => Tools = Tools with { IsReady = false, Tools = [], DownloadSize = 72_000_000 },
            _ => throw new NotSupportedException(method.Name),
        };
        return Task.FromResult((TResult)answer);
    }

    public async Task<TResult> AskAsync<TParams, TResult>(
        Method<TParams, TResult> method, TParams parameters, CancellationToken cancellation)
    {
        switch (parameters)
        {
            case InspectParams torrent:
                Inspections.Add(torrent);
                return Inspect is null ? throw Refusal("unknown method torrent.inspect") : (TResult)(object)await Inspect(torrent);
            case PageParams page when method.Name == Methods.InspectMedia.Name:
                Pages.Add(page.Url);
                return Video is null ? throw Refusal("there is no video on this page", ErrorCodes.NoMedia) : (TResult)(object)await Video(page.Url).WaitAsync(cancellation);
            case PageParams page:
                Pages.Add(page.Url);
                return (TResult)(object)await Page!(page.Url);
            default:
                SlowCalls.Add(method.Name);
                var answer = await CallAsync(method, parameters);
                return answer is null && parameters is RelocateParams { Id: var id, Filename: var name }
                    ? (TResult)(object)(Downloads.Info(id) with { Filename = name ?? $"{id}.iso" })
                    : answer;
        }
    }

    private static Link ByName(string line) => new()
    {
        Url = line,
        Kind = Links.IsTorrent(line) ? LinkKind.Torrent
            : line.Contains("video.test", StringComparison.Ordinal) ? LinkKind.Media
            : line.EndsWith(".html", StringComparison.Ordinal) ? LinkKind.Page
            : LinkKind.File,
    };

    public Task<DownloadInfo> AddAsync(AddRequest request) => CallAsync(Methods.Add, request);

    public Task ShutDownAsync() => CallAsync(Methods.Shutdown, new Empty());

    public void RetryNow() => Retries++;

    public static EngineException Refusal(string message, long code = 0) => new(EngineFailure.Refused, message) { Code = code };
}
