namespace LibreDownloadManager.Core.Tests;

public class LinksTests
{
    [Theory]
    [InlineData("https://example.com")]
    [InlineData("http://example.com/a.iso?x=1#f")]
    [InlineData("HTTPS://EXAMPLE.COM/a")]
    [InlineData("http://[::1]:80/")]
    public void Accepts_web_links(string link) => Assert.True(Links.IsLink(link));

    [Theory]
    [InlineData("")]
    [InlineData("example.com/a")]
    [InlineData("ftp://example.com/a")]
    [InlineData("https://")]
    [InlineData("https:///a")]
    [InlineData("https://a b")]
    [InlineData("https://?a")]
    [InlineData("file:///etc")]
    public void Refuses_everything_else(string text) => Assert.False(Links.IsLink(text));

    [Fact]
    public void Finds_links_in_prose_and_uri_lists()
    {
        Assert.Equal(
            ["https://a.test/1", "https://a.test/2"],
            Links.Find("see https://a.test/1 and\nhttps://a.test/2 https://a.test/1"));
        Assert.Equal(["https://a.test/1"], Links.Find("# comment\r\nhttps://a.test/1\r\n"));
        Assert.Empty(Links.Find("nothing here"));
    }

    [Fact]
    public void Prose_is_not_a_list_of_links()
    {
        Assert.Equal(2, Links.OnlyLinks(" https://a.test/1 \r\rhttps://a.test/2\r\n").Count);
        Assert.Empty(Links.OnlyLinks("see https://a.test/1"));
        Assert.Empty(Links.OnlyLinks("https://a.test/1\npassword"));
        Assert.Empty(Links.OnlyLinks(" \n "));
    }

    [Fact]
    public void Lines_keep_what_was_typed() => Assert.Equal(
        ["ftp://a.test/1", "hello world"], Links.Lines(" ftp://a.test/1\n\nhello world \rftp://a.test/1"));
}
