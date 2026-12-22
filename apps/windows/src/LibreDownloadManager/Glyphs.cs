using LibreDownloadManager.Core;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager;

/// <summary>Characters of the Segoe Fluent Icons font.</summary>
public static class Glyphs
{
    public const string More = "\uE712";
    public const string Download = "\uE896";
    public const string Search = "\uE721";
    public const string Error = "\uE783";

    public static string Of(FileKind kind) => kind switch
    {
        FileKind.Document => "\uE8A5",
        FileKind.Picture => "\uE91B",
        FileKind.Audio => "\uE8D6",
        FileKind.Video => "\uE714",
        FileKind.Archive => "\uF012",
        FileKind.Program => "\uECAA",
        FileKind.DiskImage => "\uE958",
        _ => "\uE7C3",
    };

    /// <summary>Resuming looks different when it starts over or tries once more.</summary>
    public static string Of(DownloadCommand command, bool isPaused) =>
        command == DownloadCommand.Resume && !isPaused ? "\uE72C" : Of(command);

    public static string Of(DownloadCommand command) => command switch
    {
        DownloadCommand.Open => "\uE8E5",
        DownloadCommand.ShowInExplorer => "\uE838",
        DownloadCommand.Pause => "\uE769",
        DownloadCommand.Resume => "\uE768",
        DownloadCommand.LimitSpeed => "\uEC4A",
        DownloadCommand.CopyLink => "\uE8C8",
        DownloadCommand.Cancel => "\uE711",
        DownloadCommand.Remove => "\uE738",
        _ => "\uE74D",
    };
}
