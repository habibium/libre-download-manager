namespace LibreDownloadManager.Core;

/// <summary>The address of a proxy, taken apart so that its password is not on the screen.</summary>
/// <param name="Address">With the scheme and the port.</param>
public sealed record ProxyParts(string Address, string Username, string Password)
{
    public static ProxyParts Of(string url)
    {
        var start = url.IndexOf("://", StringComparison.Ordinal) is >= 0 and var separator ? separator + 3 : 0;
        var end = url.IndexOfAny(['/', '?', '#'], start) is >= 0 and var slash ? slash : url.Length;
        var at = url.LastIndexOf('@', end - 1, end - start);
        if (at < 0)
        {
            return new ProxyParts(url, "", "");
        }
        var login = url[start..at].Split(':', 2);
        return new ProxyParts(
            url[..start] + url[(at + 1)..], Uri.UnescapeDataString(login[0]), login.Length > 1 ? Uri.UnescapeDataString(login[1]) : "");
    }

    /// <summary>With the login that somebody has pasted as part of the address.</summary>
    public ProxyParts Sorted()
    {
        var pasted = Of(Address.Trim());
        return pasted.Username.Length > 0 ? pasted : this with { Address = pasted.Address, Username = Username.Trim() };
    }

    /// <summary>Empty without an address.</summary>
    public string Url
    {
        get
        {
            if (Address.Length == 0 || Username.Length == 0)
            {
                return Address;
            }
            var start = Address.IndexOf("://", StringComparison.Ordinal) is >= 0 and var separator ? separator + 3 : 0;
            var login = Uri.EscapeDataString(Username) + (Password.Length > 0 ? $":{Uri.EscapeDataString(Password)}" : "");
            return $"{Address[..start]}{login}@{Address[start..]}";
        }
    }

    public override string ToString() => $"{nameof(ProxyParts)} {Address}";
}
