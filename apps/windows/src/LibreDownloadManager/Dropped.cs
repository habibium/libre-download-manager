using System.Runtime.InteropServices;
using LibreDownloadManager.Core;
using Microsoft.UI.Xaml;
using Windows.ApplicationModel.DataTransfer;

namespace LibreDownloadManager;

/// <summary>Links and torrent files from another program, dropped or in the clipboard.</summary>
public static class Dropped
{
    public static void Welcome(DragEventArgs e, bool isWelcome)
    {
        isWelcome &= e.DataView.Contains(StandardDataFormats.Text)
            || e.DataView.Contains(StandardDataFormats.WebLink)
            || e.DataView.Contains(StandardDataFormats.StorageItems);
        // Browsers offer links to copy or to link, not always both.
        e.AcceptedOperation = !isWelcome ? DataPackageOperation.None
            : e.AllowedOperations.HasFlag(DataPackageOperation.Copy) ? DataPackageOperation.Copy
            : DataPackageOperation.Link;
        if (isWelcome)
        {
            e.DragUIOverride.Caption = "Add download";
        }
    }

    /// <summary>Empty if there is nothing to add, or if the other program has withdrawn its data.</summary>
    public static async Task<Offer> ReadAsync(DataPackageView data)
    {
        try
        {
            if (data.Contains(StandardDataFormats.WebLink)
                && Offer.FromText((await data.GetWebLinkAsync()).AbsoluteUri) is { IsEmpty: false } link)
            {
                return link;
            }
            if (data.Contains(StandardDataFormats.Text)
                && Offer.FromText(await data.GetTextAsync()) is { IsEmpty: false } links)
            {
                return links;
            }
            if (data.Contains(StandardDataFormats.StorageItems))
            {
                return Offer.FromFiles((await data.GetStorageItemsAsync()).Select(item => item.Path));
            }
        }
        catch (Exception error) when (error is COMException or UnauthorizedAccessException)
        {
        }
        return Offer.Nothing;
    }

    /// <summary>Empty if there is no text or another program is holding the clipboard.</summary>
    public static async Task<string> ReadClipboardTextAsync()
    {
        try
        {
            var content = Clipboard.GetContent();
            return content.Contains(StandardDataFormats.Text) ? await content.GetTextAsync() : "";
        }
        catch (Exception error) when (error is COMException or UnauthorizedAccessException)
        {
            return "";
        }
    }
}
