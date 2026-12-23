using System.Globalization;
using System.Text;
using LibreDownloadManager.Core.Charts;

namespace LibreDownloadManager.Core.Tests.Support;

/// <summary>Turns a chart into a picture file, to look at it without Windows.</summary>
internal static class Svg
{
    /// <summary>About as wide as Segoe UI in this size.</summary>
    public sealed class Ruler : IRuler
    {
        public double LineHeight => 16;
        public double WidthOf(string text) => text.Length * 6.2;
    }

    private static readonly Dictionary<Ink, string> Light = new()
    {
        [Ink.Received] = "#005FB8", [Ink.Sent] = "#D9730D", [Ink.Grid] = "#E0E0E0", [Ink.Track] = "#E3E3E3",
        [Ink.Dim] = "#5D5D5D", [Ink.Strong] = "#1A1A1A",
    };

    private static readonly Dictionary<Ink, string> Dark = new()
    {
        [Ink.Received] = "#60CDFF", [Ink.Sent] = "#C97B3D", [Ink.Grid] = "#3D3D3D", [Ink.Track] = "#454545",
        [Ink.Dim] = "#CFCFCF", [Ink.Strong] = "#FFFFFF",
    };

    /// <summary>Only with <c>LDM_CHARTS</c>, the folder for the pictures.</summary>
    public static void Save(string name, Figure figure, double width, int? marked = null)
    {
        if (Environment.GetEnvironmentVariable("LDM_CHARTS") is not { Length: > 0 } folder)
        {
            return;
        }
        var ruler = new Ruler();
        foreach (var (theme, inks, ground) in new[] { ("light", Light, "#FBFBFB"), ("dark", Dark, "#2B2B2B") })
        {
            var picture = figure.Draw(width, ruler, marked);
            var height = figure.Height(width, ruler);
            var svg = new StringBuilder();
            svg.Append(CultureInfo.InvariantCulture, $"""
                <svg xmlns="http://www.w3.org/2000/svg" width="{width + 32}" height="{height + 32}" viewBox="-16 -16 {width + 32} {height + 32}">
                <rect x="-16" y="-16" width="{width + 32}" height="{height + 32}" fill="{ground}"/>
                """);
            foreach (var layer in picture.Layers.Where(layer => layer.Data.Length > 0))
            {
                var color = inks[layer.Ink];
                var paint = layer.Style == LayerStyle.Fill
                    ? $"fill=\"{color}\""
                    : string.Create(CultureInfo.InvariantCulture, $"fill=\"none\" stroke=\"{color}\" stroke-width=\"{layer.Thickness}\" stroke-linejoin=\"round\"")
                        + (layer.Style == LayerStyle.Dashes ? " stroke-dasharray=\"6 4\"" : "");
                svg.Append(CultureInfo.InvariantCulture, $"<path d=\"{layer.Data}\" {paint} opacity=\"{layer.Opacity}\"/>\n");
            }
            foreach (var label in picture.Labels)
            {
                svg.Append(CultureInfo.InvariantCulture, $"<text x=\"{label.X}\" y=\"{label.Y + 12}\" font-family=\"Noto Sans\" font-size=\"12\" fill=\"{inks[Ink.Dim]}\">{label.Text}</text>\n");
            }
            File.WriteAllText(Path.Combine(folder, $"{name}-{theme}.svg"), svg.Append("</svg>").ToString());
        }
    }
}
