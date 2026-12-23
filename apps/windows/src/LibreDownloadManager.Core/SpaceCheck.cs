using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core;

/// <param name="Missing">Bytes.</param>
public sealed record Shortage(string Folder, ulong Missing);

/// <param name="Id">The same for all folders on it.</param>
public sealed record Drive(string Id, ulong Free);

/// <summary>Notices a drive that is too small for the queue before a download fails.</summary>
public static class SpaceCheck
{
    /// <summary>Drives are never filled to the last byte.</summary>
    private const ulong Reserve = 50_000_000;

    /// <summary>What downloads that will run without anyone's doing still have to write, by folder.</summary>
    public static IReadOnlyDictionary<string, ulong> NeedsOf(IEnumerable<DownloadInfo> downloads) => downloads
        .Where(info => info.State.IsActive || info.State == DownloadState.Queued)
        .GroupBy(info => info.Directory, info => info.Missing)
        .ToDictionary(folder => folder.Key, folder => folder.Aggregate(0UL, (sum, missing) => sum + missing));

    /// <summary>The drive that lacks most. Folders on the same drive share its space.</summary>
    public static Shortage? Find(IReadOnlyDictionary<string, ulong> needs, Func<string, Drive?> driveOf) => needs
        .Select(need => (Folder: need.Key, Needed: need.Value, Drive: driveOf(need.Key)))
        .Where(need => need.Drive is not null && need.Needed > 0)
        .GroupBy(need => need.Drive!.Id)
        .Select(drive =>
        {
            var needed = drive.Aggregate(Reserve, (sum, need) => sum + need.Needed);
            var free = drive.First().Drive!.Free;
            return new Shortage(drive.First().Folder, needed > free ? needed - free : 0);
        })
        .Where(shortage => shortage.Missing > 0)
        .MaxBy(shortage => shortage.Missing);

    /// <summary>Null if it cannot be told, as for a folder in the network.</summary>
    public static Drive? DriveOf(string folder)
    {
        try
        {
            if (Path.GetPathRoot(folder) is { Length: > 0 } root && new DriveInfo(root) is { IsReady: true } drive)
            {
                return new Drive(drive.Name, (ulong)drive.AvailableFreeSpace);
            }
        }
        catch (Exception error) when (error is ArgumentException or IOException or UnauthorizedAccessException)
        {
        }
        return null;
    }
}
