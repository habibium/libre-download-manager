using System.Buffers;
using System.IO.Pipelines;
using System.Text.Json;
using System.Text.Json.Serialization.Metadata;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.Engine;

/// <summary>One connection to the engine. Not safe for concurrent calls.</summary>
public sealed class EngineClient : IAsyncDisposable
{
    private readonly Stream stream;
    private readonly PipeReader reader;
    private long lastId;

    private EngineClient(Stream stream)
    {
        this.stream = stream;
        reader = PipeReader.Create(stream);
    }

    public static async Task<EngineClient> ConnectAsync(string pipe, CancellationToken cancellation = default) =>
        new(await EnginePipe.ConnectAsync(pipe, cancellation).ConfigureAwait(false));

    /// <summary>After an exception other than <see cref="EngineFailure.Refused"/>, the connection is unusable.</summary>
    public async Task<TResult> CallAsync<TParams, TResult>(
        Method<TParams, TResult> method, TParams parameters, CancellationToken cancellation = default)
    {
        var id = ++lastId;
        try
        {
            await stream.WriteAsync(Request(id, method, parameters), cancellation).ConfigureAwait(false);
        }
        catch (Exception error) when (error is IOException or ObjectDisposedException)
        {
            throw EngineException.Disconnected(error);
        }
        var answer = await ReadAsync(cancellation).ConfigureAwait(false);
        if (answer.Id != id)
        {
            throw EngineException.Protocol("response does not match the request");
        }
        if (answer.Error is { } refusal)
        {
            throw new EngineException(EngineFailure.Refused, refusal.Message) { Code = refusal.Code, Known = refusal.Data?.Id };
        }
        return Parse(answer.Result, method.Result);
    }

    /// <summary>
    /// Turns this connection into an event stream. The first message is always a snapshot; another
    /// one replaces everything when this client was too slow. Ends after <see cref="EngineMessage.Stopped"/>.
    /// </summary>
    public async IAsyncEnumerable<EngineMessage> SubscribeAsync(
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancellation = default)
    {
        await CallAsync(Methods.Subscribe, new Empty(), cancellation).ConfigureAwait(false);
        while (true)
        {
            var notification = await ReadAsync(cancellation).ConfigureAwait(false);
            EngineMessage? message = notification.Method switch
            {
                "snapshot" => new EngineMessage.Snapshot(Parse(notification.Params, Wire.Default.Snapshot)),
                "event" => ParseEvent(Parse(notification.Params, Wire.Default.EventParams)),
                "shutdown" => new EngineMessage.Stopped(),
                // From a newer engine.
                _ => null,
            };
            if (message is not null)
            {
                yield return message;
            }
            if (message is EngineMessage.Stopped)
            {
                yield break;
            }
        }
    }

    public async ValueTask DisposeAsync()
    {
        await reader.CompleteAsync().ConfigureAwait(false);
        await stream.DisposeAsync().ConfigureAwait(false);
    }

    private static EngineMessage? ParseEvent(EventParams change) => change.Type switch
    {
        "added" => new EngineMessage.Added(Parse(change.Data, Wire.Default.DownloadInfo)),
        "updated" => new EngineMessage.Updated(Parse(change.Data, Wire.Default.DownloadInfo)),
        "removed" => new EngineMessage.Removed(Parse(change.Data, Wire.Default.UInt64)),
        "settings" => new EngineMessage.SettingsChanged(Parse(change.Data, Wire.Default.Settings)),
        "status" => new EngineMessage.StatusChanged(Parse(change.Data, Wire.Default.EngineStatus)),
        _ => null,
    };

    private static ReadOnlyMemory<byte> Request<TParams, TResult>(
        long id, Method<TParams, TResult> method, TParams parameters)
    {
        var line = new ArrayBufferWriter<byte>();
        using (var json = new Utf8JsonWriter(line))
        {
            json.WriteStartObject();
            json.WriteString("jsonrpc", "2.0");
            json.WriteNumber("id", id);
            json.WriteString("method", method.Name);
            json.WritePropertyName("params");
            JsonSerializer.Serialize(json, parameters, method.Params);
            json.WriteEndObject();
        }
        line.Write("\n"u8);
        return line.WrittenMemory;
    }

    private async Task<Message> ReadAsync(CancellationToken cancellation)
    {
        try
        {
            while (true)
            {
                var read = await reader.ReadAsync(cancellation).ConfigureAwait(false);
                var buffer = read.Buffer;
                if (buffer.PositionOf((byte)'\n') is { } end)
                {
                    var message = Parse(buffer.Slice(0, end));
                    reader.AdvanceTo(buffer.GetPosition(1, end));
                    return message;
                }
                if (read.IsCompleted)
                {
                    throw EngineException.Disconnected();
                }
                reader.AdvanceTo(buffer.Start, buffer.End);
            }
        }
        catch (Exception error) when (error is IOException or ObjectDisposedException)
        {
            throw EngineException.Disconnected(error);
        }
    }

    private static Message Parse(ReadOnlySequence<byte> line)
    {
        var json = new Utf8JsonReader(line);
        try
        {
            return JsonSerializer.Deserialize(ref json, Wire.Default.Message)!;
        }
        catch (JsonException error)
        {
            throw EngineException.Protocol(error.Message, error);
        }
    }

    private static T Parse<T>(JsonElement json, JsonTypeInfo<T> type)
    {
        try
        {
            return json.Deserialize(type) ?? throw EngineException.Protocol("a value is missing");
        }
        catch (Exception error) when (error is JsonException or InvalidOperationException)
        {
            throw EngineException.Protocol(error.Message, error);
        }
    }
}
