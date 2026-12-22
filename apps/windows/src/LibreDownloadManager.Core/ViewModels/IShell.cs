namespace LibreDownloadManager.Core.ViewModels;

/// <param name="Decline">Also what Escape and Enter choose, because accepting deletes something.</param>
public sealed record Question(string Title, string Text, string Accept, string Decline = "Keep");

/// <summary>What the view models ask of the window.</summary>
public interface IShell
{
    Task<bool> ConfirmAsync(Question question);

    /// <summary>Null if the user has changed nothing.</summary>
    Task<ulong?> AskSpeedLimitAsync(string filename, ulong current);

    /// <summary>Returns once the dialog has closed.</summary>
    Task ShowAddDialogAsync(AddViewModel add);

    void ShowMessage(string text, bool isError = true);

    void CopyText(string text);

    void OpenFile(string path);

    void OpenFolder(string path);

    void SelectInExplorer(string path);

    void Close();
}
