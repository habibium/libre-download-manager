using System.Collections.Specialized;
using LibreDownloadManager.Core.Engine;
using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Protocol.DownloadState;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public sealed class MainViewModelTests : IDisposable
{
    private readonly FakeEngine engine = new();
    private readonly FakeShell shell = new();
    private readonly string folder = Directory.CreateTempSubdirectory("ldm-").FullName;
    private readonly AppMemory memory;
    private readonly MainViewModel main;

    public MainViewModelTests()
    {
        memory = AppMemory.Open(folder);
        main = new MainViewModel(engine, shell, memory, _ => new Drive("C:", 1_000_000_000));
    }

    public void Dispose() => Directory.Delete(folder, recursive: true);

    private ulong[] Ids => [.. main.List.Visible.Select(download => download.Id)];

    private DownloadViewModel Row(ulong id) => main.List.Visible.Single(download => download.Id == id);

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
        ((INotifyCollectionChanged)main.List.Visible).CollectionChanged += (_, _) => listChanges++;
        row.PropertyChanged += (_, change) => rowChanges.Add(change.PropertyName);

        for (ulong downloaded = 1; downloaded <= 50; downloaded++)
        {
            main.Receive(new EngineMessage.Updated(Info(1, Downloading, downloaded)));
        }
        Assert.Equal(0, row.Progress);
        await Eventually.True(() => row.Progress == 50);

        Assert.Equal(0, listChanges);
        Assert.Equal(
            [nameof(row.Summary), nameof(row.Spoken), nameof(row.Progress), nameof(row.Percent), nameof(row.Info)], rowChanges);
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
        ((INotifyCollectionChanged)main.List.Visible).CollectionChanged +=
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
        main.List.Filter = Filter.Active;
        Assert.Equal([1UL], Ids);
        main.Receive(new EngineMessage.Updated(Info(1, Completed)));
        Assert.Empty(Ids);
        Assert.Equal((MainContent.NoMatch, "Nothing is running"), (main.Content, main.NoMatchTitle));
        main.List.Filter = Filter.Finished;
        Assert.Equal([3UL, 2UL, 1UL], Ids);
    }

    [Fact]
    public void Every_download_is_either_active_or_finished()
    {
        var all = Enum.GetValues<DownloadState>().Select((state, index) => Info((ulong)index + 1, state)).ToList();
        main.Receive(Snapshot(all));
        main.List.Filter = Filter.Active;
        var active = Ids;
        main.List.Filter = Filter.Finished;
        Assert.Equal(all.Select(info => info.Id).OrderDescending(), active.Concat(Ids).OrderDescending());
    }

    [Fact]
    public void Search_ignores_case_and_tells_when_nothing_matches()
    {
        main.Receive(Snapshot(Info(1) with { Filename = "Große Datei.ISO" }, Info(2)));
        main.List.Search = " datei ";
        Assert.Equal([1UL], Ids);
        main.List.Search = "nothing";
        Assert.Equal((MainContent.NoMatch, "No results found"), (main.Content, main.NoMatchTitle));
    }

    [Fact]
    public void An_empty_list_resets_filter_and_search()
    {
        main.Receive(Snapshot(Info(1)));
        main.List.Search = "1";
        main.List.Filter = Filter.Active;
        main.Receive(new EngineMessage.Removed(1));
        Assert.Equal((MainContent.Empty, Filter.All, ""), (main.Content, main.List.Filter, main.List.Search));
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
        await main.RunAsync([Row(1)], DownloadCommand.Cancel);
        Assert.Equal((questions, 1 - questions), (shell.Questions.Count, engine.Calls.Count));
    }

    [Fact]
    public async Task Removing_can_be_undone()
    {
        main.Receive(Snapshot(Info(1, Downloading, 50), Info(2, Completed), Info(3, Paused)));
        await main.RunAsync([Row(1), Row(2)], DownloadCommand.Remove);
        Assert.Equal([3UL], Ids);
        Assert.Equal(("All 1", "2 downloads removed", "Undo"), (main.List.AllLabel, shell.Notices[^1]!.Text, shell.Notices[^1]!.Action));
        // It would only pile up what has to be deleted later.
        Assert.Equal([("download.pause", new IdParams(1))], engine.Calls);

        shell.Notices[^1]!.Run!();
        Assert.Equal([3UL, 2UL, 1UL], Ids);
        Assert.Null(shell.Notices[^1]);
        Assert.Equal(("download.resume", new IdParams(1)), engine.Calls[^1]);
        await main.CommitRemovalAsync();
        Assert.DoesNotContain("download.remove", engine.Commands);
    }

    [Fact]
    public async Task Undo_leaves_what_was_waiting_in_the_queue_with_its_time()
    {
        main.Receive(Snapshot(Info(1), Info(2) with { StartAt = 4_000_000_000 }));
        await main.RunAsync([Row(1), Row(2)], DownloadCommand.Remove);
        main.Undo();
        await Eventually.True(() => engine.Calls.Count == 6);
        var times = engine.Calls.Skip(2).Select(call => (StartAtParams)call.Params!).ToLookup(sent => sent.Id, sent => sent.StartAt);
        // The engine leaves it paused without a time to come.
        Assert.All(times, sent => Assert.True(sent.First() > DateTimeOffset.UtcNow.ToUnixTimeSeconds()));
        Assert.Equal((null, 4_000_000_000), (times[1].Last(), times[2].Last()));
        Assert.DoesNotContain("download.resume", engine.Commands);
    }

    [Fact]
    public async Task What_comes_before_the_engine_answers_is_offered_together()
    {
        await main.OpenAddDialogAsync(new Offer(["https://a.test/1.zip"], []));
        await main.OpenAddDialogAsync(new Offer(["https://a.test/1.zip", "https://a.test/2.zip"], []) { WantsVideo = true });
        await main.OpenAddDialogAsync(Offer.Nothing);
        string? offered = null;
        shell.WhileAdding = dialog =>
        {
            offered = dialog.Text;
            return Task.CompletedTask;
        };
        main.Receive(Snapshot());
        await Eventually.True(() => offered is not null);
        Assert.Equal("https://a.test/1.zip\nhttps://a.test/2.zip", offered);
    }

    [Fact]
    public async Task A_removal_becomes_final_with_the_next_one_or_the_end_of_the_app()
    {
        main.Receive(Snapshot(Info(1, Completed), Info(2, Completed)));
        await main.RunAsync([Row(1)], DownloadCommand.Remove);
        await main.RunAsync([Row(2)], DownloadCommand.Remove);
        Assert.Equal([("download.remove", new RemoveParams(1, false))], engine.Calls);
        await main.CommitRemovalAsync();
        Assert.Equal(("download.remove", new RemoveParams(2, false)), engine.Calls[^1]);
        Assert.Equal(MainContent.Empty, main.Content);
        Assert.False(main.CanUndo);
        // The engine may still report what it is about to forget.
        main.Receive(new EngineMessage.Removed(1));
    }

    [Fact]
    public async Task Deleted_files_go_to_the_recycle_bin_once_the_engine_has_let_go()
    {
        var file = Path.Combine(folder, "1.iso");
        await File.WriteAllTextAsync(file, "", TestContext.Current.CancellationToken);
        main.Receive(Snapshot(Info(1, Completed) with { Directory = folder }, Info(2, Completed)));
        await main.RunAsync([Row(1)], DownloadCommand.DeleteFile);
        Assert.Equal([2UL], Ids);
        Assert.Empty(shell.Recycled);
        await main.CommitRemovalAsync();
        Assert.Equal([file], shell.Recycled);
        await main.RunAsync([Row(2)], DownloadCommand.DeleteFile);
        Assert.Equal("“2.iso” has been moved or deleted already", shell.Notices[^1]!.Text);
    }

    [Fact]
    public async Task Without_a_recycle_bin_deleting_asks_first()
    {
        await File.WriteAllTextAsync(Path.Combine(folder, "1.iso"), "", TestContext.Current.CancellationToken);
        shell.HasRecycleBin = false;
        main.Receive(Snapshot(Info(1, Completed) with { Directory = folder }));
        await main.RunAsync([Row(1)], DownloadCommand.DeleteFile);
        Assert.Empty(engine.Calls);
        shell.Confirms = true;
        await main.RunAsync([Row(1)], DownloadCommand.DeleteFile);
        Assert.Equal([("download.remove", new RemoveParams(1, true))], engine.Calls);
    }

    [Fact]
    public void Clearing_takes_only_what_is_in_view()
    {
        main.Receive(Snapshot(Info(1, Completed), Info(2, Failed, 50), Info(3, Downloading), Info(4, Completed)));
        main.List.Search = "1";
        main.ClearFinished();
        main.List.Search = "";
        Assert.Equal([4UL, 3UL, 2UL], Ids);
    }

    [Fact]
    public async Task Priorities_change_for_all_chosen_downloads()
    {
        main.Receive(Snapshot(Info(1, Queued), Info(2, Queued) with { Priority = Priority.High }, Info(3, Completed)));
        await main.SetPriorityAsync([Row(1), Row(2)], Priority.High);
        Assert.Equal([("download.set_priority", new PriorityParams(1, Priority.High))], engine.Calls);
        engine.Calls.Clear();
        await main.ShiftPriorityAsync([Row(1), Row(2), Row(3)], -1);
        Assert.Equal(
            [("download.set_priority", new PriorityParams(1, Priority.Low)), ("download.set_priority", new PriorityParams(2, Priority.Normal))],
            engine.Calls);
    }

    [Fact]
    public async Task Starting_over_drops_what_is_there()
    {
        main.Receive(Snapshot(Info(1, Failed, 50)));
        await main.RunAsync([Row(1)], DownloadCommand.StartOver);
        Assert.Empty(engine.Calls);
        shell.Confirms = true;
        await main.RunAsync([Row(1)], DownloadCommand.StartOver);
        Assert.Equal(["download.cancel", "download.resume"], engine.Commands);
    }

    [Fact]
    public async Task Another_folder_helps_a_download_that_cannot_be_saved()
    {
        main.Receive(Snapshot(Info(1, Failed)));
        await main.RunAsync([Row(1)], DownloadCommand.ChooseFolder);
        Assert.Empty(engine.Calls);
        shell.Folder = folder;
        await main.RunAsync([Row(1)], DownloadCommand.ChooseFolder);
        Assert.Equal(
            [("download.relocate", new RelocateParams(1, Directory: folder)), ("download.resume", new IdParams(1))], engine.Calls);
    }

    [Fact]
    public async Task Links_of_several_downloads_are_copied_together()
    {
        main.Receive(Snapshot(Info(1), Info(2)));
        await main.RunAsync([Row(2), Row(1)], DownloadCommand.CopyLink);
        Assert.Equal(["copy https://example.com/2\nhttps://example.com/1"], shell.Opened);
        Assert.Equal("2 links copied", shell.Notices[^1]!.Text);
    }

    [Fact]
    public async Task Too_little_space_is_told_before_a_download_fails()
    {
        main.Receive(Snapshot(Info(1, Queued) with { Total = 900_000_000 }, Info(2, Paused) with { Total = 900_000_000 }));
        await main.CheckSpaceAsync();
        Assert.False(main.IsShortOfSpace);
        main.Receive(new EngineMessage.Updated(Info(2, Queued) with { Total = 900_000_000 }));
        await main.CheckSpaceAsync();
        Assert.Equal(
            "The queue needs 850.0\u00A0MB more than there is on the drive of “/downloads”.", main.SpaceWarning);
    }

    [Fact]
    public async Task The_total_speed_is_asked_for_only_while_something_runs_in_view()
    {
        engine.Stats = new Stats { Speed = 3_000_000, SpeedHistory = [1, 3_000_000] };
        main.Receive(Snapshot(Info(1, Paused)));
        Assert.Equal("", main.Total.Speed);
        main.Receive(new EngineMessage.Updated(Info(1, Downloading) with { Total = 6_000_000 }));
        await Eventually.True(() => main.Total.Summary == "1 running · 2 s left");
        Assert.Equal("3.0 MB/s", main.Total.Speed);

        main.IsListVisible = false;
        engine.Stats = new Stats { Speed = 1 };
        await Task.Delay(1300, TestContext.Current.CancellationToken);
        Assert.Equal("3.0 MB/s", main.Total.Speed);
        main.IsListVisible = true;
        await Eventually.True(() => main.Total.Speed == "1 B/s");
    }

    [Fact]
    public async Task The_hint_about_the_browser_goes_when_a_download_comes_from_there()
    {
        main.Receive(Snapshot(Info(1)));
        Assert.True(main.ShowsBrowserHintWithDownloads);
        shell.WhileAdding = async add =>
        {
            main.Receive(new EngineMessage.Added(Info(2)));
            engine.Answer = (_, _) => Task.FromResult<object>(Info(2));
            await add.SubmitAsync();
        };
        await main.OpenAddDialogAsync(Offer.FromText("https://a.test/2"));
        Assert.True(main.ShowsBrowserHint);
        main.Receive(new EngineMessage.Added(Info(3)));
        Assert.False(main.ShowsBrowserHint);
        Assert.False(new MainViewModel(engine, shell, AppMemory.Open(folder)).ShowsBrowserHint);
    }

    [Fact]
    public void The_hint_also_goes_if_something_has_arrived_meanwhile()
    {
        memory.Change(memories => memories with { NewestDownload = 1 });
        main.Receive(Snapshot(Info(1)));
        Assert.True(main.ShowsBrowserHint);
        main.Receive(Snapshot(Info(1), Info(2)));
        Assert.False(main.ShowsBrowserHint);
    }

    [Fact]
    public void Counts_follow_the_list()
    {
        main.Receive(Snapshot(Info(1, Downloading), Info(2, Completed), Info(3, Failed), Info(4, Seeding)));
        Assert.Equal(("All 4", "Active 2", "Finished 2"), (main.List.AllLabel, main.List.ActiveLabel, main.List.FinishedLabel));
    }

    [Fact]
    public async Task A_command_that_came_too_late_is_dropped()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        await main.RunAsync([Row(1)], DownloadCommand.Pause);
        Assert.Empty(engine.Calls);
    }

    [Fact]
    public async Task Refusals_are_shown()
    {
        main.Receive(Snapshot(Info(1, Downloading)));
        engine.Answer = (_, _) => throw FakeEngine.Refusal("not possible now");
        await main.RunAsync([Row(1)], DownloadCommand.Pause);
        Assert.Equal(["Not possible now"], shell.Messages);
    }

    [Fact]
    public async Task Missing_files_are_reported_and_their_folder_opened()
    {
        main.Receive(Snapshot(Info(1, Completed)));
        await main.RunAsync([Row(1)], DownloadCommand.Open);
        await main.RunAsync([Row(1)], DownloadCommand.ShowInExplorer);
        Assert.Equal(["“1.iso” has been moved or deleted"], shell.Messages);
        Assert.Equal(["open /downloads"], shell.Opened);
    }

    [Fact]
    public async Task Links_wait_for_the_engine()
    {
        AddViewModel? offered = null;
        shell.WhileAdding = add => { offered = add; return Task.CompletedTask; };
        await main.OpenAddDialogAsync(Offer.FromText("https://a.test/1"));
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
        main.Take(Offer.FromText("https://a.test/1"), "");
        main.Take(Offer.FromText("https://a.test/2 https://a.test/1"), "");
        Assert.Equal("https://a.test/1\nhttps://a.test/2", offered?.Text);
        main.Take(Offer.FromText("no link"), "There is no web link in the clipboard");
        Assert.Equal(["There is no web link in the clipboard"], shell.Messages);
        closed.SetResult();
    }

    [Fact]
    public async Task A_dialog_that_failed_does_not_block_the_next_one()
    {
        var shown = 0;
        shell.WhileAdding = _ => shown++ == 0 ? throw new InvalidOperationException() : Task.CompletedTask;
        main.Receive(Snapshot());
        await Assert.ThrowsAsync<InvalidOperationException>(() => main.OpenAddDialogAsync(Offer.Nothing));
        await main.OpenAddDialogAsync(Offer.Nothing);
        Assert.Equal(2, shown);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task An_added_download_is_revealed_whichever_connection_is_faster(bool eventComesFirst)
    {
        var revealed = 0;
        main.Reveal += _ => revealed++;
        main.Receive(Snapshot(Info(1, Completed)));
        main.List.Filter = Filter.Finished;
        engine.Answer = (_, _) => Task.FromResult<object>(Info(2));
        shell.WhileAdding = async add =>
        {
            await add.SubmitAsync();
            if (eventComesFirst)
            {
                main.Receive(new EngineMessage.Added(Info(2)));
            }
        };
        await main.OpenAddDialogAsync(Offer.FromText("https://a.test/2"));
        if (!eventComesFirst)
        {
            Assert.Equal(0, revealed);
            main.Receive(new EngineMessage.Added(Info(2)));
        }
        Assert.Equal((1, Filter.All), (revealed, main.List.Filter));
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
