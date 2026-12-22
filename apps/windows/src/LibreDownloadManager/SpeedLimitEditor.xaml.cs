using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class SpeedLimitEditor : UserControl
{
    public SpeedLimitEditor() => InitializeComponent();

    public SpeedLimitViewModel? ViewModel
    {
        get;
        set
        {
            field = value;
            Bindings.Update();
        }
    }
}
