using System.Collections.Specialized;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Protocol.DownloadState;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class MainViewModelTests
{
    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly MainViewModel main;

    public MainViewModelTests() => main = new MainViewModel(engine, shell);

    private ulong[] Ids => [.. main.Visible.Select(download => download.Id)];

    private DownloadViewModel Row(ulong id) => main.Visible.Single(download => download.Id == id);

    [Fact]
    public void A_snapshot_is_shown_newest_first()
    {
        main.Receive(Snapshot([.. Enumerable.Range(1, 300).Select(id => Info((ulong)id, Paused))]));
        Assert.Equal(300, Ids.Length);
        Assert.Equal(Ids.OrderDescending(), Ids);
        Assert.Equal(MainContent.List, main.Content);
    }

    [Fact]
    public void New_downloads_appear_on_top()
    {
        main.Receive(Snapshot(Info(1, Completed), Info(4)));
        main.Receive(new EngineMessage.Added(Info(5)));
        main.Receive(new EngineMessage.Added(Info(2)));
        Assert.Equal([5UL, 4UL, 2UL, 1UL], Ids);
    }

    [Fact]
    public async Task Progress_touches_neither_the_list_nor_the_rest_of_the_row()
    {
        main.Receive(Snapshot(Info(1, Downloading), Info(2, Downloading)));
        var row = Row(1);
        var listChanges = 0;
        var rowChanges = new List<string?>();
        ((INotifyCollectionChanged)main.Visible).CollectionChanged += (_, _) => listChanges++;
        row.PropertyChanged += (_, change) => rowChanges.Add(change.PropertyName);

        for (ulong downloaded = 1; downloaded <= 50; downloaded++)
        {
            main.Receive(new EngineMessage.Updated(Info(1, Downloading, downloaded)));
        }
        Assert.Equal(0, row.Progress);
        await Eventually.True(() => row.Progress == 50);

        Assert.Equal(0, listChanges);
        Assert.Equal([nameof(row.Summary), nameof(row.Progress)], rowChanges);
        Assert.Same(row, Row(1));
    }

    [Fact]
    public async Task Progress_waits_while_nobody_sees_the_window()
    {
        main.Receive(Snapshot(Info(1, Downloading)));
        main.IsVisible = false;
        main.Receive(new EngineMessage.Updated(Info(1, Downloading, 50)));
        await Task.Delay(400, TestContext.Current.CancellationToken);
        Assert.Equal(0, Row(1).Progress);
        main.IsVisible = true;
        Assert.Equal(50, Row(1).Progress);
    }

    [Fact]
    public async Task Late_progress_does_not_undo_a_newer_state()
    {
        main.Receive(Snapshot(Info(1, Downloading), Info(2, Downloading)));
        main.Receive(new EngineMessage.Updated(Info(1, Downloading, 50)));
        main.Receive(new EngineMessage.Updated(Info(2, Downloading, 50)));
        main.Receive(new EngineMessage.Updated(Info(1, Completed, 100)));
        main.Receive(new EngineMessage.Removed(2));
        await Task.Delay(400, TestContext.Current.CancellationToken);
        Assert.Equal(Completed, Row(1).Info.State);
        Assert.Equal([1UL], Ids);
    }

    [Fact]
    public void A_new_snapshot_keeps_surviving_rows()
    {
        main.Receive(Snapshot([.. Enumerable.Range(1, 5).Select(id => Info((ulong)id, Downloading))]));
        var survivor = Row(3);
        var removed = 0;
        ((INotifyCollectionChanged)main.Visible).CollectionChanged +=
            (_, change) => removed += change.OldItems?.Contains(survivor) == true ? 1 : 0;

        main.Receive(Snapshot(Info(1, Paused), Info(3, Completed), Info(6), Info(7)));

        Assert.Equal([7UL, 6UL, 3UL, 1UL], Ids);
        Assert.Same(survivor, Row(3));
        Assert.Equal(Completed, survivor.Info.State);
        Assert.Equal(0, removed);
    }

    [Fact]
    public void Removing_an_unknown_download_is_harmless()
    {
        main.Receive(Snapshot(Info(1), Info(2)));
        main.Receive(new EngineMessage.Removed(9));
        main.Receive(new EngineMessage.Removed(1));
        Assert.Equal([2UL], Ids);
    }

    [Fact]
    public void Filters_follow_the_state()
    {
        main.Receive(Snapshot(Info(1, Downloading), Info(2, Completed), Info(3, Failed)));
        main.Filter = Filter.Active;
        Assert.Equal([1UL], Ids);
        main.Receive(new EngineMessage.Updated(Info(1, Completed)));
        Assert.Empty(Ids);
        Assert.Equal((MainContent.NoMatch, "No active downloads", ""), (main.Content, main.NoMatchTitle, main.NoMatchText));
        main.Filter = Filter.Finished;
        Assert.Equal([3UL, 2UL, 1UL], Ids);
    }

    [Fact]
    public void Every_download_is_either_active_or_finished()
    {
        var all = Enum.GetValues<DownloadState>().Select((state, index) => Info((ulong)index + 1, state)).ToList();
        main.Receive(Snapshot(all));
        main.Filter = Filter.Active;
        var active = Ids;
        main.Filter = Filter.Finished;
        Assert.Equal(all.Select(info => info.Id).OrderDescending(), active.Concat(Ids).OrderDescending());
    }

    [Fact]
    public void Search_ignores_case_and_tells_when_nothing_matches()
    {
        main.Receive(Snapshot(Info(1) with { Filename = "Große Datei.ISO" }, Info(2)));
        main.Search = " datei ";
        Assert.Equal([1UL], Ids);
        main.Search = "nothing";
        Assert.Equal((MainContent.NoMatch, "No results found"), (main.Content, main.NoMatchTitle));
    }

    [Fact]
    public void An_empty_list_resets_filter_and_search()
    {
        main.Receive(Snapshot(Info(1)));
        main.Search = "1";
        main.Filter = Filter.Active;
        main.Receive(new EngineMessage.Removed(1));
        Assert.Equal((MainContent.Empty, Filter.All, ""), (main.Content, main.Filter, main.Search));
        Assert.False(main.HasDownloads);
    }

    [Fact]
    public async Task Shows_a_spinner_only_if_the_engine_takes_long()
    {
        var listening = main.ListenAsync();
        Assert.Equal(MainContent.Blank, main.Content);
        await Eventually.True(() => main.Content == MainContent.Starting);
        main.Receive(Snapshot());
        Assert.Equal(MainContent.Empty, main.Content);
        Assert.False(listening.IsCompleted);
    }

    [Fact]
    public void A_lost_engine_keeps_the_list_and_disables_adding()
    {
        main.Receive(Snapshot(Info(1)));
        Assert.True(main.CanAdd);
        main.Receive(new EngineMessage.Lost("Reconnecting to the download engine…"));
        Assert.Equal((MainContent.List, true, false), (main.Content, main.IsLostWithDownloads, main.CanAdd));
        main.ReconnectIfLost();
        Assert.Equal(1, engine.Retries);
        main.Receive(Snapshot(Info(1)));
        Assert.False(main.IsLostWithDownloads);
        main.ReconnectIfLost();
        Assert.Equal(1, engine.Retries);
    }

    [Fact]
    public void A_stopped_engine_offers_to_start_again()
    {
        main.Receive(Snapshot());
        main.Receive(new EngineMessage.Stopped());
        Assert.Equal(MainContent.Failed, main.Content);
        Assert.Equal(
            ("Download engine stopped", "The download engine was stopped", "Start again"),
            (main.LostTitle, main.LostText, main.LostAction));
    }

    [Fact]
    public void Offers_only_what_is_possible()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        Assert.Equal((false, false, true), (main.CanPauseAll, main.CanResumeAll, main.CanClearFinished));
        main.Receive(new EngineMessage.Added(Info(2, Downloading)));
        main.Receive(new EngineMessage.Added(Info(3, Paused)));
        Assert.Equal((true, true, true), (main.CanPauseAll, main.CanResumeAll, main.CanClearFinished));
    }

    [Theory]
    [InlineData(Downloading, 0, 0)]
    [InlineData(Downloading, 50, 1)]
    [InlineData(Paused, 50, 1)]
    public async Task Cancelling_asks_only_if_data_would_be_lost(DownloadState state, ulong downloaded, int questions)
    {
        main.Receive(Snapshot(Info(1, state, downloaded)));
        await main.RunAsync(Row(1), DownloadCommand.Cancel);
        Assert.Equal((questions, 1 - questions), (shell.Questions.Count, engine.Calls.Count));
    }

    [Theory]
    [InlineData(Completed, 100, 0)]
    [InlineData(Cancelled, 0, 0)]
    [InlineData(Failed, 0, 0)]
    [InlineData(Failed, 50, 1)]
    [InlineData(Paused, 50, 1)]
    public async Task Removing_asks_only_if_data_would_be_lost(DownloadState state, ulong downloaded, int questions)
    {
        main.Receive(Snapshot(Info(1, state, downloaded)));
        shell.Confirms = true;
        await main.RunAsync(Row(1), DownloadCommand.Remove);
        Assert.Equal(questions, shell.Questions.Count);
        Assert.Equal([("download.remove", new RemoveParams(1, false))], engine.Calls);
    }

    [Fact]
    public async Task Deleting_a_file_always_asks()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        await main.RunAsync(Row(1), DownloadCommand.DeleteFile);
        Assert.Empty(engine.Calls);
        shell.Confirms = true;
        await main.RunAsync(Row(1), DownloadCommand.DeleteFile);
        Assert.Equal([("download.remove", new RemoveParams(1, true))], engine.Calls);
        Assert.Contains("1.iso", shell.Questions[0].Text, StringComparison.Ordinal);
    }

    [Fact]
    public async Task Clearing_asks_only_about_downloads_that_can_be_continued()
    {
        main.Receive(Snapshot(Info(1, Completed), Info(2, Failed)));
        await main.ClearFinishedAsync();
        Assert.Empty(shell.Questions);
        main.Receive(new EngineMessage.Added(Info(3, Failed, 50)));
        await main.ClearFinishedAsync();
        Assert.Equal((1, 1), (shell.Questions.Count, engine.Calls.Count));
    }

    [Fact]
    public async Task A_command_that_came_too_late_is_dropped()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        await main.RunAsync(Row(1), DownloadCommand.Pause);
        Assert.Empty(engine.Calls);
    }

    [Fact]
    public async Task Refusals_are_shown()
    {
        main.Receive(Snapshot(Info(1, Downloading)));
        engine.Answer = (_, _) => throw FakeEngine.Refusal("not possible now");
        await main.RunAsync(Row(1), DownloadCommand.Pause);
        Assert.Equal(["Not possible now"], shell.Messages);
    }

    [Fact]
    public async Task Missing_files_are_reported_and_their_folder_opened()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        await main.RunAsync(Row(1), DownloadCommand.Open);
        await main.RunAsync(Row(1), DownloadCommand.ShowInExplorer);
        Assert.Equal(["“1.iso” has been moved or deleted"], shell.Messages);
        Assert.Equal(["folder /downloads"], shell.Opened);
    }

    [Fact]
    public async Task Links_wait_for_the_engine()
    {
        AddViewModel? offered = null;
        shell.WhileAdding = add => { offered = add; return Task.CompletedTask; };
        await main.OpenAddDialogAsync(["https://a.test/1"]);
        Assert.Null(offered);
        main.Receive(Snapshot());
        Assert.Equal("https://a.test/1", offered?.Text);
    }

    [Fact]
    public void Links_join_an_open_dialog()
    {
        AddViewModel? offered = null;
        var closed = new TaskCompletionSource();
        shell.WhileAdding = add => { offered = add; return closed.Task; };
        main.Receive(Snapshot());
        main.Offer("https://a.test/1", "");
        main.Offer("https://a.test/2 https://a.test/1", "");
        Assert.Equal("https://a.test/1\nhttps://a.test/2", offered?.Text);
        main.Offer("no link", "There is no web link in the clipboard");
        Assert.Equal(["There is no web link in the clipboard"], shell.Messages);
        closed.SetResult();
    }

    [Fact]
    public async Task A_dialog_that_failed_does_not_block_the_next_one()
    {
        var shown = 0;
        shell.WhileAdding = _ => shown++ == 0 ? throw new InvalidOperationException() : Task.CompletedTask;
        main.Receive(Snapshot());
        await Assert.ThrowsAsync<InvalidOperationException>(() => main.OpenAddDialogAsync([]));
        await main.OpenAddDialogAsync([]);
        Assert.Equal(2, shown);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task An_added_download_is_revealed_whichever_connection_is_faster(bool eventComesFirst)
    {
        var revealed = 0;
        main.RevealFirst += () => revealed++;
        main.Receive(Snapshot(Info(1, Completed)));
        main.Filter = Filter.Finished;
        engine.Answer = (_, _) => Task.FromResult<object>(Info(2));
        shell.WhileAdding = async add =>
        {
            await add.SubmitAsync();
            if (eventComesFirst)
            {
                main.Receive(new EngineMessage.Added(Info(2)));
            }
        };
        await main.OpenAddDialogAsync(["https://a.test/2"]);
        if (!eventComesFirst)
        {
            Assert.Equal(0, revealed);
            main.Receive(new EngineMessage.Added(Info(2)));
        }
        Assert.Equal((1, Filter.All), (revealed, main.Filter));
        Assert.Equal([2UL, 1UL], Ids);
    }

    [Fact]
    public async Task Quitting_closes_only_once_the_engine_has_stopped()
    {
        engine.Answer = (_, _) => throw FakeEngine.Refusal("no");
        await main.QuitAndStopAsync();
        Assert.False(shell.IsClosed);
        engine.Answer = null;
        await main.QuitAndStopAsync();
        Assert.True(shell.IsClosed);
    }
}
