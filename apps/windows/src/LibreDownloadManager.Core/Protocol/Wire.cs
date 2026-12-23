using System.Text.Json;
using System.Text.Json.Serialization;

namespace LibreDownloadManager.Core.Protocol;

[JsonSourceGenerationOptions(
    PropertyNamingPolicy = JsonKnownNamingPolicy.SnakeCaseLower,
    DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    IgnoreReadOnlyProperties = true)]
[JsonSerializable(typeof(Message))]
[JsonSerializable(typeof(EventParams))]
[JsonSerializable(typeof(Empty))]
[JsonSerializable(typeof(EngineInfo))]
[JsonSerializable(typeof(AddRequest))]
[JsonSerializable(typeof(DownloadInfo))]
[JsonSerializable(typeof(IdParams))]
[JsonSerializable(typeof(RemoveParams))]
[JsonSerializable(typeof(SpeedLimitParams))]
[JsonSerializable(typeof(PriorityParams))]
[JsonSerializable(typeof(SelectFilesParams))]
[JsonSerializable(typeof(InspectParams))]
[JsonSerializable(typeof(DownloadDetails))]
[JsonSerializable(typeof(TorrentPreview))]
[JsonSerializable(typeof(Stats))]
[JsonSerializable(typeof(string[]))]
[JsonSerializable(typeof(Settings))]
[JsonSerializable(typeof(SettingsPatch))]
[JsonSerializable(typeof(Snapshot))]
internal sealed partial class Wire : JsonSerializerContext;

/// <summary>An answer or a notification.</summary>
internal sealed record Message
{
    public long? Id { get; init; }
    public string? Method { get; init; }
    public JsonElement Params { get; init; }
    public JsonElement Result { get; init; }
    public RpcError? Error { get; init; }
}

internal sealed record EventParams(string Type, JsonElement Data);
