using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Either a command, or a priority to choose.</summary>
public sealed record MenuEntry(string Label, DownloadCommand? Command = null, Priority? Priority = null)
{
    /// <summary>A priority that all chosen downloads have.</summary>
    public bool IsChecked { get; init; }
}

/// <param name="Title">Null if the entries belong into the menu itself, and else that of a menu within it.</param>
public sealed record MenuGroup(string? Title, IReadOnlyList<MenuEntry> Entries);

/// <summary>What the menu offers for one or several downloads, in groups to be separated by lines.</summary>
public static class DownloadMenu
{
    private static readonly Priority[] Priorities = [Priority.High, Priority.Normal, Priority.Low];

    public static IReadOnlyList<MenuGroup> For(IReadOnlyList<DownloadViewModel> downloads) => downloads switch
    {
        [] => [],
        [var download] => Groups(
            Commands(
                download, DownloadCommand.Open, DownloadCommand.ShowInExplorer, DownloadCommand.OpenUnpacked,
                DownloadCommand.Unpack, DownloadCommand.LookForVideo, DownloadCommand.GetNewLink,
                DownloadCommand.StopWaiting, DownloadCommand.StartNow, DownloadCommand.Pause, DownloadCommand.Resume,
                DownloadCommand.StartOver, DownloadCommand.EnterNewLink, DownloadCommand.ChangeTime,
                DownloadCommand.LimitSpeed),
            PriorityOf(downloads),
            QueueOf(downloads),
            Commands(download, DownloadCommand.Rename, DownloadCommand.MoveToFolder, DownloadCommand.CopyLink),
            Commands(download, DownloadCommand.Cancel, DownloadCommand.Remove, DownloadCommand.DeleteFile)),
        _ => Groups(
            new(null, [.. new[]
            {
                new MenuEntry("Pause", DownloadCommand.Pause),
                new MenuEntry("Resume", DownloadCommand.Resume),
            }.Where(entry => downloads.Any(download => download.Allows(entry.Command!.Value)))]),
            PriorityOf(downloads),
            QueueOf(downloads),
            new(null, [new("Move to folder…", DownloadCommand.MoveToFolder), new("Copy links", DownloadCommand.CopyLink)]),
            new(null, [new("Remove from list", DownloadCommand.Remove)])),
    };

    public static string NameOf(Priority priority) => priority switch
    {
        Priority.High => "High",
        Priority.Low => "Low",
        _ => "Normal",
    };

    private static MenuGroup[] Groups(params ReadOnlySpan<MenuGroup> groups) =>
        [.. groups.ToArray().Where(group => group.Entries.Count > 0)];

    private static MenuGroup Commands(DownloadViewModel download, params IEnumerable<DownloadCommand> commands) => new(
        null, [.. commands.Where(download.Allows).Select(command => new MenuEntry(download.LabelOf(command), command))]);

    private static MenuGroup QueueOf(IReadOnlyList<DownloadViewModel> downloads) => new(
        "Place in the queue", !downloads.All(download => download.Allows(DownloadCommand.MoveUp)) ? [] :
        [
            .. new[] { DownloadCommand.MoveToTop, DownloadCommand.MoveUp, DownloadCommand.MoveDown, DownloadCommand.MoveToEnd }
                .Select(command => new MenuEntry(downloads[0].LabelOf(command), command)),
        ]);

    private static MenuGroup PriorityOf(IReadOnlyList<DownloadViewModel> downloads) => new(
        "Priority", downloads.All(download => download.Info.State.HasFile) ? [] :
        [
            .. Priorities.Select(priority => new MenuEntry(NameOf(priority), Priority: priority)
            {
                IsChecked = downloads.All(download => download.Info.Priority == priority),
            }),
        ]);
}
