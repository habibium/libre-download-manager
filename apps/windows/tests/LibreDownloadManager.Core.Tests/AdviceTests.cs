namespace LibreDownloadManager.Core.Tests;

public class AdviceTests
{
    [Theory]
    [InlineData("the server answered 401 Unauthorized", DownloadCommand.EnterLogin)]
    [InlineData("the server answered 403 Forbidden", DownloadCommand.OpenPage)]
    [InlineData("the server answered 404 Not Found", DownloadCommand.OpenPage)]
    [InlineData("the server answered 503 Service Unavailable", DownloadCommand.Resume)]
    [InlineData("the server returned a web page instead of the file", DownloadCommand.OpenPage)]
    [InlineData("the server now offers a different file", DownloadCommand.StartOver)]
    [InlineData("the disk is full", DownloadCommand.FreeSpace)]
    [InlineData("no permission to write to the download folder", DownloadCommand.ChooseFolder)]
    [InlineData("the download folder is not available", DownloadCommand.Resume)]
    [InlineData("the file does not match its SHA-256 checksum", DownloadCommand.StartOver)]
    [InlineData("the certificate of a.test has expired", DownloadCommand.OpenPage)]
    [InlineData("cannot connect to a.test: Connection refused", DownloadCommand.Resume)]
    [InlineData("nobody who has this file is online right now", DownloadCommand.Resume)]
    [InlineData("the torrent file is gone, add it once more", DownloadCommand.Remove)]
    [InlineData("the programs for videos are missing", DownloadCommand.ShowVideoPrograms)]
    [InlineData("this video needs FFmpeg, which is not there", DownloadCommand.ShowVideoPrograms)]
    [InlineData("the site shows this only to users who are logged in", DownloadCommand.OpenPage)]
    [InlineData("there is no video on this page", DownloadCommand.OpenPage)]
    [InlineData("the site gets too many requests from here right now. Try again later", DownloadCommand.Resume)]
    [InlineData("the proxy does not let this through", DownloadCommand.ShowProxySettings)]
    [InlineData("the proxy wants a name and a password", DownloadCommand.ShowProxySettings)]
    [InlineData("the server wants a name and a password (530)", DownloadCommand.EnterLogin)]
    [InlineData("the server refuses the name or password (401 Unauthorized)", DownloadCommand.EnterLogin)]
    [InlineData("the saved password is only sent over a secure connection (401 Unauthorized)", DownloadCommand.EnterNewLink)]
    [InlineData("something new", DownloadCommand.Resume)]
    public void The_first_step_fits_the_reason(string error, DownloadCommand first) =>
        Assert.Equal(first, Advice.On(error).Remedies[0]);

    [Fact]
    public void Numbers_elsewhere_are_not_mistaken_for_an_answer() => Assert.StartsWith(
        "Check your internet", Advice.On("cannot connect to 404.test: timed out").Hint, StringComparison.Ordinal);
}
