using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A program for videos, with its version or what is wrong with it.</summary>
public sealed record ToolRow(string Name, string Description);

/// <summary>The programs that fetch videos. Nothing is fetched unless the user asks for it.</summary>
public sealed class MediaToolsViewModel(IEngine engine, TimeProvider? clock = null) : Observable
{
    private static readonly TimeSpan Interval = TimeSpan.FromSeconds(1);

    private readonly TimeProvider clock = clock ?? TimeProvider.System;
    private MediaTools? tools;
    private string problem = "";
    private bool isAsked;
    private bool isFollowing;
    private bool isClosed;

    /// <summary>Something that was missing has just arrived.</summary>
    public event Action? Arrived;

    public ObservableCollection<ToolRow> Rows { get; } = [];

    /// <summary>False until the engine has answered.</summary>
    public bool IsKnown => tools is not null;
    public bool IsReady => tools?.IsReady == true;
    public bool IsInstalling => isAsked || tools?.Progress is not null;
    /// <summary>In percent.</summary>
    public double Progress => (tools?.Progress ?? 0) * 100;
    public string ProgressText => $"Getting the programs, {Format.Percent(tools?.Progress ?? 0)}";

    public string Problem => problem.Length > 0 ? problem : tools?.Error is { } error ? Format.Sentence(error) : "";
    public bool HasProblem => Problem.Length > 0 && !IsInstalling;

    /// <summary>Something is missing or old.</summary>
    public bool CanInstall => tools is { IsSupported: true, DownloadSize: > 0 } && !IsInstalling;
    public string InstallLabel =>
        $"{Missing.Count switch { 0 => "Update", 1 => "Get it", _ => "Get them" }} ({Format.Size(tools?.DownloadSize ?? 0)})";

    /// <summary>Videos work, but not as well as they could.</summary>
    public bool OffersMore => IsReady && Missing.Count > 0 && (CanInstall || IsInstalling);

    /// <summary>"FFmpeg is missing. Without it, many videos come in a low quality only."</summary>
    private string Improvement => string.Join(' ', new[]
    {
        $"{Enumerate(Missing.Select(tool => tool.Name))} {(Missing.Count == 1 ? "is" : "are")} missing.",
        Missing.Count > 0 && Missing[0].Note is { Length: > 0 } note ? $"{note.TrimEnd('.')}." : "",
    }).TrimEnd();

    /// <summary>What to say next to the button, or empty.</summary>
    public string Message => !IsKnown ? "" : !IsReady ? Invitation : OffersMore ? Improvement : "";
    public bool HasMessage => Message.Length > 0;

    private IReadOnlyList<MediaTool> Missing => [.. (tools?.Tools ?? []).Where(tool => tool.Origin == ToolOrigin.Missing)];
    /// <summary>Only what the engine has fetched itself.</summary>
    public bool CanRemove => tools?.Tools.Any(tool => tool.Origin == ToolOrigin.Own) == true && !IsInstalling;

    /// <summary>"Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB)."</summary>
    public string Invitation
    {
        get
        {
            if (tools is { IsSupported: false })
            {
                return "This computer cannot run the programs that videos need.";
            }
            var missing = Missing;
            var size = tools is { DownloadSize: > 0 } ? $" ({Format.Size(tools.DownloadSize)})" : "";
            return Format.Unbroken(missing switch
            {
                [] => $"Videos need programs that are missing. They are free and come from their projects on GitHub{size}.",
                [var one] => $"Videos need {one.Name}. It is free and comes from its project on GitHub{size}.",
                _ => $"Videos need {Enumerate(missing.Select(tool => tool.Name))}. "
                    + $"{(missing.Count == 2 ? "Both" : "All")} are free and come from their projects on GitHub{size}.",
            });
        }
    }

    /// <summary>"yt-dlp, FFmpeg and QuickJS"</summary>
    private static string Enumerate(IEnumerable<string> names) => names.ToList() switch
    {
        [] => "",
        [var one] => one,
        [.. var first, var last] => $"{string.Join(", ", first)} and {last}",
    };

    public Task LoadAsync() => AskAsync(Methods.MediaTools);

    public async Task InstallAsync()
    {
        isAsked = true;
        Refresh();
        await AskAsync(Methods.InstallMediaTools);
        isAsked = false;
        Refresh();
    }

    public Task RemoveAsync() => AskAsync(Methods.RemoveMediaTools);

    /// <summary>Nobody looks any more. What the engine is fetching goes on.</summary>
    public void Close() => isClosed = true;

    private async Task AskAsync(Method<Empty, MediaTools> method)
    {
        try
        {
            Show(await engine.QueryAsync(method, new Empty()));
        }
        catch (EngineException error)
        {
            problem = error.Message;
            Refresh();
        }
    }

    internal void Show(MediaTools answer)
    {
        var before = tools is null ? int.MinValue : Missing.Count;
        tools = answer;
        problem = "";
        Rows.Clear();
        foreach (var tool in answer.Tools)
        {
            Rows.Add(new ToolRow(
                tool.Version is { Length: > 0 } version ? $"{tool.Name} {version}" : tool.Name, Describe(tool)));
        }
        Refresh();
        if (IsReady && Missing.Count < before)
        {
            Arrived?.Invoke();
        }
        if (answer.Progress is not null && !isFollowing)
        {
            _ = FollowAsync();
        }
    }

    private async Task FollowAsync()
    {
        isFollowing = true;
        try
        {
            while (!isClosed && tools?.Progress is not null && problem.Length == 0)
            {
                await Task.Delay(Interval, clock);
                await LoadAsync();
            }
        }
        finally
        {
            isFollowing = false;
        }
    }

    private static string Describe(MediaTool tool)
    {
        var origin = tool.Origin switch
        {
            ToolOrigin.Missing => tool.IsRequired ? "Missing" : "Missing, but not always needed",
            ToolOrigin.System => "Installed on this computer",
            ToolOrigin.Bundled => "Part of this app",
            _ => "",
        };
        return string.Join(" · ", new[] { Format.Sentence(tool.Purpose), origin, Format.Sentence(tool.Note ?? "") }
            .Where(part => part.Length > 0));
    }

    private void Refresh()
    {
        foreach (var name in (ReadOnlySpan<string>)
        [
            nameof(IsKnown), nameof(IsReady), nameof(IsInstalling), nameof(Progress), nameof(ProgressText), nameof(Problem),
            nameof(HasProblem), nameof(CanInstall), nameof(InstallLabel), nameof(CanRemove), nameof(Invitation), nameof(OffersMore),
            nameof(Message), nameof(HasMessage),
        ])
        {
            Notify(name);
        }
    }
}
