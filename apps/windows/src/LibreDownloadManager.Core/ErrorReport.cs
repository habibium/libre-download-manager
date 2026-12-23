using System.Globalization;

namespace LibreDownloadManager.Core;

/// <summary>What ended the app, for whoever wants to find out. Windows itself keeps only a number.</summary>
public static class ErrorReport
{
    /// <param name="message">What the user interface says, which can be more than the exception does.</param>
    /// <returns>Where it is, or null if it could not be saved.</returns>
    public static string? Save(string stateDirectory, string version, string message, Exception? exception)
    {
        var path = Path.Combine(stateDirectory, "windows-app-error.log");
        var time = DateTime.UtcNow.ToString("u", CultureInfo.InvariantCulture);
        try
        {
            Directory.CreateDirectory(stateDirectory);
            File.WriteAllText(path, $"{time} version {version}\n{message}\n{exception}\n");
            return path;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            return null;
        }
    }
}
