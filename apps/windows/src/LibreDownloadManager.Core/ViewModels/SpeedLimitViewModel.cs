namespace LibreDownloadManager.Core.ViewModels;

/// <summary>The switch and the field that set a speed limit, wherever one can be set.</summary>
public sealed class SpeedLimitViewModel : Observable
{
    private bool isLimited;
    private ulong maximum = SpeedInput.Default;
    private string text = Format.Speed(SpeedInput.Default);

    /// <summary>The user has settled on another limit.</summary>
    public event Action? Changed;

    /// <summary>Bytes per second; 0 means unlimited.</summary>
    public ulong Value => IsLimited ? maximum : 0;

    public bool IsLimited
    {
        get => isLimited;
        set
        {
            if (Set(ref isLimited, value))
            {
                Changed?.Invoke();
            }
        }
    }

    /// <summary>May be anything while the user types. <see cref="Commit"/> gives it a meaning.</summary>
    public string Text
    {
        get => text;
        set => Set(ref text, value);
    }

    /// <summary>Accepts what was typed, or puts the last limit back if it is not a speed.</summary>
    public void Commit()
    {
        var typed = Text == Format.Speed(maximum) ? maximum : SpeedInput.Parse(Text, maximum) ?? maximum;
        var changed = typed != maximum;
        maximum = typed;
        Text = Format.Speed(maximum);
        if (changed && IsLimited)
        {
            Changed?.Invoke();
        }
    }

    /// <summary>Shows a limit without raising <see cref="Changed"/>.</summary>
    public void Load(ulong limit)
    {
        if (limit > 0)
        {
            maximum = limit;
            Text = Format.Speed(limit);
        }
        Set(ref isLimited, limit > 0, nameof(IsLimited));
    }
}
