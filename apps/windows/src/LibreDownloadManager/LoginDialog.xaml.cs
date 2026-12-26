using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class LoginDialog : ContentDialog
{
    public LoginDialog(LoginDraft draft)
    {
        Draft = draft;
        InitializeComponent();
    }

    public LoginDraft Draft { get; }
}
