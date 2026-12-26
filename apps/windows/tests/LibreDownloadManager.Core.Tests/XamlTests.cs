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

    /// <summary>The resources of WinUI itself, or null where its package was never restored.</summary>
    private static HashSet<string>? Known()
    {
        var packages = Environment.GetEnvironmentVariable("NUGET_PACKAGES")
            ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".nuget", "packages");
        var folder = Path.Combine(packages, "microsoft.windowsappsdk.winui");
        return Directory.Exists(folder)
            && Directory.GetFiles(folder, "generic.xaml", SearchOption.AllDirectories).FirstOrDefault() is { } themes
            ? KeysOf(themes)
            : null;
    }

    [Theory]
    [MemberData(nameof(Files))]
    public void Every_resource_exists(string file)
    {
        if (Known() is not { } known)
        {
            Assert.Skip("WinUI is not restored here");
            return;
        }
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
