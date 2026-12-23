using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core;

/// <summary>A file or folder of a torrent. Folders hold the sums of what is in them.</summary>
public sealed class FileNode
{
    internal FileNode(string name, FileNode? parent, uint? index)
    {
        Name = name;
        Parent = parent;
        Index = index;
        Depth = parent is null ? 0 : parent.Depth + 1;
    }

    public string Name { get; }
    public int Depth { get; }
    /// <summary>In the torrent; null for folders.</summary>
    public uint? Index { get; }
    public bool IsFolder => Index is null;
    internal FileNode? Parent { get; }
    public List<FileNode> Children { get; } = [];

    public ulong Size { get; internal set; }
    public ulong ChosenSize { get; internal set; }
    public ulong Downloaded { get; internal set; }
    public int Files { get; internal set; }
    public int ChosenFiles { get; internal set; }

    /// <summary>Null if only some of the files in the folder are chosen.</summary>
    public bool? IsChosen => ChosenFiles == 0 ? false : ChosenFiles == Files ? true : null;

    /// <summary>Of what was chosen, or of the file itself.</summary>
    public double Fraction
    {
        get
        {
            var size = ChosenSize > 0 ? ChosenSize : Size;
            return size == 0 ? 1 : Math.Min((double)Downloaded / size, 1);
        }
    }
}

/// <summary>The files of a torrent as folders, with sums and check marks for whole folders.</summary>
public sealed class FileTree
{
    /// <summary>Folders come before what is in them, so sums can be made in one pass from the end.</summary>
    private readonly List<FileNode> nodes = [];
    private readonly Dictionary<uint, FileNode> byIndex = [];

    public FileTree(IReadOnlyList<TorrentFile> files)
    {
        var folders = new Dictionary<string, FileNode>();
        foreach (var file in files)
        {
            var parts = file.Path.Split('/', StringSplitOptions.RemoveEmptyEntries);
            FileNode? folder = null;
            for (var depth = 1; depth < parts.Length; depth++)
            {
                var path = string.Join('/', parts[..depth]);
                if (!folders.TryGetValue(path, out var known))
                {
                    known = Add(new FileNode(parts[depth - 1], folder, index: null));
                    folders.Add(path, known);
                }
                folder = known;
            }
            var node = Add(new FileNode(parts.Length > 0 ? parts[^1] : file.Path, folder, file.Index));
            node.Files = 1;
            node.ChosenFiles = file.Selected ? 1 : 0;
            byIndex.TryAdd(file.Index, node);
        }
        Roots.Sort(Compare);
        foreach (var node in nodes)
        {
            node.Children.Sort(Compare);
        }
        Update(files);
    }

    public List<FileNode> Roots { get; } = [];
    public int Files => byIndex.Count;
    public int ChosenFiles => Roots.Sum(node => node.ChosenFiles);
    public ulong ChosenSize => Roots.Aggregate(0UL, (sum, node) => sum + node.ChosenSize);

    /// <summary>Indexes in the torrent, in order.</summary>
    public IReadOnlyList<uint> Chosen =>
        [.. byIndex.Where(entry => entry.Value.ChosenFiles > 0).Select(entry => entry.Key).Order()];

    /// <summary>
    /// Takes over new progress. Returns false if these are not the same files. Check marks stay as they
    /// are, because the user may be ahead of the engine.
    /// </summary>
    public bool Update(IReadOnlyList<TorrentFile> files)
    {
        if (files.Count != byIndex.Count || !files.All(file => byIndex.ContainsKey(file.Index)))
        {
            return false;
        }
        foreach (var file in files)
        {
            var node = byIndex[file.Index];
            node.Size = file.Size;
            node.Downloaded = file.Downloaded;
        }
        Sum();
        return true;
    }

    public void Choose(FileNode node, bool isChosen)
    {
        var left = new Stack<FileNode>([node]);
        while (left.TryPop(out var next))
        {
            if (!next.IsFolder)
            {
                next.ChosenFiles = isChosen ? 1 : 0;
            }
            next.Children.ForEach(left.Push);
        }
        Sum();
    }

    private FileNode Add(FileNode node)
    {
        nodes.Add(node);
        (node.Parent?.Children ?? Roots).Add(node);
        return node;
    }

    private void Sum()
    {
        foreach (var node in nodes.Where(node => node.IsFolder))
        {
            (node.Size, node.ChosenSize, node.Downloaded, node.Files, node.ChosenFiles) = (0, 0, 0, 0, 0);
        }
        for (var index = nodes.Count - 1; index >= 0; index--)
        {
            var node = nodes[index];
            if (!node.IsFolder)
            {
                node.ChosenSize = node.ChosenFiles > 0 ? node.Size : 0;
            }
            if (node.Parent is { } folder)
            {
                folder.Size += node.Size;
                folder.ChosenSize += node.ChosenSize;
                folder.Downloaded += node.IsFolder || node.ChosenFiles > 0 ? node.Downloaded : 0;
                folder.Files += node.Files;
                folder.ChosenFiles += node.ChosenFiles;
            }
        }
    }

    /// <summary>Folders first, then as in Explorer: "Part 2" before "Part 10".</summary>
    private static int Compare(FileNode one, FileNode other) =>
        one.IsFolder != other.IsFolder ? (one.IsFolder ? -1 : 1) : CompareNames(one.Name, other.Name);

    internal static int CompareNames(string one, string other)
    {
        var left = one.AsSpan();
        var right = other.AsSpan();
        while (left.Length > 0 && right.Length > 0)
        {
            var (leftDigits, rightDigits) = (CountDigits(left), CountDigits(right));
            var order = leftDigits > 0 && rightDigits > 0
                ? CompareNumbers(left[..leftDigits], right[..rightDigits])
                : char.ToUpperInvariant(left[0]).CompareTo(char.ToUpperInvariant(right[0]));
            if (order != 0)
            {
                return order;
            }
            left = left[Math.Max(leftDigits, 1)..];
            right = right[Math.Max(rightDigits, 1)..];
        }
        var length = left.Length.CompareTo(right.Length);
        return length != 0 ? length : string.CompareOrdinal(one, other);

        static int CountDigits(ReadOnlySpan<char> text)
        {
            var end = text.IndexOfAnyExceptInRange('0', '9');
            return end < 0 ? text.Length : end;
        }

        static int CompareNumbers(ReadOnlySpan<char> left, ReadOnlySpan<char> right)
        {
            left = left.TrimStart('0');
            right = right.TrimStart('0');
            return left.Length != right.Length ? left.Length.CompareTo(right.Length) : left.SequenceCompareTo(right);
        }
    }
}
