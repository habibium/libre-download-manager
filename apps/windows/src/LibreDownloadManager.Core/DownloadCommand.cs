namespace LibreDownloadManager.Core;

/// <summary>What the user can do with a download.</summary>
public enum DownloadCommand
{
    Open,
    ShowInExplorer,
    Pause,
    /// <summary>Also retries what has failed and starts what was cancelled again.</summary>
    Resume,
    LimitSpeed,
    CopyLink,
    Cancel,
    Remove,
    /// <summary>Moves the file to the recycle bin.</summary>
    DeleteFile,

    // What helps after a failure, see Advice.

    /// <summary>Forgets what has arrived so far.</summary>
    StartOver,
    ChooseFolder,
    FreeSpace,
    /// <summary>The browser signs in or finds the new address, and hands the download over again.</summary>
    OpenPage,
    /// <summary>Opens the page and waits for the click on the link there.</summary>
    GetNewLink,
    EnterNewLink,
    /// <summary>The next download from the browser is a new one again.</summary>
    StopWaiting,
    ShowVideoPrograms,
    /// <summary>Saves a name and password for the server, and tries again.</summary>
    EnterLogin,
    ShowProxySettings,

    // Plans and the queue.

    /// <summary>Before its time.</summary>
    StartNow,
    ChangeTime,
    MoveToTop,
    MoveUp,
    MoveDown,
    MoveToEnd,

    // The file.

    Rename,
    MoveToFolder,
    Unpack,
    OpenUnpacked,
    /// <summary>The file is a web page, which may have been meant for its video.</summary>
    LookForVideo,
}
