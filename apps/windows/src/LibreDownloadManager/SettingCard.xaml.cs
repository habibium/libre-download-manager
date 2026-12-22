using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;
using WinRT;

namespace LibreDownloadManager;

/// <summary>A row of the settings: what it is about, and the control that changes it.</summary>
[ContentProperty(Name = nameof(Editor))]
public sealed partial class SettingCard : UserControl
{
    /// <summary>Below this width the control moves under the text.</summary>
    private const double NarrowWidth = 480;

    public static readonly DependencyProperty HeaderProperty = DependencyProperty.Register(
        nameof(Header), typeof(string), typeof(SettingCard), new PropertyMetadata(""));

    public static readonly DependencyProperty DescriptionProperty = DependencyProperty.Register(
        nameof(Description), typeof(string), typeof(SettingCard), new PropertyMetadata(""));

    public static readonly DependencyProperty EditorProperty = DependencyProperty.Register(
        nameof(Editor), typeof(UIElement), typeof(SettingCard), new PropertyMetadata(null));

    public SettingCard()
    {
        InitializeComponent();
        Loaded += (_, _) =>
        {
            if (Editor is not null && AutomationProperties.GetName(Editor).Length == 0)
            {
                AutomationProperties.SetName(Editor, Header);
                AutomationProperties.SetHelpText(Editor, Description);
            }
        };
    }

    public string Header
    {
        get => (string)GetValue(HeaderProperty);
        set => SetValue(HeaderProperty, value);
    }

    public string Description
    {
        get => (string)GetValue(DescriptionProperty);
        set => SetValue(DescriptionProperty, value);
    }

    public UIElement? Editor
    {
        [DynamicWindowsRuntimeCast(typeof(UIElement))]
        get => (UIElement?)GetValue(EditorProperty);
        set => SetValue(EditorProperty, value);
    }

    public bool IsDescriptionSelectable { get; set; }

    private void Card_SizeChanged(object sender, SizeChangedEventArgs e) =>
        VisualStateManager.GoToState(this, e.NewSize.Width < NarrowWidth ? "Narrow" : "Wide", useTransitions: false);
}
