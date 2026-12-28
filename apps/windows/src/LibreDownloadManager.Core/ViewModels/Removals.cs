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

    /// <param name="Paused">Were running or waiting, and do that again after an undo.</param>
    /// <param name="File">Goes to the recycle bin with it.</param>
    private sealed record Removal(ulong[] Ids, DownloadInfo[] Paused, string? File);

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
        var paused = infos.Where(info => info.State.CanPause && info.State != DownloadState.Seeding).ToArray();
        var current = new Removal([.. infos.Select(info => info.Id)], paused, withFile ? infos[0].FilePath : null);
        removal = current;
        list.Hide(current.Ids);
        _ = Task.WhenAll(paused.Select(info => SendAsync(Methods.Pause, new IdParams(info.Id))));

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
        _ = Task.WhenAll(undone.Paused.Select(info => info.State == DownloadState.Queued
            ? QueueAgainAsync(info)
            : SendAsync(Methods.Resume, new IdParams(info.Id))));
    }

    /// <summary>
    /// With the time it had. "Resume" would start it right now, also outside of the hours, and the engine takes what
    /// is paused back into the queue only with a time that is still to come.
    /// </summary>
    private async Task QueueAgainAsync(DownloadInfo info)
    {
        var soon = DateTimeOffset.UtcNow.AddMinutes(1).ToUnixTimeSeconds();
        await SendAsync(Methods.SetStartAt, new StartAtParams(info.Id, soon)).ConfigureAwait(false);
        await SendAsync(Methods.SetStartAt, new StartAtParams(info.Id, info.StartAt)).ConfigureAwait(false);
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
        await Task.WhenAll(final.Ids.Select(
            id => SendAsync(Methods.Remove, new RemoveParams(id, DeleteFile: false)))).ConfigureAwait(false);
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

    /// <summary>The state may have changed meanwhile. Then there is nothing left to do.</summary>
    private async Task SendAsync<TParams, TResult>(Method<TParams, TResult> method, TParams parameters)
    {
        try
        {
            await engine.CallAsync(method, parameters).ConfigureAwait(false);
        }
        catch (EngineException)
        {
        }
    }
}
