using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager;

/// <summary>Number boxes count in fractions, and XAML does not convert.</summary>
public static class Limits
{
    public static double Connections => Settings.MaxConnections;
    public static double Concurrent => Settings.MaxConcurrentDownloads;
    public static double SeedRatio => Settings.MaxSeedRatio;
    public static double Retries => Settings.MaxRetryAttempts;
}
