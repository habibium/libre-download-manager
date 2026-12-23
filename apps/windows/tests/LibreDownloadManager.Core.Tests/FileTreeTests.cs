using LibreDownloadManager.Core.Protocol;
using LibreDownloadManager.Core.ViewModels;

namespace LibreDownloadManager.Core.Tests;

public class FileTreeTests
{
    private static readonly TorrentFile[] Album =
    [
        File(0, "Album/Part 10.flac", 100), File(1, "Album/Part 2.flac", 200), File(2, "Album/art/cover.jpg", 30),
        File(3, "readme.txt", 1, isSelected: false),
    ];

    private static TorrentFile File(uint index, string path, ulong size, ulong downloaded = 0, bool isSelected = true) =>
        new() { Index = index, Path = path, Size = size, Downloaded = downloaded, Selected = isSelected };

    [Fact]
    public void Folders_come_first_and_numbers_in_order()
    {
        var tree = new FileTree(Album);
        Assert.Equal(["Album", "readme.txt"], tree.Roots.Select(node => node.Name));
        Assert.Equal(["art", "Part 2.flac", "Part 10.flac"], tree.Roots[0].Children.Select(node => node.Name));
        Assert.Equal((330UL, 3, true), (tree.Roots[0].Size, tree.Roots[0].Files, tree.Roots[0].IsChosen));
        Assert.Equal((3, 4, 330UL), (tree.ChosenFiles, tree.Files, tree.ChosenSize));
    }

    [Theory]
    [InlineData("a1", "a02", -1)]
    [InlineData("a10", "a9", 1)]
    [InlineData("A", "b", -1)]
    [InlineData("a", "a1", -1)]
    [InlineData("a99999999999999999999", "a100000000000000000000", -1)]
    public void Names_are_compared_as_in_Explorer(string one, string other, int expected) =>
        Assert.Equal(expected, Math.Sign(FileTree.CompareNames(one, other)));

    [Fact]
    public void A_folder_is_chosen_with_everything_in_it()
    {
        var tree = new FileTree(Album);
        tree.Choose(tree.Roots[0].Children[0], false);
        Assert.Null(tree.Roots[0].IsChosen);
        Assert.Equal([0U, 1U], tree.Chosen);
        tree.Choose(tree.Roots[0], false);
        Assert.Equal((false, 0UL), (tree.Roots[0].IsChosen, tree.ChosenSize));
        tree.Choose(tree.Roots[0], true);
        Assert.Equal([0U, 1U, 2U], tree.Chosen);
    }

    [Fact]
    public void Progress_leaves_the_choice_of_the_user_alone()
    {
        var tree = new FileTree(Album);
        tree.Choose(tree.Roots[1], true);
        Assert.True(tree.Update([.. Album.Select(file => file with { Downloaded = file.Size / 2 })]));
        Assert.Equal(4, tree.ChosenFiles);
        Assert.Equal(0.5, tree.Roots[0].Fraction);
        Assert.False(tree.Update(Album[..2]));
    }

    [Fact]
    public void Rows_open_and_close_with_their_folder()
    {
        var files = new FilesViewModel(showsProgress: true);
        files.Show(Album);
        Assert.Equal(
            ["Album", "art", "cover.jpg", "Part 2.flac", "Part 10.flac", "readme.txt"], files.Rows.Select(row => row.Name));
        Assert.Equal([1, 2, 3, 2, 2, 1], files.Rows.Select(row => row.Level));
        Assert.Equal("3 of 4 files, 330 B", files.Summary);
        files.Toggle(files.Rows[0]);
        Assert.Equal(["Album", "readme.txt"], files.Rows.Select(row => row.Name));
        files.Toggle(files.Rows[0]);
        Assert.Equal(["Album", "art", "Part 2.flac", "Part 10.flac", "readme.txt"], files.Rows.Select(row => row.Name));
    }

    [Fact]
    public void Progress_keeps_the_rows()
    {
        var files = new FilesViewModel(showsProgress: true);
        files.Show(Album);
        var row = files.Rows[3];
        files.Show([.. Album.Select(file => file with { Downloaded = file.Size / 2 })]);
        Assert.Same(row, files.Rows[3]);
        Assert.Equal("50\u00A0% of 200 B", row.Size);
        files.ChooseAll();
        Assert.True(files.AreAllChosen);
        files.ChooseAll();
        Assert.Empty(files.Chosen);
    }

    [Fact]
    public void Large_torrents_start_closed()
    {
        var files = new FilesViewModel(showsProgress: false);
        files.Show([.. Enumerable.Range(0, 200).Select(index => File((uint)index, $"All/{index / 100}/{index}", 1))]);
        Assert.Equal(["All", "0", "1"], files.Rows.Select(row => row.Name));
    }
}
