using System.ComponentModel;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using WinRT;

namespace LibreDownloadManager;

/// <summary>A list with check marks, which may be long.</summary>
public sealed partial class ChoicesView : UserControl
{
    public ChoicesView() => InitializeComponent();

    public ChoicesViewModel? Choices
    {
        get;
        set
        {
            if (field is not null)
            {
                field.PropertyChanged -= Follow;
            }
            field = value;
            if (value is not null)
            {
                value.PropertyChanged += Follow;
            }
            Rows.ItemsSource = value?.Rows;
            Bindings.Update();
        }
    }

    internal static bool? Checked(bool isChosen) => isChosen;

    internal static Visibility WhenText(string text) => text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>A filter brings another collection each time.</summary>
    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        if (change.PropertyName == nameof(ChoicesViewModel.Rows))
        {
            Rows.ItemsSource = Choices!.Rows;
            Scroller.ChangeView(null, 0, null, disableAnimation: true);
        }
    }

    /// <summary>An ItemsRepeater sets no DataContext for templates with x:Bind.</summary>
    [DynamicWindowsRuntimeCast(typeof(FrameworkElement))]
    private void Choice_Click(object sender, RoutedEventArgs e)
    {
        if (((FrameworkElement)sender).Tag is ChoiceRow row)
        {
            Choices?.Choose(row, !row.IsChosen);
        }
    }

    private void All_Click(object sender, RoutedEventArgs e) => Choices?.ChooseAll();
}
