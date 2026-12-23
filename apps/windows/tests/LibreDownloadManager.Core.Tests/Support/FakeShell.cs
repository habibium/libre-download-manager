using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests.Support;

internal sealed class FakeShell : IShell
{
    public bool Confirms { get; set; }
    public ulong? SpeedLimit { get; set; }
    public string? Folder { get; set; }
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
