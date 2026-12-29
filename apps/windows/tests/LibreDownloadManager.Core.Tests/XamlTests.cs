using System.Text;
using System.Text.RegularExpressions;
using System.Xml.Linq;

namespace LibreDownloadManager.Core.Tests;

/// <summary>
/// What the XAML compiler does not check, because it only shows when a view opens: names of resources, and
/// names for screen readers.
/// </summary>
public partial class XamlTests
{
    private static readonly XNamespace X = "http://schemas.microsoft.com/winfx/2006/xaml";
    private static readonly string Views = Path.Combine(Folder("apps"), "windows", "src", "LibreDownloadManager");

    /// <summary>Show nothing that a screen reader could take for a name.</summary>
    private static readonly HashSet<string> Fields =
    [
        "TextBox", "FieldBox", "SpeedBox", "PasswordBox", "NumberBox", "ComboBox", "ToggleSwitch", "TimePicker", "CalendarDatePicker",
        "AutoSuggestBox", "ProgressBar",
    ];

    public static TheoryData<string> Files => [.. Directory.GetFiles(Views, "*.xaml").Select(file => Path.GetFileName(file)!)];

    private static string Folder(string name)
    {
        var folder = new DirectoryInfo(AppContext.BaseDirectory);
        while (!Directory.Exists(Path.Combine(folder.FullName, name)))
        {
            folder = folder.Parent ?? throw new DirectoryNotFoundException("The tests run outside the repository");
        }
        return Path.Combine(folder.FullName, name);
    }

    private static HashSet<string> KeysOf(string file) =>
        [.. XDocument.Load(file).Descendants().Select(element => (string?)element.Attribute(X + "Key")).OfType<string>()];

    private static readonly Lazy<HashSet<string>?> OfWinUI = new(FindInWinUI);

    /// <summary>
    /// The resources of WinUI that an app can use, or null where its package was never restored. The readable file also
    /// has styles that only the controls themselves find, and a page that names one of those does not open.
    /// </summary>
    private static HashSet<string>? FindInWinUI()
    {
        var packages = Environment.GetEnvironmentVariable("NUGET_PACKAGES")
            ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".nuget", "packages");
        var folder = Path.Combine(packages, "microsoft.windowsappsdk.winui");
        if (!Directory.Exists(folder)
            || Directory.GetFiles(folder, "generic.xaml", SearchOption.AllDirectories).FirstOrDefault() is not { } themes
            || Directory.GetFiles(folder, "Microsoft.UI.Xaml.Controls.pri", SearchOption.AllDirectories).FirstOrDefault() is not { } compiled)
        {
            return null;
        }
        var parts = PartsOf(File.ReadAllBytes(compiled)).Where(part => Has(part, "AccentButtonStyle")).ToList();
        Assert.NotEmpty(parts);
        return [.. KeysOf(themes).Where(key => parts.TrueForAll(part => Has(part, key)))];

        static bool Has(ReadOnlyMemory<byte> part, string name) => part.Span.IndexOf(Encoding.Unicode.GetBytes(name + "\0")) >= 0;
    }

    /// <summary>The compiled dictionaries in a resource index.</summary>
    private static IEnumerable<ReadOnlyMemory<byte>> PartsOf(byte[] index)
    {
        var start = index.AsSpan().IndexOf("XBF\0"u8);
        while (start >= 0)
        {
            var length = index.AsSpan(start + 4).IndexOf("XBF\0"u8);
            yield return index.AsMemory(start, length < 0 ? index.Length - start : length + 4);
            start = length < 0 ? -1 : start + 4 + length;
        }
    }

    [Theory]
    [MemberData(nameof(Files))]
    public void Every_resource_exists(string file)
    {
        if (OfWinUI.Value is not { } theirs)
        {
            Assert.Skip("WinUI is not restored here");
            return;
        }
        var known = new HashSet<string>(theirs);
        known.UnionWith(KeysOf(Path.Combine(Views, "App.xaml")));
        known.UnionWith(KeysOf(Path.Combine(Views, file)));
        var text = File.ReadAllText(Path.Combine(Views, file));
        Assert.All(Resource().Matches(text), match => Assert.Contains(match.Groups[1].Value, known));
        if (File.Exists(Path.Combine(Views, $"{file}.cs")))
        {
            var code = File.ReadAllText(Path.Combine(Views, $"{file}.cs"));
            Assert.All(InCode().Matches(code), match => Assert.Contains(match.Groups[1].Value, known));
        }
    }

    [Theory]
    [MemberData(nameof(Files))]
    public void Everything_has_a_name_for_screen_readers(string file)
    {
        var nameless = XDocument.Load(Path.Combine(Views, file)).Descendants().Where(element => element.Name.LocalName switch
        {
            // The card gives its header to the field.
            var name when Fields.Contains(name) => !Has(element, "Header") && element.Parent?.Name.LocalName != "SettingCard",
            "Button" => element.Attribute("Content") is null && !element.Descendants().Any(child => child.Name.LocalName == "TextBlock"),
            _ => false,
        } && !Has(element, "AutomationProperties.Name"));
        Assert.Empty(nameless.Select(element => element.ToString()));

        static bool Has(XElement element, string attribute) => element.Attribute(attribute) is not null;
    }

    /// <summary>Tests and other programs find controls by it.</summary>
    [Theory]
    [MemberData(nameof(Files))]
    public void Ids_are_unique(string file)
    {
        var ids = XDocument.Load(Path.Combine(Views, file)).Descendants()
            .Select(element => (string?)element.Attribute("AutomationProperties.AutomationId")).OfType<string>().ToList();
        Assert.Equal(ids.Distinct(), ids);
    }

    /// <summary>Windows itself adds the colours of the system.</summary>
    [GeneratedRegex(@"\{(?:Static|Theme)Resource (?!SystemAccentColor|SystemColor)(\w+)\}")]
    private static partial Regex Resource();

    [GeneratedRegex("""StyleOf\((?:\w+ \? )?"(\w+)""")]
    private static partial Regex InCode();
}
