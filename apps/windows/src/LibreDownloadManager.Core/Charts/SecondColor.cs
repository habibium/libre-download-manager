namespace LibreDownloadManager.Core.Charts;

public readonly record struct Rgb(byte Red, byte Green, byte Blue);

/// <summary>The colour of what is sent, next to the accent colour that the user has chosen.</summary>
public static class SecondColor
{
    /// <summary>
    /// Orange for cool accents and blue for warm ones. Green counts as warm, because people with a
    /// common kind of colour blindness cannot tell it from orange.
    /// </summary>
    public static Rgb For(Rgb accent, bool isDark) => (IsWarm(accent), isDark) switch
    {
        (false, false) => new Rgb(0xC2, 0x5E, 0x0C),
        (false, true) => new Rgb(0xE8, 0x8A, 0x3C),
        (true, false) => new Rgb(0x1F, 0x6F, 0xC4),
        (true, true) => new Rgb(0x6C, 0xB2, 0xF7),
    };

    /// <summary>From red over yellow to green.</summary>
    internal static bool IsWarm(Rgb color)
    {
        var (red, green, blue) = ((double)color.Red, (double)color.Green, (double)color.Blue);
        var highest = Math.Max(red, Math.Max(green, blue));
        var range = highest - Math.Min(red, Math.Min(green, blue));
        if (range < 24)
        {
            // Grey goes with both.
            return false;
        }
        var hue = highest == red ? (green - blue) / range : highest == green ? 2 + (blue - red) / range : 4 + (red - green) / range;
        hue = (hue * 60 + 360) % 360;
        return hue is < 160 or > 325;
    }
}
