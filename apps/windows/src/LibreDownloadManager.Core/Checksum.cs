namespace LibreDownloadManager.Core;

/// <summary>A published checksum, recognised in whatever form it was copied.</summary>
/// <param name="Kind">"SHA-256"</param>
/// <param name="Value">As the engine wants it, such as <c>sha256:9f86d0…</c>.</param>
public sealed record Checksum(string Kind, string Value)
{
    private static readonly (string Prefix, string Kind, int Digits)[] Kinds =
        [("md5", "MD5", 32), ("sha1", "SHA-1", 40), ("sha256", "SHA-256", 64), ("sha512", "SHA-512", 128)];

    /// <summary>Both are null if there is nothing yet. A problem says what is wrong.</summary>
    public static (Checksum? Checksum, string? Problem) Read(string text)
    {
        text = text.Trim();
        if (text.Length == 0)
        {
            return (null, null);
        }
        var named = KindNamedIn(text);
        // The longest, because file names next to a checksum may look like short ones.
        var digits = Digits(text).MaxBy(part => part.Length) ?? "";
        foreach (var (prefix, kind, length) in Kinds)
        {
            if (digits.Length == length)
            {
                return named is not null && named != prefix
                    ? (null, $"This is as long as {kind}")
                    : (new Checksum(kind, $"{prefix}:{digits.ToLowerInvariant()}"), null);
            }
        }
        if (named is not null && FromBase64(text, named) is { } checksum)
        {
            return (checksum, null);
        }
        if (digits.Length == 96 && named is null or "sha512")
        {
            return (null, "SHA-384 cannot be checked");
        }
        return (null, ProblemOf(text, digits, named));
    }

    /// <summary>Splits what the engine reports into the kind and the digits.</summary>
    public static (string Kind, string Digits) Split(string value)
    {
        var colon = value.IndexOf(':', StringComparison.Ordinal);
        if (colon < 0)
        {
            return ("Checksum", value);
        }
        var prefix = value[..colon];
        var kind = Kinds.FirstOrDefault(kind => kind.Prefix == prefix).Kind ?? prefix;
        return (kind, value[(colon + 1)..]);
    }

    private static string ProblemOf(string text, string digits, string? named)
    {
        var closest = Kinds.FirstOrDefault(kind => kind.Prefix == named);
        if (closest.Kind is null)
        {
            closest = Kinds.FirstOrDefault(kind => kind.Digits > digits.Length);
        }
        var looksLikeOne = digits.Length >= 8 && digits.Length * 2 > text.Length;
        return closest.Kind is not null && looksLikeOne
            ? $"{digits.Length} of the {closest.Digits} characters of {closest.Kind}"
            : "Not a checksum";
    }

    private static IEnumerable<string> Digits(string text)
    {
        var start = 0;
        for (var end = 0; end <= text.Length; end++)
        {
            if (end == text.Length || !char.IsAsciiHexDigit(text[end]))
            {
                yield return text[start..end];
                start = end + 1;
            }
        }
    }

    /// <summary>"sha256:…", "SHA-256 (file.iso) = …", "sha256-…"</summary>
    private static string? KindNamedIn(string text)
    {
        var start = string.Concat(text.Where(c => c is not ('-' or '_' or ' ')).Take(6)).ToLowerInvariant();
        return Kinds.Select(kind => kind.Prefix).Where(start.StartsWith).MaxBy(prefix => prefix.Length);
    }

    /// <summary>As on websites that use subresource integrity.</summary>
    private static Checksum? FromBase64(string text, string prefix)
    {
        var separator = text.IndexOfAny(['-', ':', '=']);
        var encoded = text[(separator + 1)..].Trim();
        var bytes = new byte[encoded.Length];
        var (_, kind, digits) = Kinds.First(kind => kind.Prefix == prefix);
        return separator > 0 && Convert.TryFromBase64String(encoded, bytes, out var length) && length == digits / 2
            ? new Checksum(kind, $"{prefix}:{Convert.ToHexStringLower(bytes.AsSpan(0, length))}")
            : null;
    }
}
