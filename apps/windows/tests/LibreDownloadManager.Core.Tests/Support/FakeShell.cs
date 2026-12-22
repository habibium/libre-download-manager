using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests.Support;

internal sealed class FakeShell : IShell
{
    public bool Confirms { get; set; }
    public ulong? SpeedLimit { get; set; }
    public Func<AddViewModel, Task> WhileAdding { get; set; } = _ => Task.CompletedTask;

    public List<Question> Questions { get; } = [];
    public List<string> Messages { get; } = [];
    public List<string> Opened { get; } = [];
    public bool IsClosed { get; private set; }

    public Task<bool> ConfirmAsync(Question question)
    {
        Questions.Add(question);
        return Task.FromResult(Confirms);
    }

    public Task<ulong?> AskSpeedLimitAsync(string filename, ulong current) => Task.FromResult(SpeedLimit);
    public Task ShowAddDialogAsync(AddViewModel add) => WhileAdding(add);
    public void ShowMessage(string text, bool isError = true) => Messages.Add(text);
    public void CopyText(string text) => Opened.Add($"copy {text}");
    public void OpenFile(string path) => Opened.Add($"open {path}");
    public void OpenFolder(string path) => Opened.Add($"folder {path}");
    public void SelectInExplorer(string path) => Opened.Add($"select {path}");
    public void Close() => IsClosed = true;
}
