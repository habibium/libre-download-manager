using LibreDownloadManager.Core.Charts;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A figure above a chart: the value first, then what it is.</summary>
/// <param name="Ink">Names the line in the chart, if there are several.</param>
public sealed record Number(string Value, string Label, Ink? Ink = null);

public sealed class NumberRow : Observable
{
    private Number number = new("", "");

    public string Value => number.Value;
    public string Label => number.Label;
    public bool IsReceived => number.Ink == Ink.Received;
    public bool IsSent => number.Ink == Ink.Sent;
    public string Spoken => $"{Label}: {Value}";

    internal void Show(Number changed)
    {
        if (Set(ref number, changed))
        {
            foreach (var name in (ReadOnlySpan<string>)
                [nameof(Value), nameof(Label), nameof(IsReceived), nameof(IsSent), nameof(Spoken)])
            {
                Notify(name);
            }
        }
    }
}
