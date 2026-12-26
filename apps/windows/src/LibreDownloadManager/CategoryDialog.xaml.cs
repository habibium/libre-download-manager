using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml.Controls;

namespace LibreDownloadManager;

public sealed partial class CategoryDialog : ContentDialog
{
    public CategoryDialog(CategoryDraft draft)
    {
        Draft = draft;
        InitializeComponent();
        Title = draft.IsNew ? "New category" : "Category";
    }

    public CategoryDraft Draft { get; }
}
