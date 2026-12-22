using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class AddViewModelTests
{
    private readonly FakeEngine engine = new() { Answer = (_, _) => Task.FromResult<object>(Info(7)) };
    private readonly AddViewModel add;

    public AddViewModelTests() => add = new AddViewModel(engine, new Settings { DownloadDir = "/downloads" });

    private IEnumerable<AddRequest> Requests => engine.Calls.Select(call => (AddRequest)call.Params!);

    private void FailFor(Func<string, bool> isBad) => engine.Answer = (_, request) =>
        isBad(((AddRequest)request!).Url) ? throw FakeEngine.Refusal("unsupported address") : Task.FromResult<object>(Info(7));

    [Fact]
    public async Task Leaves_defaults_to_the_engine()
    {
        add.Text = " https://a.test/1 ";
        Assert.True(await add.SubmitAsync());
        Assert.Equal([new AddRequest { Url = "https://a.test/1" }], Requests);
        Assert.Equal(7UL, add.Added);
    }

    [Fact]
    public async Task Sends_every_choice()
    {
        add.Text = "https://a.test/1";
        add.Name = " a.iso ";
        add.PickFolder("/videos");
        add.Connections = 3;
        add.StartPaused = true;
        add.SpeedLimit.IsLimited = true;
        add.SpeedLimit.Text = "300k";
        await add.SubmitAsync();
        var expected = new AddRequest
        {
            Url = "https://a.test/1",
            Filename = "a.iso",
            Directory = "/videos",
            Connections = 3,
            SpeedLimit = 300_000,
            StartPaused = true,
        };
        Assert.Equal([expected], Requests);
    }

    [Fact]
    public async Task One_name_does_not_fit_several_files()
    {
        add.Name = "a.iso";
        add.Text = "https://a.test/1\rhttps://a.test/2";
        Assert.False(add.CanName);
        await add.SubmitAsync();
        Assert.All(Requests, request => Assert.Null(request.Filename));
    }

    [Fact]
    public async Task Failed_links_stay_with_the_reason()
    {
        FailFor(url => url.StartsWith("ftp", StringComparison.Ordinal));
        add.Text = "ftp://a.test/1\nhttps://a.test/2";
        Assert.False(await add.SubmitAsync());
        Assert.Equal("ftp://a.test/1", add.Text);
        Assert.Equal("1 of 2 links could not be added:\nftp://a.test/1: Unsupported address", add.Error);
        Assert.True(add.CanSubmit);
        // What a text box reports after it was filled is no edit.
        add.Text = "ftp://a.test/1";
        Assert.True(add.HasError);
        add.Text = "ftp://a.test/12";
        Assert.False(add.HasError);
    }

    [Fact]
    public async Task Line_ends_of_the_text_box_are_no_edit()
    {
        FailFor(_ => true);
        add.Text = "ftp://a.test/1\rftp://a.test/2";
        await add.SubmitAsync();
        add.Text = "ftp://a.test/1\rftp://a.test/2";
        Assert.True(add.HasError);
    }

    [Fact]
    public void Failures_are_listed_but_not_endlessly()
    {
        var failures = Enumerable.Range(1, 5).Select(n => ($"ftp://a.test/{n}", "Unsupported address")).ToList();
        Assert.Equal("Unsupported address", AddViewModel.Describe(1, failures[..1]));
        var text = AddViewModel.Describe(9, failures);
        Assert.Equal(5, text.Split('\n').Length);
        Assert.EndsWith("… and 2 more", text, StringComparison.Ordinal);
    }

    [Fact]
    public async Task Closing_the_dialog_stops_further_requests()
    {
        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        add.Text = "https://a.test/1\nhttps://a.test/2";
        _ = add.SubmitAsync();
        var closing = add.CloseAsync();
        Assert.False(closing.IsCompleted);
        answer.SetResult(Info(7));
        Assert.Null(await closing);
        Assert.Single(engine.Calls);
        Assert.Equal(7UL, add.Added);
    }

    [Fact]
    public async Task Only_a_failure_after_closing_is_reported_by_it()
    {
        FailFor(_ => true);
        add.Text = "ftp://a.test/1";
        await add.SubmitAsync();
        Assert.True(add.HasError);
        Assert.Null(await add.CloseAsync());

        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        var other = new AddViewModel(engine, new Settings()) { Text = "ftp://a.test/1" };
        _ = other.SubmitAsync();
        var closing = other.CloseAsync();
        answer.SetException(FakeEngine.Refusal("unsupported address"));
        Assert.Equal("Unsupported address", await closing);
    }

    [Fact]
    public async Task Is_busy_until_the_engine_has_answered()
    {
        var answer = new TaskCompletionSource<object>();
        engine.Answer = (_, _) => answer.Task;
        Assert.False(add.CanSubmit);
        add.Text = "https://a.test/1";
        var submitting = add.SubmitAsync();
        Assert.Equal((true, false, false), (add.IsBusy, add.CanSubmit, add.CanEdit));
        Assert.False(await add.SubmitAsync());
        answer.SetResult(Info(7));
        Assert.True(await submitting);
        Assert.Single(engine.Calls);
    }

    [Fact]
    public void Suggests_the_clipboard_only_if_it_holds_nothing_but_links()
    {
        Assert.False(add.Suggest("see https://a.test/1"));
        Assert.False(add.Suggest(""));
        Assert.True(add.Suggest("https://a.test/1\r\nhttps://a.test/2"));
        Assert.False(add.Suggest("https://a.test/3"));
        Assert.Equal("https://a.test/1\nhttps://a.test/2", add.Text);
    }

    [Fact]
    public void An_emptied_number_field_keeps_its_value()
    {
        var changes = 0;
        add.PropertyChanged += (_, change) => changes += change.PropertyName == nameof(add.Connections) ? 1 : 0;
        add.Connections = double.NaN;
        Assert.Equal((8, 1), (add.Connections, changes));
        add.Connections = 99;
        Assert.Equal(Settings.MaxConnections, add.Connections);
    }
}
