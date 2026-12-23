namespace LibreDownloadManager.Core.Tests;

public sealed class ErrorReportTests
{
    [Fact]
    public void Keeps_the_last_error()
    {
        var folder = Path.Combine(Path.GetTempPath(), Path.GetRandomFileName());
        try
        {
            Assert.NotNull(ErrorReport.Save(folder, "1.2.3", "an older one", null));
            var path = ErrorReport.Save(folder, "1.2.3", "No such key", new InvalidOperationException("inner"));
            var text = File.ReadAllText(path!);
            Assert.Contains("version 1.2.3\nNo such key\nSystem.InvalidOperationException: inner", text);
            Assert.DoesNotContain("older", text);
        }
        finally
        {
            Directory.Delete(folder, recursive: true);
        }
    }

    [Fact]
    public void Gives_up_quietly()
    {
        var file = Path.GetTempFileName();
        Assert.Null(ErrorReport.Save(file, "1.2.3", "", null));
        File.Delete(file);
    }
}
