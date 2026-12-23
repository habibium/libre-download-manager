namespace LibreDownloadManager.Core.Tests;

public class ChecksumTests
{
    private const string Sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    [Theory]
    [InlineData(32, "MD5")]
    [InlineData(40, "SHA-1")]
    [InlineData(64, "SHA-256")]
    [InlineData(128, "SHA-512")]
    public void The_length_tells_the_kind(int length, string kind) =>
        Assert.Equal(kind, Checksum.Read(string.Concat(Enumerable.Repeat("aB", length / 2))).Checksum?.Kind);

    [Theory]
    [InlineData($"sha256:{Sha256}")]
    [InlineData($"SHA-256: {Sha256}")]
    [InlineData($"{Sha256}  debian-13.iso")]
    [InlineData($"{Sha256} *deadbeef.iso\n")]
    [InlineData($"SHA256 (debian-13.iso) = {Sha256}")]
    [InlineData("sha256-n4bQgYhMfWWaL+qgxVrQFaO/TxsrC4Is0V1sFbDwCgg=")]
    public void Usual_ways_to_publish_one_are_understood(string text) =>
        Assert.Equal((new Checksum("SHA-256", $"sha256:{Sha256}"), null), Checksum.Read(text));

    [Fact]
    public void What_is_wrong_is_explained()
    {
        Assert.Equal((null, null), Checksum.Read(" \n"));
        Assert.Equal("63 of the 64 characters of SHA-256", Problem(Sha256[1..]));
        Assert.Equal("This is as long as SHA-256", Problem($"md5:{Sha256}"));
        Assert.Equal("Not a checksum", Problem("sha256:"));
        Assert.Equal("9 of the 128 characters of SHA-512", Problem("sha512:9f86d0818"));
        Assert.Equal("Not a checksum", Problem("see the website"));
        Assert.Equal("SHA-384 cannot be checked", Problem(new string('a', 96)));
        Assert.Equal("Not a checksum", Problem(new string('a', 200)));

        static string? Problem(string text) => Checksum.Read(text).Problem;
    }

    [Fact]
    public void Kinds_have_a_name_people_know()
    {
        Assert.Equal(("SHA-256", "abc"), Checksum.Split("sha256:abc"));
        Assert.Equal(("blake3", "abc"), Checksum.Split("blake3:abc"));
        Assert.Equal(("Checksum", "abc"), Checksum.Split("abc"));
    }
}
