using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.Tests.Support;
using LibreDownloadManager.Core.ViewModels;
using static LibreDownloadManager.Core.Tests.Support.Downloads;

namespace LibreDownloadManager.Core.Tests;

public class PageLinksViewModelTests
{
    private static readonly Settings Settings = new()
    {
        DownloadDir = "/downloads",
        Categories =
        [
            new Category { Id = "video", Name = "Videos" }, new Category { Id = "document", Name = "Documents" },
            new Category { Id = "music", Name = "Music" },
        ],
    };

    private readonly FakeEngine engine = new()
    {
        Answer = (_, _) => Task.FromResult<object>(Info(7)),
        Page = _ => Task.FromResult(new PageLinks
        {
            Title = "Course material",
            Links =
            [
                new Link { Url = "https://a.test/1.pdf", Filename = "1.pdf", Category = "document", Label = "Script" },
                new Link { Url = "https://a.test/2.mp4", Filename = "2.mp4", Category = "video" },
                new Link { Url = "https://video.test/3", Kind = LinkKind.Media, Label = "Talk" },
                new Link { Url = "https://a.test/about", Kind = LinkKind.Page, Label = "About us" },
                new Link { Url = "https://a.test/4.xyz", Filename = "4.xyz" },
            ],
        }),
    };

    private readonly PageLinksViewModel page;

    public PageLinksViewModelTests() => page = new PageLinksViewModel(engine, new FakeShell(), Settings);

    private string[] Names => [.. page.Choices.Rows.Select(row => row.Name)];

    [Fact]
    public async Task The_downloads_know_the_page_they_are_from()
    {
        page.Address = "a.test/course";
        await page.LookAsync();
        page.Address = "b.test/other";
        page.Choices.Choose(page.Choices.Rows[0], true);
        Assert.True(await page.SubmitAsync());
        Assert.Equal("https://a.test/course", ((AddRequest)engine.Calls[^1].Params!).Referrer);
    }

    [Fact]
    public async Task Sorts_the_links_by_what_they_lead_to()
    {
        Assert.False(page.CanLook);
        page.Address = "ftp://a.test/pub/";
        Assert.True(page.CanLook);
        page.Address = "magnet:?xt=urn:btih:00";
        Assert.False(page.CanLook);
        page.Address = "a.test/course";
        Assert.True(page.CanLook);
        await page.LookAsync();
        Assert.Equal(["https://a.test/course"], engine.Pages);
        Assert.Equal(["All files 4", "Videos 1", "Documents 1", "Videos on other pages 1", "Other files 1", "Web pages 1"], page.Kinds);
        Assert.Equal(["1.pdf", "2.mp4", "Talk", "4.xyz"], Names);
        page.Search = "SCRIPT";
        Assert.Equal(["1.pdf"], Names);
        page.KindIndex = 1;
        Assert.True(page.HasNoMatch);
        page.Search = "";
        Assert.Equal(["2.mp4"], Names);
    }

    [Fact]
    public async Task Adds_what_is_chosen_to_a_folder_with_the_name_of_the_page()
    {
        page.Address = "https://a.test/course";
        await page.LookAsync();
        Assert.Equal((false, "Add"), (page.CanSubmit, page.SubmitLabel));
        page.Choices.Choose(page.Choices.Rows[2], true);
        page.KindIndex = 1;
        page.Choices.ChooseAll();
        Assert.Equal((true, true, "Add 2 downloads"), (page.CanSubmit, page.Choices.Mark, page.SubmitLabel));
        Assert.True(await page.SubmitAsync());
        var requests = engine.Calls.Select(call => (AddRequest)call.Params!).ToList();
        Assert.Equal(["https://a.test/2.mp4", "https://video.test/3"], requests.Select(request => request.Url));
        Assert.All(requests, request => Assert.Equal("Course material", request.Folder));
        Assert.Equal([false, true], requests.Select(request => request.Media is not null));
    }

    [Fact]
    public async Task Tells_why_there_is_nothing()
    {
        page.Address = "https://a.test/";
        engine.Page = _ => throw FakeEngine.Refusal("the server answered 404 Not Found");
        await page.LookAsync();
        Assert.Equal(("The server answered 404 Not Found", false, false), (page.Problem, page.IsEmpty, page.IsLooking));
        engine.Page = _ => Task.FromResult(new PageLinks());
        await page.LookAsync();
        Assert.Equal((true, false, "a.test"), (page.IsEmpty, page.HasProblem, page.Subfolder));
    }

    [Fact]
    public async Task Ten_thousand_links_are_no_problem()
    {
        engine.Page = _ => Task.FromResult(new PageLinks
        {
            Links = [.. Enumerable.Range(0, 10_000).Select(number => new Link { Url = $"https://a.test/{number}.jpg", Filename = $"{number}.jpg" })],
        });
        page.Address = "https://a.test/";
        await page.LookAsync();
        page.Choices.ChooseAll();
        page.Search = "999";
        Assert.Equal((19, "Add 10,000 downloads"), (page.Choices.Rows.Count, page.SubmitLabel));
    }

    [Fact]
    public async Task What_is_in_the_list_already_stays_chosen_for_the_question()
    {
        engine.Answer = (_, request) => ((AddRequest)request!) is { Url: "https://a.test/1.pdf", IfKnown: IfKnown.Refuse }
            ? throw FakeEngine.Refusal("in the list already", ErrorCodes.Known)
            : Task.FromResult<object>(Info(7));
        page.Address = "https://a.test/";
        await page.LookAsync();
        page.Choices.ChooseAll();
        Assert.False(await page.SubmitAsync());
        Assert.Equal("1 of 4 are already in the list. Download them again?", page.KnownQuestion);
        Assert.Equal([0], page.Choices.Chosen);
        Assert.True(await page.AddKnownAsync());
    }
}
