using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace LibreDownloadManager;

/// <summary>The days and hours of a plan.</summary>
public sealed partial class HoursEditor : UserControl
{
    public HoursEditor() => InitializeComponent();

    public TimeWindowViewModel? ViewModel
    {
        get;
        set
        {
            if (value is null || value == field)
            {
                return;
            }
            field = value;
            Days.Children.Clear();
            foreach (var day in value.Days)
            {
                Days.Children.Add(ButtonFor(day));
            }
            Bindings.Update();
        }
    }

    private static ToggleButton ButtonFor(DayChoice day)
    {
        var button = new ToggleButton { Content = day.ShortName, IsChecked = day.IsChosen, MinWidth = 48 };
        AutomationProperties.SetName(button, day.Name);
        button.Click += (_, _) => day.IsChosen = button.IsChecked == true;
        // The last day cannot be switched off, so the button may have to go back.
        day.PropertyChanged += (_, _) => button.IsChecked = day.IsChosen;
        return button;
    }
}
