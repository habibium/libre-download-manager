using System.Collections.ObjectModel;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>Hours of the week, with a switch, the days, and a beginning and end.</summary>
public sealed class TimeWindowViewModel : Observable
{
    private static readonly string[] Names = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

    private TimeWindow window = new();

    public TimeWindowViewModel() =>
        Days = [.. Names.Select((name, index) => new DayChoice(this, index, name))];

    /// <summary>The user has chosen something else.</summary>
    public event Action? Changed;

    public ObservableCollection<DayChoice> Days { get; }
    public TimeWindow Value => window;

    public bool IsOn { get => window.IsOn; set => Change(window with { IsOn = value }); }

    public TimeSpan From
    {
        get => TimeSpan.FromMinutes(window.From);
        set => Change(window with { From = (ushort)value.TotalMinutes });
    }

    public TimeSpan To
    {
        get => TimeSpan.FromMinutes(window.To);
        set => Change(window with { To = (ushort)value.TotalMinutes });
    }

    /// <summary>"Every day, 23:00 to 07:00 of the next day"</summary>
    public string Summary
    {
        get
        {
            var hours = window.From == window.To
                ? "the whole day"
                : $"{Moment.OfDay(window.From)} to {Moment.OfDay(window.To)}{(window.To < window.From ? " of the next day" : "")}";
            return $"{DescribeDays()}, {hours}";
        }
    }

    /// <summary>Shows other hours without raising <see cref="Changed"/>.</summary>
    public void Load(TimeWindow changed)
    {
        if (changed != window)
        {
            window = changed;
            Refresh();
        }
    }

    internal bool Has(int day) => (window.Days & (1 << day)) != 0;

    /// <summary>The last day stays, because a window without any would never open.</summary>
    internal void Choose(int day, bool isChosen)
    {
        var days = isChosen ? window.Days | (1 << day) : window.Days & ~(1 << day);
        if (days == 0)
        {
            Refresh();
        }
        else
        {
            Change(window with { Days = (byte)days });
        }
    }

    private string DescribeDays() => window.Days switch
    {
        TimeWindow.EveryDay => "Every day",
        0b001_1111 => "Monday to Friday",
        0b110_0000 => "Saturday and Sunday",
        _ => string.Join(", ", Days.Where(day => day.IsChosen).Select(day => day.ShortName)),
    };

    private void Change(TimeWindow changed)
    {
        if (changed != window)
        {
            window = changed;
            Refresh();
            Changed?.Invoke();
        }
    }

    private void Refresh()
    {
        foreach (var name in (ReadOnlySpan<string>)[nameof(IsOn), nameof(From), nameof(To), nameof(Summary)])
        {
            Notify(name);
        }
        foreach (var day in Days)
        {
            day.Refresh();
        }
    }
}

public sealed class DayChoice(TimeWindowViewModel window, int index, string name) : Observable
{
    public string Name => name;
    public string ShortName => name[..3];
    public bool IsChosen { get => window.Has(index); set => window.Choose(index, value); }

    internal void Refresh() => Notify(nameof(IsChosen));
}
