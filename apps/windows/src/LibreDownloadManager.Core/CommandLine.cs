using System.Text;

namespace LibreDownloadManager.Core;

/// <summary>A program and its arguments as one line, with quotes around what holds spaces.</summary>
public static class CommandLine
{
    public static IReadOnlyList<string> Split(string text)
    {
        var parts = new List<string>();
        var current = new StringBuilder();
        var (isQuoted, hasPart) = (false, false);
        foreach (var character in text)
        {
            if (character == '"')
            {
                isQuoted = !isQuoted;
                hasPart = true;
            }
            else if (!char.IsWhiteSpace(character) || isQuoted)
            {
                current.Append(character);
                hasPart = true;
            }
            else
            {
                Take();
            }
        }
        Take();
        return parts;

        void Take()
        {
            if (hasPart)
            {
                parts.Add(current.ToString());
            }
            current.Clear();
            hasPart = false;
        }
    }

    public static string Join(IEnumerable<string> parts) => string.Join(' ', parts.Select(
        part => part.Length == 0 || part.Any(char.IsWhiteSpace) ? $"\"{part}\"" : part));
}
