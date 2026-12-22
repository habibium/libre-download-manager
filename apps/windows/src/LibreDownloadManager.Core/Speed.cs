using System.Buffers;
using System.Globalization;

namespace LibreDownloadManager.Core;

/// <summary>Speed limits as text, with the units of <c>crates/ldm-types/src/format.rs</c>.</summary>
public static class Speed
{
    public const ulong DefaultLimit = 1_000_000;
    public const ulong LowestLimit = 1_000;
    public const ulong HighestLimit = 10_000_000_000;

    private static readonly SearchValues<char> NumberCharacters = SearchValues.Create("0123456789.");
    private static readonly string[] Units = ["B", "kB", "MB", "GB", "TB", "PB"];

    public static string Format(ulong bytesPerSecond)
    {
        double value = bytesPerSecond;
        var unit = 0;
        // 999.95 would round up to "1000.0", so switch units just before that.
        while (value >= 999.95 && unit < Units.Length - 1)
        {
            value /= 1000;
            unit++;
        }
        var number = unit == 0 ? $"{bytesPerSecond}" : value.ToString("F1", CultureInfo.InvariantCulture);
        return $"{number} {Units[unit]}/s";
    }

    /// <summary>
    /// Reads "500k", "1.5 MB/s" or "2,5". A number without a unit takes the unit of the value shown
    /// before. Null if the text is not a speed.
    /// </summary>
    public static ulong? Parse(string text, ulong current)
    {
        text = text.Trim().Replace(',', '.').ToLowerInvariant();
        if (text.EndsWith("/s", StringComparison.Ordinal))
        {
            text = text[..^2].TrimEnd();
        }
        var digits = text.AsSpan().IndexOfAnyExcept(NumberCharacters);
        var (number, unit) = digits < 0 ? (text, "") : (text[..digits], text[digits..].Trim());
        if (unit.Length == 0)
        {
            var shown = Format(current);
            unit = shown[(shown.IndexOf(' ') + 1)..^2].ToLowerInvariant();
        }
        double? factor = unit switch
        {
            "b" => 1,
            "k" or "kb" => 1e3,
            "m" or "mb" => 1e6,
            "g" or "gb" => 1e9,
            "ki" or "kib" => 1024,
            "mi" or "mib" => 1024 * 1024,
            "gi" or "gib" => 1024 * 1024 * 1024,
            _ => null,
        };
        return factor is not null
            && double.TryParse(number, NumberStyles.AllowDecimalPoint, CultureInfo.InvariantCulture, out var value)
            ? (ulong)Math.Clamp(Math.Round(value * factor.Value), LowestLimit, HighestLimit)
            : null;
    }
}
