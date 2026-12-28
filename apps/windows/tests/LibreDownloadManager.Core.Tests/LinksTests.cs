namespace LibreDownloadManager.Core.Tests;

public class LinksTests
{
    [Theory]
    [InlineData("ftp://ada:secret@files.test:21/a@b:c", "ftp://ada:•••@files.test:21/a@b:c")]
    [InlineData("https://ada:se:c@ret@a.test", "https://ada:•••@a.test")]
    [InlineData("https://ada@a.test/", "https://ada@a.test/")]
    [InlineData("https://a.test/a:b@c", "https://a.test/a:b@c")]
    [InlineData("magnet:?xt=urn:btih:abc", "magnet:?xt=urn:btih:abc")]
    public void Passwords_are_not_shown(string link, string shown) => Assert.Equal(shown, Links.WithoutPassword(link));

    [Theory]
    [InlineData("https://example.com")]
    [InlineData("http://example.com/a.iso?x=1#f")]
    [InlineData("HTTPS://EXAMPLE.COM/a")]
    [InlineData("http://[::1]:80/")]
    [InlineData("ftp://example.com/a")]
    public void Accepts_web_links(string link) => Assert.True(Links.IsLink(link));

    [Theory]
    [InlineData("")]
    [InlineData("example.com/a")]
    [InlineData("ftp:///a")]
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

    [Fact]
    public void Accepts_magnet_links_that_name_a_torrent()
    {
        const string hash = "9f9165d9a281a9b8e782cd5176bbcc8256fd1871";
        Assert.True(Links.IsMagnet($"magnet:?xt=urn:btih:{hash}"));
        Assert.True(Links.IsMagnet($"MAGNET:?dn=a+b&xt=urn:btih:{hash}&tr=udp%3A%2F%2Ft.test"));
        Assert.All(
            ["magnet:", "magnet:?dn=a", "magnet:?xt=urn:btih:", "magnet:?xt=urn:sha1:abc", "magnet", "magnet:?xt=urn:btih:a b"],
            other => Assert.False(Links.IsLink(other), other));
        Assert.Equal(2, Links.OnlyLinks($"magnet:?xt=urn:btih:{hash}\nhttps://a.test/1").Count);
    }

    [Theory]
    [InlineData("magnet:?xt=urn:btih:abcd&dn=na%C3%AFve+file%20%26%20more.iso", "naïve file & more.iso")]
    [InlineData("magnet:?xt=urn:btih:abcd&dn=", "magnet:?xt=urn:btih:abcd&dn=")]
    [InlineData("https://a.test/1?dn=x", "https://a.test/1?dn=x")]
    public void Magnet_links_may_have_a_name(string link, string expected) => Assert.Equal(expected, Links.NameOf(link));

    [Theory]
    [InlineData("magnet:?xt=urn:btih:abcd", true)]
    [InlineData("https://a.test/debian.iso.TORRENT?key=1", true)]
    [InlineData("https://a.test/debian.iso", false)]
    [InlineData("https://a.test/?file=a.torrent", false)]
    public void Torrents_are_recognised_by_their_link(string link, bool expected) => Assert.Equal(expected, Links.IsTorrent(link));

    [Fact]
    public void Arguments_are_links_or_torrent_files()
    {
        var offer = Offer.FromArguments(["https://a.test/1", @"C:\a b\c.TORRENT", @"C:\d.iso", "--x"]);
        Assert.Equal(["https://a.test/1"], offer.Links);
        Assert.Equal([@"C:\a b\c.TORRENT"], offer.TorrentPaths);
    }

    [Fact]
    public void The_command_line_of_a_second_start_is_understood()
    {
        var offer = Offer.FromCommandLine(
            """ "C:\Program Files\LDM\LibreDownloadManager.exe"  "C:\My torrents\a.torrent" magnet:?xt=urn:btih:abcd """);
        Assert.Equal(["magnet:?xt=urn:btih:abcd"], offer.Links);
        Assert.Equal([@"C:\My torrents\a.torrent"], offer.TorrentPaths);
        Assert.True(Offer.FromCommandLine("app.exe").IsEmpty);
    }
}
