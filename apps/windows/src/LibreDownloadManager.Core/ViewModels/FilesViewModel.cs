using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A file or folder in the list of what a torrent holds.</summary>
public sealed class FileRow(FileNode node, bool showsProgress) : Observable
{
    private const double IndentPerLevel = 20;

    public FileNode Node => node;
    public string Name => node.Name;
    public bool IsFolder => node.IsFolder;
    public double Indent => node.Depth * IndentPerLevel;
    public int Level => node.Depth + 1;
    public bool IsExpanded { get; internal set; }
    public bool? IsChosen => node.IsChosen;
    public string Size => showsProgress && node.IsChosen != false && node.Fraction < 1
        ? $"{Format.Percent(node.Fraction)} of {Format.Size(node.Size)}"
        : Format.Size(node.Size);

    /// <summary>For screen readers, which also tell whether it is checked.</summary>
    public string Spoken => $"{Name}{(IsFolder ? ", folder" : "")}, {Size}";

    internal void Refresh()
    {
        Notify(nameof(IsChosen));
        Notify(nameof(Size));
        Notify(nameof(Spoken));
        Notify(nameof(IsExpanded));
    }
}

/// <summary>The files of a torrent as a tree with check marks, flattened to rows.</summary>
public sealed class FilesViewModel(bool showsProgress) : Observable
{
    /// <summary>More of them start with closed folders.</summary>
    private const int FewFiles = 50;

    private FileTree? tree;

    /// <summary>The user has chosen other files.</summary>
    public event Action? ChoiceChanged;

    public ObservableCollection<FileRow> Rows { get; } = [];
    public bool HasFiles => tree is { Files: > 0 };
    public bool HasSeveral => tree is { Files: > 1 };
    public IReadOnlyList<uint> Chosen => tree?.Chosen ?? [];
    public ulong ChosenSize => tree?.ChosenSize ?? 0;
    public bool AreAllChosen => tree is null || tree.ChosenFiles == tree.Files;

    /// <summary>"3 of 5 files, 1.2 GB"</summary>
    public string Summary => tree is null ? "" : AreAllChosen
        ? $"{Format.Count(tree.Files, "file", "files")}, {Format.Size(ChosenSize)}"
        : $"{tree.ChosenFiles} of {Format.Count(tree.Files, "file", "files")}, {Format.Size(ChosenSize)}";

    /// <summary>Keeps rows and check marks if these are the files that it shows already.</summary>
    public void Show(IReadOnlyList<TorrentFile> files)
    {
        if (tree is null || !tree.Update(files))
        {
            tree = files.Count > 0 ? new FileTree(files) : null;
            Rows.Clear();
            foreach (var node in tree?.Roots ?? [])
            {
                Rows.Add(new FileRow(node, showsProgress));
            }
            // A single folder around everything only hides what matters.
            for (var index = 0; index < Rows.Count; index++)
            {
                if (Rows[index].IsFolder && (files.Count <= FewFiles || Rows.Count == 1))
                {
                    Toggle(Rows[index]);
                }
            }
        }
        Refresh();
    }

    /// <summary>Opens or closes a folder.</summary>
    public void Toggle(FileRow row)
    {
        var position = Rows.IndexOf(row);
        if (!row.IsFolder || position < 0)
        {
            return;
        }
        row.IsExpanded = !row.IsExpanded;
        if (row.IsExpanded)
        {
            foreach (var child in row.Node.Children)
            {
                Rows.Insert(++position, new FileRow(child, showsProgress));
            }
        }
        else
        {
            while (position + 1 < Rows.Count && Rows[position + 1].Level > row.Level)
            {
                Rows.RemoveAt(position + 1);
            }
        }
        row.Refresh();
    }

    public void Choose(FileRow row, bool isChosen)
    {
        tree?.Choose(row.Node, isChosen);
        Refresh();
        ChoiceChanged?.Invoke();
    }

    /// <summary>Everything, or nothing if everything is chosen already.</summary>
    public void ChooseAll()
    {
        var isChosen = !AreAllChosen;
        tree?.Roots.ForEach(node => tree.Choose(node, isChosen));
        Refresh();
        ChoiceChanged?.Invoke();
    }

    private void Refresh()
    {
        foreach (var row in Rows)
        {
            row.Refresh();
        }
        Notify(nameof(HasFiles));
        Notify(nameof(HasSeveral));
        Notify(nameof(AreAllChosen));
        Notify(nameof(Summary));
    }
}
