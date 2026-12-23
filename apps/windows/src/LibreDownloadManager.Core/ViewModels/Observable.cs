using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Runtime.CompilerServices;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Base of everything the views bind to. Used on the UI thread only.</summary>
public abstract class Observable : INotifyPropertyChanged
{
    public event PropertyChangedEventHandler? PropertyChanged;

    protected bool Set<T>(ref T field, T value, [CallerMemberName] string name = "")
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return false;
        }
        field = value;
        Notify(name);
        return true;
    }

    protected void Notify(string name) => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

    /// <summary>
    /// Shows new items in the rows that are already there, so that a list that changes once a second
    /// keeps its focus and does not flicker.
    /// </summary>
    protected static void Show<TItem, TRow>(
        IReadOnlyList<TItem> items, ObservableCollection<TRow> rows, Func<TRow> create, Action<TRow, TItem> show)
    {
        for (var index = 0; index < items.Count; index++)
        {
            var row = index < rows.Count ? rows[index] : create();
            show(row, items[index]);
            if (index == rows.Count)
            {
                rows.Add(row);
            }
        }
        while (rows.Count > items.Count)
        {
            rows.RemoveAt(rows.Count - 1);
        }
    }
}
