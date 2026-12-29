using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

public enum Filter
{
    All,
    Active,
    Finished,
}

/// <summary>A category that some downloads belong to.</summary>
public sealed record CategoryTab(string Id, string Name, int Count);

/// <summary>All downloads, newest first, and those of them that pass the filter and the search.</summary>
public sealed class DownloadList : Observable
{
    private readonly List<DownloadViewModel> all = [];
    private readonly Dictionary<ulong, DownloadViewModel> byId = [];
    /// <summary>Newest progress per download that is not drawn yet.</summary>
    private readonly Dictionary<ulong, DownloadInfo> progress = [];
    private readonly HashSet<ulong> hidden = [];
    private Filter filter;
    private string? category;
    private string search = "";
    private IReadOnlyList<Category> known = [];
    private bool isClosed;

    /// <summary>Downloads have come or gone, or changed their state.</summary>
    public event Action? Changed;

    public ObservableCollection<DownloadViewModel> Visible { get; } = [];

    /// <summary>Without those that the user has just removed.</summary>
    public IEnumerable<DownloadViewModel> Present => all.Where(download => !hidden.Contains(download.Id));

    public IEnumerable<DownloadInfo> Infos => Present.Select(download => download.Info);
    public bool IsEmpty => all.Count == hidden.Count;
    public ulong? Newest => all.Count > 0 ? all[0].Id : null;

    public string AllLabel => $"All {Infos.Count()}";
    public string ActiveLabel => $"Active {Infos.Count(info => !info.State.IsFinished)}";
    public string FinishedLabel => $"Finished {Infos.Count(info => info.State.IsFinished)}";

    public Filter Filter
    {
        get => filter;
        set
        {
            if (Set(ref filter, value))
            {
                Refresh();
            }
        }
    }

    /// <summary>Those that have downloads, in the order of the settings.</summary>
    public IReadOnlyList<CategoryTab> Categories { get; private set; } = [];
    public bool HasCategories => Categories.Count > 0;

    /// <summary><see cref="Protocol.Category.Id"/>, or null for all. Counts next to <see cref="Filter"/>.</summary>
    public string? Category
    {
        get => category;
        set
        {
            if (Set(ref category, value))
            {
                Refresh();
            }
        }
    }

    public string CategoryLabel => Categories.FirstOrDefault(tab => tab.Id == Category)?.Name ?? "All types";

    /// <summary>The hours for downloads have ended or begun.</summary>
    internal bool IsClosed
    {
        set
        {
            isClosed = value;
            all.ForEach(download => download.IsClosed = value);
        }
    }

    internal void Know(IReadOnlyList<Category> categories)
    {
        if (!categories.SequenceEqual(known))
        {
            known = categories;
            Refresh();
        }
    }

    public string Search
    {
        get => search;
        set
        {
            if (Set(ref search, value))
            {
                Refresh();
            }
        }
    }

    public DownloadViewModel? Find(ulong id) => byId.GetValueOrDefault(id);

    /// <summary>Returns whether the update was mere progress, which waits for <see cref="DrawProgress"/>.</summary>
    public bool Update(DownloadInfo info)
    {
        if (byId.TryGetValue(info.Id, out var known) && known.IsMereProgress(info))
        {
            progress[info.Id] = info;
            return true;
        }
        Upsert(info);
        return false;
    }

    public void Upsert(DownloadInfo info)
    {
        progress.Remove(info.Id);
        if (byId.TryGetValue(info.Id, out var known))
        {
            known.Update(info);
        }
        else
        {
            var download = new DownloadViewModel(info) { IsClosed = isClosed };
            byId.Add(info.Id, download);
            var position = all.FindIndex(other => other.Id < info.Id);
            all.Insert(position < 0 ? all.Count : position, download);
        }
        Refresh();
    }

    public void DrawProgress()
    {
        foreach (var (id, info) in progress)
        {
            byId[id].Update(info);
        }
        progress.Clear();
    }

    public void Remove(ulong id)
    {
        progress.Remove(id);
        hidden.Remove(id);
        if (byId.Remove(id, out var removed))
        {
            all.Remove(removed);
            Visible.Remove(removed);
            Refresh();
        }
    }

    /// <summary>Takes them out of view, as if they had been removed.</summary>
    public void Hide(IEnumerable<ulong> ids)
    {
        hidden.UnionWith(ids);
        Refresh();
    }

    public void Unhide(IEnumerable<ulong> ids)
    {
        hidden.ExceptWith(ids);
        Refresh();
    }

    /// <summary>
    /// Entries that stay keep their object, so that the list keeps its rows, focus and scroll position.
    /// </summary>
    public void ReplaceAll(IReadOnlyList<DownloadInfo> snapshot)
    {
        progress.Clear();
        all.Clear();
        foreach (var info in snapshot.OrderByDescending(info => info.Id))
        {
            if (byId.TryGetValue(info.Id, out var known))
            {
                known.Update(info);
            }
            all.Add(known ?? new DownloadViewModel(info) { IsClosed = isClosed });
        }
        byId.Clear();
        foreach (var download in all)
        {
            byId.Add(download.Id, download);
        }
        hidden.IntersectWith(byId.Keys);
        for (var position = Visible.Count - 1; position >= 0; position--)
        {
            if (!byId.ContainsKey(Visible[position].Id))
            {
                Visible.RemoveAt(position);
            }
        }
        Refresh();
    }

    private void Refresh()
    {
        if (IsEmpty)
        {
            Set(ref search, "", nameof(Search));
            Set(ref filter, Filter.All, nameof(Filter));
        }
        SortCategories();
        var wanted = Search.Trim();
        var position = 0;
        // Both lists have the same order, so one pass finds every difference.
        foreach (var download in all)
        {
            var isShown = position < Visible.Count && Visible[position] == download;
            if (Accepts(download))
            {
                if (!isShown)
                {
                    Visible.Insert(position, download);
                }
                position++;
            }
            else if (isShown)
            {
                Visible.RemoveAt(position);
            }
        }
        Notify(nameof(AllLabel));
        Notify(nameof(ActiveLabel));
        Notify(nameof(FinishedLabel));
        Changed?.Invoke();

        bool Accepts(DownloadViewModel download) =>
            !hidden.Contains(download.Id)
            && Filter switch
            {
                Filter.Active => !download.Info.State.IsFinished,
                Filter.Finished => download.Info.State.IsFinished,
                _ => true,
            }
            && (Category is null || download.Info.Category == Category)
            && download.Filename.Contains(wanted, StringComparison.OrdinalIgnoreCase);
    }

    private void SortCategories()
    {
        var counts = Infos.Where(info => info.Category is not null).CountBy(info => info.Category!).ToDictionary();
        List<CategoryTab> present =
        [
            .. known.Where(category => counts.ContainsKey(category.Id))
                .Select(category => new CategoryTab(category.Id, category.Name, counts[category.Id])),
        ];
        if (Category is not null && present.All(tab => tab.Id != Category))
        {
            Set(ref category, null, nameof(Category));
        }
        if (!present.SequenceEqual(Categories))
        {
            Categories = present;
            Notify(nameof(Categories));
            Notify(nameof(HasCategories));
        }
        Notify(nameof(CategoryLabel));
    }
}
