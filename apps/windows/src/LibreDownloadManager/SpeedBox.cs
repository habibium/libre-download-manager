using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace LibreDownloadManager;

/// <summary>A field for a speed such as "2.5 MB/s". What is typed counts once the user is done with it.</summary>
public sealed partial class SpeedBox : TextBox
{
    public SpeedBox()
    {
        // Otherwise a derived control looks for a style of its own.
        Style = (Style)Application.Current.Resources["DefaultTextBoxStyle"];
        MinWidth = 160;
        IsSpellCheckEnabled = false;
        ToolTipService.SetToolTip(this, "For example 800 kB/s or 2.5 MB/s");
        TextChanged += (_, _) =>
        {
            if (ViewModel is not null)
            {
                ViewModel.Text = Text;
            }
        };
        LostFocus += (_, _) => ViewModel?.Commit();
    }

    public SpeedLimitViewModel? ViewModel
    {
        get;
        set
        {
            field = value;
            if (value is null)
            {
                return;
            }
            Text = value.Text;
            value.PropertyChanged += (_, change) =>
            {
                if (change.PropertyName == nameof(SpeedLimitViewModel.Text) && Text != value.Text)
                {
                    Text = value.Text;
                }
            };
        }
    }

    protected override void OnKeyDown(KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter)
        {
            ViewModel?.Commit();
        }
        base.OnKeyDown(e);
    }
}
