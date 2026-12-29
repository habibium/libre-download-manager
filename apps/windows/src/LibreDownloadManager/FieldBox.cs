using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace LibreDownloadManager;

/// <summary>A text field whose <see cref="Value"/> only changes once the user is done with it.</summary>
public sealed partial class FieldBox : TextBox
{
    public static readonly DependencyProperty ValueProperty = DependencyProperty.Register(
        nameof(Value), typeof(string), typeof(FieldBox), new PropertyMetadata("", (box, _) => ((FieldBox)box).ShowValue()));

    public FieldBox()
    {
        // Otherwise a derived control looks for a style of its own.
        Style = App.StyleOf("DefaultTextBoxStyle");
        IsSpellCheckEnabled = false;
        LostFocus += (_, _) => Commit();
    }

    public string Value
    {
        get => (string)GetValue(ValueProperty);
        set => SetValue(ValueProperty, value);
    }

    /// <summary>Also for the end of a page, when the field does not lose its focus any more.</summary>
    public void Commit()
    {
        var typed = Text.ReplaceLineEndings("\n");
        if (typed != Value)
        {
            Value = typed;
        }
    }

    protected override void OnKeyDown(KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter && !AcceptsReturn)
        {
            Commit();
        }
        base.OnKeyDown(e);
    }

    private void ShowValue()
    {
        // A text field has line ends of its own.
        if (Text.ReplaceLineEndings("\n") != Value)
        {
            Text = Value;
        }
    }
}
