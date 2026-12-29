namespace LibreDownloadManager.Core.ViewModels;

/// <param name="Decline">Also what Escape and Enter choose, because accepting deletes something.</param>
public sealed record Question(string Title, string Text, string Accept, string Decline = "Keep");

/// <param name="Problem">Says why a text is not acceptable, or null.</param>
public sealed record TextQuestion(string Title, string Label, string Text, string Accept, Func<string, string?> Problem)
{
    /// <summary>What is typed over at once, such as a name without its ending.</summary>
    public int SelectedLength { get; init; } = Text.Length;
    public string Placeholder { get; init; } = "";
    public string Hint { get; init; } = "";
    /// <summary>A link, which has the same direction in every language.</summary>
    public bool IsLink { get; init; }
}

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
    Task<string?> AskTextAsync(TextQuestion question);

    /// <summary>False if the user has changed nothing.</summary>
    Task<bool> AskMomentAsync(string filename, MomentViewModel moment);

    /// <summary>Null if the user has closed the dialog.</summary>
    Task<string?> PickFolderAsync(string current);

    /// <summary>Null if the user has closed the dialog.</summary>
    Task<string?> PickProgramAsync();

    /// <summary>Returns once the dialog has closed.</summary>
    Task ShowAddDialogAsync(AddViewModel add);

    /// <summary>Returns once the dialog has closed.</summary>
    Task ShowPageLinksAsync(PageLinksViewModel links);

    /// <summary>False if the user has closed the dialog.</summary>
    Task<bool> EditCategoryAsync(CategoryDraft category);

    /// <summary>False if the user has closed the dialog.</summary>
    Task<bool> EditLoginAsync(LoginDraft login);

    /// <summary>Opens the settings at the programs for videos.</summary>
    void ShowVideoPrograms();

    /// <summary>Opens the settings at the proxy.</summary>
    void ShowProxySettings();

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
