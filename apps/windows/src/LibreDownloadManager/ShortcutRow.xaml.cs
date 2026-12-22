using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class ShortcutRow : UserControl
{
    public ShortcutRow() => InitializeComponent();

    public string Action { get; set; } = "";
    public string Keys { get; set; } = "";
}
