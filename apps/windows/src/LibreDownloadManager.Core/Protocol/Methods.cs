using System.Text.Json.Serialization.Metadata;

namespace LibreDownloadManager.Core.Protocol;

public sealed record Method<TParams, TResult>(
    string Name, JsonTypeInfo<TParams> Params, JsonTypeInfo<TResult> Result);

/// <summary>The list in <c>crates/ldm-ipc/src/protocol.rs</c>, as far as the app needs it.</summary>
public static class Methods
{
    public const uint ProtocolVersion = 1;

    private static readonly Wire Json = Wire.Default;

    public static readonly Method<Empty, EngineInfo> Info = new("engine.info", Json.Empty, Json.EngineInfo);
    public static readonly Method<Empty, Empty> Shutdown = new("engine.shutdown", Json.Empty, Json.Empty);

    public static readonly Method<AddRequest, DownloadInfo> Add = new("download.add", Json.AddRequest, Json.DownloadInfo);
    public static readonly Method<IdParams, DownloadInfo> Pause = new("download.pause", Json.IdParams, Json.DownloadInfo);
    public static readonly Method<IdParams, DownloadInfo> Resume = new("download.resume", Json.IdParams, Json.DownloadInfo);
    public static readonly Method<IdParams, DownloadInfo> Cancel = new("download.cancel", Json.IdParams, Json.DownloadInfo);
    public static readonly Method<RemoveParams, Empty> Remove = new("download.remove", Json.RemoveParams, Json.Empty);
    public static readonly Method<SpeedLimitParams, DownloadInfo> SetSpeedLimit =
        new("download.set_speed_limit", Json.SpeedLimitParams, Json.DownloadInfo);
    public static readonly Method<Empty, Empty> PauseAll = new("download.pause_all", Json.Empty, Json.Empty);
    public static readonly Method<Empty, Empty> ResumeAll = new("download.resume_all", Json.Empty, Json.Empty);
    public static readonly Method<Empty, Empty> ClearFinished = new("download.clear_finished", Json.Empty, Json.Empty);

    public static readonly Method<SettingsPatch, Settings> UpdateSettings =
        new("settings.update", Json.SettingsPatch, Json.Settings);

    public static readonly Method<Empty, Empty> Subscribe = new("events.subscribe", Json.Empty, Json.Empty);
}
