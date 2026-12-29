using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests.Support;

internal sealed class FakeShell : IShell
{
    public bool Confirms { get; set; }
    public ulong? SpeedLimit { get; set; }
    public string? Folder { get; set; }
    public string? Program { get; set; }
    /// <summary>What the user types for a question. Null closes the dialog.</summary>
    public Func<TextQuestion, string?> Text { get; set; } = _ => null;
    public Action<MomentViewModel>? Moment { get; set; }
    public Action<CategoryDraft>? Category { get; set; }
    public Action<LoginDraft>? Login { get; set; }
    public Func<PageLinksViewModel, Task> WhileChoosingLinks { get; set; } = _ => Task.CompletedTask;
    public Func<AddViewModel, Task> WhileAdding { get; set; } = _ => Task.CompletedTask;

    public List<Question> Questions { get; } = [];
    public List<Notice?> Notices { get; } = [];
    public IEnumerable<string> Messages => Notices.OfType<Notice>().Select(notice => notice.Text);
    public List<string> Opened { get; } = [];
    public List<string> Recycled { get; } = [];
    public bool IsClosed { get; private set; }

    public Task<bool> ConfirmAsync(Question question)
    {
        Questions.Add(question);
        return Task.FromResult(Confirms);
    }

    public Task<ulong?> AskSpeedLimitAsync(string filename, ulong current) => Task.FromResult(SpeedLimit);
    public Task<string?> PickFolderAsync(string current) => Task.FromResult(Folder);
    public Task<string?> AskTextAsync(TextQuestion question) => Task.FromResult(Text(question));

    public Task<bool> AskMomentAsync(string filename, MomentViewModel moment) => Fill(Moment, moment);
    public Task<bool> EditCategoryAsync(CategoryDraft category) => Fill(Category, category);
    public Task<bool> EditLoginAsync(LoginDraft login) => Fill(Login, login);
    public Task<string?> PickProgramAsync() => Task.FromResult(Program);
    public Task ShowPageLinksAsync(PageLinksViewModel page) => WhileChoosingLinks(page);
    public void ShowVideoPrograms() => Opened.Add("video programs");
    public void ShowProxySettings() => Opened.Add("proxy settings");

    private static Task<bool> Fill<T>(Action<T>? fill, T draft)
    {
        fill?.Invoke(draft);
        return Task.FromResult(fill is not null);
    }

    public Task ShowAddDialogAsync(AddViewModel add) => WhileAdding(add);
    public void Show(Notice? notice) => Notices.Add(notice);
    public bool IsClipboardFree { get; set; } = true;

    public bool CopyText(string text)
    {
        if (IsClipboardFree)
        {
            Opened.Add($"copy {text}");
        }
        return IsClipboardFree;
    }

    public void OpenFile(string path) => Opened.Add($"open {path}");
    public void OpenLink(string link) => Opened.Add($"link {link}");
    public void SelectInExplorer(string path) => Opened.Add($"select {path}");

    public bool HasRecycleBin { get; set; } = true;

    public Task<bool> HasRecycleBinAsync(string folder) => Task.FromResult(HasRecycleBin);

    public Task<bool> MoveToRecycleBinAsync(string path)
    {
        Recycled.Add(path);
        return Task.FromResult(true);
    }

    public void Close() => IsClosed = true;
}
