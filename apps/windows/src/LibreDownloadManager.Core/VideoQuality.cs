using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core;

/// <summary>One of the choices for a video. With a picture, the format says nothing about where it plays.</summary>
public sealed record VideoQuality(string Label, MediaFormat Format, uint? MaxHeight = null)
{
    /// <summary>For the settings and for playlists, where nobody knows yet what the videos have.</summary>
    private static readonly uint[] UsualHeights = [2160, 1440, 1080, 720, 480, 360];

    public bool HasPicture => Format is MediaFormat.Best or MediaFormat.Compatible;

    public static IReadOnlyList<VideoQuality> Of(MediaPreview preview)
    {
        var sound = SoundOnly(preview.AudioSize);
        return preview switch
        {
            { Entries.Count: > 0 } => [.. Usual(null)],
            { Qualities.Count: 0 } => sound,
            _ =>
            [
                new(WithSize("Best", preview.Qualities[0].Size), MediaFormat.Best),
                // Without a height, it is the only one, and the best.
                .. preview.Qualities.Where(quality => quality.Height > 0).Select(
                    quality => new VideoQuality(WithSize($"{quality.Height}p", quality.Size), MediaFormat.Best, quality.Height)),
                .. sound,
            ],
        };
    }

    /// <param name="height">Also in the list, if it is an unusual one.</param>
    public static IReadOnlyList<VideoQuality> Usual(uint? height) =>
    [
        new("Best", MediaFormat.Best),
        .. UsualHeights.Union(height is { } own ? [own] : []).OrderDescending()
            .Select(lines => new VideoQuality($"{lines}p", MediaFormat.Best, lines)),
        .. SoundOnly(null),
    ];

    /// <summary>The best one that is no better than what is wanted, or else the smallest.</summary>
    public static int IndexOf(IReadOnlyList<VideoQuality> choices, MediaFormat format, uint? maxHeight)
    {
        var all = choices.ToList();
        var hasPicture = format is MediaFormat.Best or MediaFormat.Compatible;
        var index = !hasPicture ? all.FindIndex(choice => choice.Format == format)
            : maxHeight is null ? all.FindIndex(choice => choice.HasPicture && choice.MaxHeight is null)
            : all.FindIndex(choice => choice.MaxHeight <= maxHeight);
        if (index < 0 && hasPicture)
        {
            index = all.FindLastIndex(choice => choice.HasPicture);
        }
        return Math.Max(index, 0);
    }

    private static VideoQuality[] SoundOnly(ulong? size) =>
        [new(WithSize("Sound only", size), MediaFormat.Audio), new("Sound only as MP3", MediaFormat.Mp3)];

    private static string WithSize(string name, ulong? size) =>
        size is { } bytes ? Core.Format.Unbroken($"{name} · {Core.Format.Size(bytes)}") : name;
}
