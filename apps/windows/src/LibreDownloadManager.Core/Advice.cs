using System.Text.RegularExpressions;

namespace LibreDownloadManager.Core;

/// <summary>
/// What helps against an error. The engine describes the reason in words fit for the user, so this
/// looks for the words that decide what to do next.
/// </summary>
/// <param name="Remedies">The most helpful one first.</param>
public sealed partial record Advice(string Hint, params IReadOnlyList<DownloadCommand> Remedies)
{
    private static readonly Advice SignIn = new(
        "The page may want you to sign in again. Do that in the browser and start the download there.",
        DownloadCommand.OpenPage, DownloadCommand.Resume);
    private static readonly Advice Gone = new(
        "The file has moved or no longer exists. Its page may have a new link.", DownloadCommand.OpenPage, DownloadCommand.Resume);
    private static readonly Advice Busy = new(
        "The server has a problem of its own. Try again later.", DownloadCommand.Resume);
    private static readonly Advice NoSpace = new(
        "The drive is full. What has arrived so far is kept.", DownloadCommand.FreeSpace, DownloadCommand.ChooseFolder, DownloadCommand.Resume);
    private static readonly Advice NoAccess = new(
        "The app cannot save files in this folder.", DownloadCommand.ChooseFolder, DownloadCommand.Resume);
    private static readonly Advice NoFolder = new(
        "Its drive may not be connected. What has arrived so far is kept.", DownloadCommand.Resume, DownloadCommand.ChooseFolder);
    private static readonly Advice Changed = new(
        "The file on the server is not the one that was started, so the download cannot continue.",
        DownloadCommand.StartOver, DownloadCommand.OpenPage);
    private static readonly Advice Damaged = new(
        "The file differs from the published one. It may be damaged or changed. Do not use it.",
        DownloadCommand.StartOver, DownloadCommand.OpenPage);
    private static readonly Advice Unsafe = new(
        "The connection may not be private. Look at the page in the browser and check the date of this computer.",
        DownloadCommand.OpenPage, DownloadCommand.Resume);
    private static readonly Advice NoConnection = new(
        "Check your internet connection. What has arrived so far is kept.", DownloadCommand.Resume, DownloadCommand.OpenPage);
    private static readonly Advice NobodyThere = new(
        "A torrent comes from other people, and one of them has to be online. Try again later.", DownloadCommand.Resume);
    private static readonly Advice AddAgain = new(
        "Remove it, then add its file or magnet link again.", DownloadCommand.Remove);
    private static readonly Advice NoPrograms = new(
        "Videos need programs that are free and come from their projects on GitHub.",
        DownloadCommand.ShowVideoPrograms, DownloadCommand.Resume);
    private static readonly Advice LogIn = new(
        "Open the page in the browser, log in there and use the button of the extension.",
        DownloadCommand.OpenPage, DownloadCommand.Resume);
    private static readonly Advice Later = new(
        "Sites hold back whoever asks too often. Try again later.", DownloadCommand.Resume, DownloadCommand.OpenPage);
    private static readonly Advice NotPlayable = new(
        "Open the page in the browser to see whether it plays there.", DownloadCommand.OpenPage, DownloadCommand.Resume);
    private static readonly Advice NoProxy = new(
        "The settings say which proxy is used, and with which name and password.",
        DownloadCommand.ShowProxySettings, DownloadCommand.Resume);
    private static readonly Advice WrongLogin = new(
        "The server gives this file only to people it knows. Your name and password are kept for the next time.",
        DownloadCommand.EnterLogin, DownloadCommand.Resume, DownloadCommand.OpenPage);
    private static readonly Advice OpenToAll = new(
        "Others could read the password on the way. The site may have a link that begins with https:// or ftps://.",
        DownloadCommand.EnterNewLink, DownloadCommand.OpenPage);
    private static readonly Advice Unknown = new("", DownloadCommand.Resume);

    /// <summary>The engine says itself when this is the reason.</summary>
    public static readonly Advice NewLink = new(
        "Links like this one work for a while only. With a new one, the download goes on where it was.",
        DownloadCommand.GetNewLink, DownloadCommand.EnterNewLink, DownloadCommand.Resume);

    private static readonly (string[] Words, Advice Advice)[] Reasons =
    [
        (["checksum", "does not match", "damaged"], Damaged),
        (["proxy"], NoProxy),
        (["name or password", "name and a password"], WrongLogin),
        (["over a secure connection"], OpenToAll),
        (["programs for videos", "needs ffmpeg"], NoPrograms),
        (["log in", "logged in", "a login", "only accounts"], LogIn),
        (["no video", "this video", "not live"], NotPlayable),
        (["too many requests"], Later),
        (["nobody who", "nobody is there"], NobodyThere),
        (["torrent file is gone"], AddAgain),
        (["disk is full", "not enough space", "no space left", "quota"], NoSpace),
        (["folder is not available"], NoFolder),
        (["no permission", "access is denied", "read-only", "write protected", "cannot find the path"], NoAccess),
        (["web page instead"], SignIn),
        (["different file", "keeps changing"], Changed),
        (["certificate"], Unsafe),
        (["cannot find the server", "cannot connect", "no response", "connection lost", "does not respond"], NoConnection),
    ];

    public static Advice On(string error)
    {
        if (Answer().Match(error) is { Success: true } answer)
        {
            switch (int.Parse(answer.Groups[1].ValueSpan, provider: null))
            {
                case 401:
                    return WrongLogin;
                case 403:
                    return SignIn;
                case 407:
                    return NoProxy;
                case 404 or 410:
                    return Gone;
                case 429 or >= 500:
                    return Busy;
            }
        }
        var reason = Reasons.FirstOrDefault(
            reason => reason.Words.Any(word => error.Contains(word, StringComparison.OrdinalIgnoreCase)));
        return reason.Advice ?? Unknown;
    }

    [GeneratedRegex(@"server answered (\d{3})")]
    private static partial Regex Answer();
}
