using System.ComponentModel;
using System.Runtime.InteropServices.WindowsRuntime;
using LibreDownloadManager.Core.ViewModels;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Storage.Streams;

namespace LibreDownloadManager;

/// <summary>The video on a page that is about to be added, or why there is none.</summary>
public sealed partial class VideoView : UserControl
{
    /// <summary>Twice as wide as it is shown, for screens with a high resolution.</summary>
    private const int PictureWidth = 288;

    public VideoView() => InitializeComponent();

    public VideoViewModel? ViewModel
    {
        get;
        set
        {
            if (value is null || value == field)
            {
                return;
            }
            field = value;
            value.PropertyChanged += Follow;
            Bindings.Update();
            // The engine may have answered before the dialog was there.
            Pickers.Fill(QualityBox, value.Qualities, value.QualityIndex);
            ShowPicture(value.Thumbnail);
        }
    }

    private void Follow(object? sender, PropertyChangedEventArgs change)
    {
        switch (change.PropertyName)
        {
            case nameof(VideoViewModel.Qualities):
                Pickers.Fill(QualityBox, ViewModel!.Qualities, ViewModel.QualityIndex);
                break;
            case nameof(VideoViewModel.Thumbnail):
                ShowPicture(ViewModel!.Thumbnail);
                break;
        }
    }

    private void Quality_SelectionChanged(object sender, SelectionChangedEventArgs e) =>
        ViewModel!.QualityIndex = QualityBox.SelectedIndex;

    private async void Look_Click(object sender, RoutedEventArgs e) => await ViewModel!.LookAsync();

    private async void ShowPicture(byte[]? file)
    {
        Frame.Visibility = Visibility.Collapsed;
        Picture.Source = null;
        if (file is null)
        {
            return;
        }
        try
        {
            using var stream = new InMemoryRandomAccessStream();
            await stream.WriteAsync(file.AsBuffer());
            stream.Seek(0);
            var picture = new BitmapImage { DecodePixelWidth = PictureWidth };
            await picture.SetSourceAsync(stream);
            if (ViewModel!.Thumbnail == file)
            {
                Picture.Source = picture;
                Frame.Visibility = Visibility.Visible;
            }
        }
        catch (Exception)
        {
            // It comes from a stranger, Windows reports broken ones in many ways, and it is only decoration.
        }
    }
}
