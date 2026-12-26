using System.Text.Json.Serialization.Metadata;

namespace LibreDownloadManager.Core.Protocol;

public sealed record Method<TParams, TResult>(
    string Name, JsonTypeInfo<TParams> Params, JsonTypeInfo<TResult> Result);

/// <summary>The list in <c>crates/ldm-ipc/src/protocol.rs</c>, as far as the app needs it.</summary>
public static class Methods
{
    public const uint ProtocolVersion = 3;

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
    public static readonly Method<PriorityParams, DownloadInfo> SetPriority =
        new("download.set_priority", Json.PriorityParams, Json.DownloadInfo);
    public static readonly Method<IdParams, DownloadDetails> Details = new("download.details", Json.IdParams, Json.DownloadDetails);
    public static readonly Method<SelectFilesParams, DownloadInfo> SelectFiles =
        new("download.select_files", Json.SelectFilesParams, Json.DownloadInfo);
    public static readonly Method<InspectParams, TorrentPreview> InspectTorrent =
        new("torrent.inspect", Json.InspectParams, Json.TorrentPreview);
    public static readonly Method<MoveParams, DownloadInfo> Move = new("download.move", Json.MoveParams, Json.DownloadInfo);
    public static readonly Method<StartAtParams, DownloadInfo> SetStartAt =
        new("download.start_at", Json.StartAtParams, Json.DownloadInfo);
    public static readonly Method<RelocateParams, DownloadInfo> Relocate =
        new("download.relocate", Json.RelocateParams, Json.DownloadInfo);
    public static readonly Method<RenewParams, DownloadInfo> Renew = new("download.renew", Json.RenewParams, Json.DownloadInfo);
    public static readonly Method<AwaitLinkParams, DownloadInfo> AwaitLink =
        new("download.await_link", Json.AwaitLinkParams, Json.DownloadInfo);
    public static readonly Method<IdParams, DownloadInfo> Unpack = new("download.unpack", Json.IdParams, Json.DownloadInfo);

    public static readonly Method<TextParams, Link[]> ReadLinks = new("links.read", Json.TextParams, Json.LinkArray);
    public static readonly Method<PageParams, PageLinks> PageLinks = new("page.links", Json.PageParams, Json.PageLinks);
    public static readonly Method<PageParams, MediaPreview> InspectMedia =
        new("media.inspect", Json.PageParams, Json.MediaPreview);
    public static readonly Method<Empty, MediaTools> MediaTools = new("media.tools", Json.Empty, Json.MediaTools);
    public static readonly Method<Empty, MediaTools> InstallMediaTools = new("media.install_tools", Json.Empty, Json.MediaTools);
    public static readonly Method<Empty, MediaTools> RemoveMediaTools = new("media.remove_tools", Json.Empty, Json.MediaTools);

    public static readonly Method<Empty, Login[]> Logins = new("logins.list", Json.Empty, Json.LoginArray);
    public static readonly Method<LoginParams, Login[]> SetLogin = new("logins.set", Json.LoginParams, Json.LoginArray);
    public static readonly Method<HostParams, Login[]> RemoveLogin = new("logins.remove", Json.HostParams, Json.LoginArray);

    public static readonly Method<WhenDoneParams, EngineStatus> SetWhenDone =
        new("engine.when_done", Json.WhenDoneParams, Json.EngineStatus);
    public static readonly Method<Empty, Stats> Stats = new("stats.get", Json.Empty, Json.Stats);
    public static readonly Method<Empty, Empty> PauseAll = new("download.pause_all", Json.Empty, Json.Empty);
    public static readonly Method<Empty, Empty> ResumeAll = new("download.resume_all", Json.Empty, Json.Empty);

    public static readonly Method<SettingsPatch, Settings> UpdateSettings =
        new("settings.update", Json.SettingsPatch, Json.Settings);

    public static readonly Method<Empty, Empty> Subscribe = new("events.subscribe", Json.Empty, Json.Empty);
}
