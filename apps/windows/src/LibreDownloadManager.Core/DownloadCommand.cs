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
}
