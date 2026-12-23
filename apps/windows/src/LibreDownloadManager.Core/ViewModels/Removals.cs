using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>
/// Removes with a way back. What is removed disappears at once, but the engine only hears about it
/// when the time to undo is over.
/// </summary>
internal sealed class Removals(IEngine engine, IShell shell, DownloadList list)
{
    /// <summary>As long as the window shows a message with a button.</summary>
    private static readonly TimeSpan TimeToUndo = TimeSpan.FromSeconds(8);

    /// <param name="Paused">Were running, and go on after an undo.</param>
    /// <param name="File">Goes to the recycle bin with it.</param>
    private sealed record Removal(ulong[] Ids, ulong[] Paused, string? File);

    private Removal? removal;

    public bool CanUndo => removal is not null;

    public void Remove(IReadOnlyList<DownloadInfo> infos, bool withFile = false)
    {
        if (infos.Count == 0)
        {
            return;
        }
        _ = CommitAsync();
        // Another file would only pile up what has to be deleted later.
        var paused = infos.Where(info => info.State.CanPause && info.State != DownloadState.Seeding)
            .Select(info => info.Id).ToArray();
        var current = new Removal([.. infos.Select(info => info.Id)], paused, withFile ? infos[0].FilePath : null);
        removal = current;
        list.Hide(current.Ids);
        _ = SendAsync(Methods.Pause, paused);

        var what = infos.Count == 1 ? $"“{infos[0].Filename}”" : $"{infos.Count} downloads";
        shell.Show(new Notice($"{what} {(withFile ? "moved to the Recycle Bin" : "removed")}")
        {
            Action = "Undo",
            Run = Undo,
        });
        _ = CommitLaterAsync(current);
    }

    public void Undo()
    {
        if (removal is not { } undone)
        {
            return;
        }
        removal = null;
        shell.Show(null);
        list.Unhide(undone.Ids);
        _ = SendAsync(Methods.Resume, undone.Paused);
    }

    /// <summary>Makes the last removal final. Needs no thread in particular, so it works while the app ends.</summary>
    public async Task CommitAsync()
    {
        if (removal is not { } final)
        {
            return;
        }
        removal = null;
        // Otherwise they would come back until the engine has confirmed.
        foreach (var id in final.Ids)
        {
            list.Remove(id);
        }
        await Task.WhenAll(final.Ids.Select(id =>
            Try(engine.CallAsync(Methods.Remove, new RemoveParams(id, DeleteFile: false))))).ConfigureAwait(false);
        if (final.File is not null && !await shell.MoveToRecycleBinAsync(final.File).ConfigureAwait(false))
        {
            shell.Show(new Notice($"“{Path.GetFileName(final.File)}” is still in its folder", IsError: true));
        }
    }

    private async Task CommitLaterAsync(Removal current)
    {
        await Task.Delay(TimeToUndo);
        if (removal == current)
        {
            await CommitAsync();
        }
    }

    private Task SendAsync(Method<IdParams, DownloadInfo> method, ulong[] ids) =>
        Task.WhenAll(ids.Select(id => Try(engine.CallAsync(method, new IdParams(id)))));

    /// <summary>The state may have changed meanwhile. Then there is nothing left to do.</summary>
    private static async Task Try(Task call)
    {
        try
        {
            await call.ConfigureAwait(false);
        }
        catch (EngineException)
        {
        }
    }
}
