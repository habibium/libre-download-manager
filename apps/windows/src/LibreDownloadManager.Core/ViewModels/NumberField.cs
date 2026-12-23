namespace LibreDownloadManager.Core.ViewModels;

internal static class NumberField
{
    /// <summary>A number box reports an emptied field as NaN, which keeps the value it had.</summary>
    public static uint Read(double value, uint current, uint lowest, uint highest) =>
        double.IsNaN(value) ? current : (uint)Math.Clamp(Math.Round(value), lowest, highest);
}
