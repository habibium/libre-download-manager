using LibreDownloadManager.Core;

namespace LibreDownloadManager;

/// <summary>Characters of the Segoe Fluent Icons font that Segoe MDL2 Assets, the font of Windows 10, has as well.</summary>
public static class Glyphs
{
    public const string Download = "\uE896";
    public const string Search = "\uE721";
    public const string Error = "\uE783";
    public const string Priority = "\uE8D0";
    public const string Server = "\uE774";
    public const string Warning = "\uE7BA";
    public const string Expanded = "\uE70D";
    public const string Collapsed = "\uE76C";
    public const string Queue = "\uE8FD";
    public const string AllTypes = "\uE71C";

    /// <summary>Resuming looks different when it starts over or tries once more.</summary>
    public static string Of(DownloadCommand command, bool isPaused) =>
        command == DownloadCommand.Resume && !isPaused ? "\uE72C" : Of(command);

    public static string Of(DownloadCommand command) => command switch
    {
        DownloadCommand.Open => "\uE8E5",
        DownloadCommand.ShowInExplorer or DownloadCommand.ChooseFolder => "\uE838",
        DownloadCommand.Pause => "\uE769",
        DownloadCommand.Resume => "\uE768",
        DownloadCommand.LimitSpeed => "\uEC4A",
        DownloadCommand.CopyLink => "\uE8C8",
        DownloadCommand.Cancel => "\uE711",
        DownloadCommand.Remove => "\uE738",
        DownloadCommand.StartOver => "\uE72C",
        DownloadCommand.FreeSpace => "\uEDA2",
        DownloadCommand.OpenPage => "\uE774",
        DownloadCommand.GetNewLink or DownloadCommand.EnterNewLink => "\uE71B",
        DownloadCommand.StopWaiting => "\uE711",
        DownloadCommand.ShowVideoPrograms or DownloadCommand.LookForVideo => "\uE714",
        DownloadCommand.EnterLogin => "\uE72E",
        DownloadCommand.ShowProxySettings => "\uE713",
        DownloadCommand.StartNow => "\uE768",
        DownloadCommand.ChangeTime => "\uE823",
        DownloadCommand.MoveUp => "\uE74A",
        DownloadCommand.MoveDown => "\uE74B",
        DownloadCommand.MoveToTop => "\uE898",
        DownloadCommand.MoveToEnd => "\uE896",
        DownloadCommand.Rename => "\uE8AC",
        DownloadCommand.MoveToFolder => "\uE8DE",
        DownloadCommand.Unpack => "\uE7B8",
        DownloadCommand.OpenUnpacked => "\uE838",
        _ => "\uE74D",
    };

    /// <summary>The categories that the engine starts with keep their id. Others have the symbol of a tag.</summary>
    public static string OfCategory(string id) => id switch
    {
        "video" => "\uE714",
        "music" => "\uE8D6",
        "picture" => "\uE8B9",
        "document" => "\uE8A5",
        "program" => "\uECAA",
        "archive" => "\uE7B8",
        _ => "\uE8EC",
    };

    public static string OfSource(bool hasTrouble) => hasTrouble ? Warning : Server;

    public static string OfFolder(bool isExpanded) => isExpanded ? Expanded : Collapsed;
}
