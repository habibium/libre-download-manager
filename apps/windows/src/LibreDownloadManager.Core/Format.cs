using System.Buffers;
using System.Globalization;
using System.Text.RegularExpressions;

namespace LibreDownloadManager.Core;

/// <summary>Numbers as text, with the rules and units of <c>crates/ldm-types/src/format.rs</c>.</summary>
public static partial class Format
{
    /// <summary>Does not break at the end of a line.</summary>
    private const char Joined = '\u00A0';

    private static readonly string[] Units = ["B", "kB", "MB", "GB", "TB", "PB"];

    public static string Size(ulong bytes)
    {
        double value = bytes;
        var unit = 0;
        // 999.95 would round up to "1000.0", so switch units just before that.
        while (value >= 999.95 && unit < Units.Length - 1)
        {
            value /= 1000;
            unit++;
        }
        var number = unit == 0 ? $"{bytes}" : value.ToString("F1", CultureInfo.InvariantCulture);
        return $"{number} {Units[unit]}";
    }

    public static string Speed(ulong bytesPerSecond) => $"{Size(bytesPerSecond)}/s";

    public static string Duration(ulong seconds)
    {
        var (days, hours) = (seconds / 86_400, seconds / 3600 % 24);
        var (minutes, rest) = (seconds / 60 % 60, seconds % 60);
        return (days, hours, minutes) switch
        {
            (0, 0, 0) => $"{rest} s",
            (0, 0, >= 10) => $"{minutes} min",
            (0, 0, _) => rest == 0 ? $"{minutes} min" : $"{minutes} min {rest} s",
            (0, _, 0) => $"{hours} h",
            (0, _, _) => $"{hours} h {minutes} min",
            (_, 0, _) => $"{days} d",
            _ => $"{days} d {hours} h",
        };
    }

    /// <summary>Never "0%" for something or "100%" for less than everything.</summary>
    public static string Percent(double fraction) => (fraction * 100) switch
    {
        > 0 and < 1 => $"under 1{Joined}%",
        var percent => $"{Math.Floor(percent)}{Joined}%",
    };

    public static string Count(long count, string one, string several) => $"{count:N0} {(count == 1 ? one : several)}";

    /// <summary>Keeps every number on one line with its unit, for texts that may wrap.</summary>
    public static string Unbroken(string text) => Unit().Replace(text, $"$1{Joined}");

    /// <summary>Errors of the engine start in lower case, as parts of a sentence.</summary>
    public static string Sentence(string text) =>
        text.Length == 0 ? text : char.ToUpperInvariant(text[0]) + text[1..];

    [GeneratedRegex(@"(\d) (?=(?:[kMGTP]?B|s|min|h|d)\b)")]
    private static partial Regex Unit();
}

/// <summary>What the user may enter as a speed limit.</summary>
public static class SpeedInput
{
    public const ulong Default = 1_000_000;
    public const ulong Lowest = 1_000;
    public const ulong Highest = 10_000_000_000;

    private static readonly SearchValues<char> NumberCharacters = SearchValues.Create("0123456789.");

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
            var shown = Format.Speed(current);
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
            ? (ulong)Math.Clamp(Math.Round(value * factor.Value), Lowest, Highest)
            : null;
    }
}
