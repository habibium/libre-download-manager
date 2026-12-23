using LibreDownloadManager.Core;

namespace LibreDownloadManager;

/// <summary>Characters of the Segoe Fluent Icons font.</summary>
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
        _ => "\uE74D",
    };

    public static string OfSource(bool hasTrouble) => hasTrouble ? Warning : Server;

    public static string OfFolder(bool isExpanded) => isExpanded ? Expanded : Collapsed;
}
