namespace LibreDownloadManager.Core.ViewModels;

/// <param name="Decline">Also what Escape and Enter choose, because accepting deletes something.</param>
public sealed record Question(string Title, string Text, string Accept, string Decline = "Keep");

/// <summary>A short message that goes away by itself.</summary>
public sealed record Notice(string Text, bool IsError = false)
{
    public string? Action { get; init; }
    public Action? Run { get; init; }
}

/// <summary>What the view models ask of the window.</summary>
public interface IShell
{
    Task<bool> ConfirmAsync(Question question);

    /// <summary>Null if the user has changed nothing.</summary>
    Task<ulong?> AskSpeedLimitAsync(string filename, ulong current);

    /// <summary>Null if the user has closed the dialog.</summary>
    Task<string?> PickFolderAsync(string current);

    /// <summary>Returns once the dialog has closed.</summary>
    Task ShowAddDialogAsync(AddViewModel add);

    /// <summary>Null takes the message away.</summary>
    void Show(Notice? notice);

    /// <summary>False if another program is holding the clipboard.</summary>
    bool CopyText(string text);

    void OpenFile(string path);

    /// <summary>With the browser, or whatever else is responsible for this kind of link.</summary>
    void OpenLink(string link);

    void SelectInExplorer(string path);

    /// <summary>Drives in the network and most sticks have none.</summary>
    Task<bool> HasRecycleBinAsync(string folder);

    /// <summary>False if it is still there. May be called on any thread.</summary>
    Task<bool> MoveToRecycleBinAsync(string path);

    void Close();
}

public static class ShellExtensions
{
    public static void Copy(this IShell shell, string text, string done) => shell.Show(shell.CopyText(text)
        ? new Notice(done)
        : new Notice("Another program is using the clipboard. Try again", IsError: true));
}
