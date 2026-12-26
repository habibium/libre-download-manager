using System.Collections.ObjectModel;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Something with a check mark.</summary>
/// <param name="position">In the list that it was made from.</param>
public sealed class ChoiceRow(int position, string name, string detail, bool isChosen) : Observable
{
    private bool isChosen = isChosen;

    public int Position => position;
    public string Name => name;
    /// <summary>May be empty.</summary>
    public string Detail => detail;
    public string Spoken => detail.Length > 0 ? $"{name}, {detail}" : name;

    public bool IsChosen { get => isChosen; internal set => Set(ref isChosen, value); }
}

/// <summary>A list to choose from, of which a filter may show only a part.</summary>
/// <param name="one">What it is a list of, such as "video".</param>
public sealed class ChoicesViewModel(string one, string several) : Observable
{
    private IReadOnlyList<ChoiceRow> all = [];
    private Func<ChoiceRow, bool>? filter;

    public event Action? ChoiceChanged;

    /// <summary>Those that pass the filter. Another collection each time, since thousands may come and go at once.</summary>
    public ObservableCollection<ChoiceRow> Rows { get; private set; } = [];

    public bool HasAny => all.Count > 0;
    public bool HasSeveral => all.Count > 1;
    public int ChosenCount { get; private set; }
    /// <summary>Positions in the list that was shown, in its order.</summary>
    public IReadOnlyList<int> Chosen => [.. all.Where(row => row.IsChosen).Select(row => row.Position)];

    /// <summary>Of those in view: all, none, or null for some.</summary>
    public bool? Mark => Rows.Count(row => row.IsChosen) switch
    {
        0 => false,
        var count when count == Rows.Count => true,
        _ => null,
    };

    /// <summary>"All 24 videos" or "3 of 24 videos"</summary>
    public string Summary => ChosenCount == all.Count && all.Count > 1
        ? $"All {Format.Count(all.Count, one, several)}"
        : $"{ChosenCount:N0} of {Format.Count(all.Count, one, several)}";

    public void Show(IEnumerable<(string Name, string Detail)> items, Func<int, bool> isChosen)
    {
        all = [.. items.Select((item, position) => new ChoiceRow(position, item.Name, item.Detail, isChosen(position)))];
        Filter(null);
        Count();
    }

    public void Clear() => Show([], _ => false);

    /// <summary>Null shows everything. What is out of view keeps its check mark.</summary>
    public void Filter(Func<ChoiceRow, bool>? wanted)
    {
        filter = wanted;
        Rows = new ObservableCollection<ChoiceRow>(filter is null ? all : all.Where(filter));
        Notify(nameof(Rows));
        Notify(nameof(Mark));
    }

    public void Choose(ChoiceRow row, bool isChosen)
    {
        row.IsChosen = isChosen;
        Count();
        ChoiceChanged?.Invoke();
    }

    /// <summary>Everything in view, or nothing of it if all is chosen already.</summary>
    public void ChooseAll()
    {
        var isChosen = Mark != true;
        foreach (var row in Rows)
        {
            row.IsChosen = isChosen;
        }
        Count();
        ChoiceChanged?.Invoke();
    }

    private void Count()
    {
        ChosenCount = all.Count(row => row.IsChosen);
        foreach (var name in (ReadOnlySpan<string>)
            [nameof(HasAny), nameof(HasSeveral), nameof(ChosenCount), nameof(Mark), nameof(Summary)])
        {
            Notify(name);
        }
    }
}
