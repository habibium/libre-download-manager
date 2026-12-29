namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A day and a time at which something starts, in local time.</summary>
public sealed class MomentViewModel : Observable
{
    private readonly TimeProvider clock;
    private DateTime day;
    private TimeSpan time;

    /// <param name="start">Unix seconds. Without it, the next full hour.</param>
    public MomentViewModel(long? start = null, TimeProvider? clock = null)
    {
        this.clock = clock ?? TimeProvider.System;
        var at = start is { } seconds
            ? TimeZoneInfo.ConvertTime(DateTimeOffset.FromUnixTimeSeconds(seconds), this.clock.LocalTimeZone)
            : this.clock.GetLocalNow().AddHours(1);
        (day, time) = (at.Date, new TimeSpan(at.Hour, start is null ? 0 : at.Minute, 0));
    }

    /// <summary>A date picker can be emptied, which means nothing here.</summary>
    public DateTimeOffset? Day
    {
        get => new DateTimeOffset(DateTime.SpecifyKind(day, DateTimeKind.Unspecified), OffsetOf(day));
        set
        {
            if (value is { } chosen && Set(ref day, chosen.Date))
            {
                Notify(nameof(Note));
            }
        }
    }

    public TimeSpan Time
    {
        get => time;
        set
        {
            if (Set(ref time, value))
            {
                Notify(nameof(Note));
            }
        }
    }

    /// <summary>Unix seconds.</summary>
    public long Value
    {
        get
        {
            var at = DateTime.SpecifyKind(day + time, DateTimeKind.Unspecified);
            return new DateTimeOffset(at, OffsetOf(at)).ToUnixTimeSeconds();
        }
    }

    public bool IsOver => Value <= clock.GetUtcNow().ToUnixTimeSeconds();

    public string Note => IsOver
        ? "This time has passed, so it starts at once"
        : $"Starts in {Format.Duration((ulong)Math.Max(Value - clock.GetUtcNow().ToUnixTimeSeconds(), 60) / 60 * 60)}";

    private TimeSpan OffsetOf(DateTime at) =>
        clock.LocalTimeZone.GetUtcOffset(DateTime.SpecifyKind(at, DateTimeKind.Unspecified));
}
