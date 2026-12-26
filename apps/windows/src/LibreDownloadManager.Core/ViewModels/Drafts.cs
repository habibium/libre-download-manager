using System.Security.Cryptography;
using LibreDownloadManager.Core.Protocol;

namespace LibreDownloadManager.Core.ViewModels;

/// <summary>A category in a dialog.</summary>
public sealed class CategoryDraft : Observable
{
    private readonly string id;
    private string name = "";
    private string folder = "";
    private string extensions = "";

    /// <param name="category">Null for a new one.</param>
    public CategoryDraft(Category? category = null)
    {
        IsNew = category is null;
        id = category?.Id ?? $"own-{Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(6))}";
        name = category?.Name ?? "";
        folder = category?.Folder ?? "";
        extensions = string.Join(' ', category?.Extensions ?? []);
    }

    public bool IsNew { get; }

    public string Name
    {
        get => name;
        set
        {
            if (Set(ref name, value))
            {
                Notify(nameof(CanSave));
            }
        }
    }

    /// <summary>Below the download folder, or a whole path.</summary>
    public string Folder { get => folder; set => Set(ref folder, value); }

    /// <summary>With spaces or commas in between.</summary>
    public string Extensions
    {
        get => extensions;
        set
        {
            if (Set(ref extensions, value))
            {
                Notify(nameof(CanSave));
            }
        }
    }

    public bool CanSave => Name.Trim().Length > 0 && Endings.Any();

    public Category Value => new()
    {
        Id = id,
        Name = Name.Trim(),
        Folder = Folder.Trim() is { Length: > 0 } chosen ? chosen : Name.Trim(),
        Extensions = [.. Endings],
    };

    private IEnumerable<string> Endings => Extensions
        .Split([' ', ',', ';', '\t', '\r', '\n'], StringSplitOptions.RemoveEmptyEntries)
        .Select(ending => ending.TrimStart('*').TrimStart('.').ToLowerInvariant())
        .Where(ending => ending.Length > 0)
        .Distinct();
}

/// <summary>A name and password for a site in a dialog.</summary>
public sealed class LoginDraft : Observable
{
    private string host = "";
    private string username = "";
    private string password = "";

    /// <summary>A whole address will do, because that is what people copy.</summary>
    public string Host { get => host; set => Change(ref host, value); }
    public string Username { get => username; set => Change(ref username, value); }
    public string Password { get => password; set => Change(ref password, value); }

    public bool CanSave => Value.Host.Length > 0 && Username.Length > 0;

    public LoginParams Value
    {
        get
        {
            var site = Host.Trim();
            if (Uri.TryCreate(site.Contains("://", StringComparison.Ordinal) ? site : $"https://{site}", UriKind.Absolute, out var address))
            {
                site = address.IsDefaultPort ? address.Host : $"{address.Host}:{address.Port}";
            }
            return new LoginParams(site, Username, Password);
        }
    }

    private void Change(ref string field, string value)
    {
        if (Set(ref field, value))
        {
            Notify(nameof(CanSave));
        }
    }
}
