using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

/// <summary>The day and time at which a download starts.</summary>
public sealed partial class MomentEditor : UserControl
{
    public MomentEditor()
    {
        InitializeComponent();
        DayPicker.MinDate = DateTimeOffset.Now.AddDays(-1);
    }

    public MomentViewModel? ViewModel
    {
        get;
        set
        {
            field = value;
            Bindings.Update();
        }
    }
}
