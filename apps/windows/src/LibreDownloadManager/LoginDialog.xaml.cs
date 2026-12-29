using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class LoginDialog : ContentDialog
{
    public LoginDialog(LoginDraft draft)
    {
        Draft = draft;
        InitializeComponent();
        // The site is there already if a download asked for it.
        Opened += (_, _) => (draft.Host.Length > 0 ? NameBox : SiteBox).Focus(FocusState.Programmatic);
    }

    public LoginDraft Draft { get; }
}
