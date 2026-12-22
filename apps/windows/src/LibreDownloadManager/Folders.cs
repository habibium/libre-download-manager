using Microsoft.UI;
using Microsoft.Windows.Storage.Pickers;

namespace LibreDownloadManager;

internal static class Folders
{
    /// <summary>Null if the user has closed the dialog.</summary>
    public static async Task<string?> PickAsync(WindowId window, string current)
    {
        var picker = new FolderPicker(window) { CommitButtonText = "Select folder" };
        if (Directory.Exists(current))
        {
            picker.SuggestedFolder = current;
        }
        return (await picker.PickSingleFolderAsync())?.Path;
    }
}
