using Microsoft.Windows.ApplicationModel.Resources;

namespace MFA;

internal static class Strings
{
    private static readonly ResourceLoader Loader = new();

    internal static string Get(string key) => Loader.GetString(key);

    internal static string Format(string key, params object[] args) =>
        string.Format(Get(key), args);

    internal static string Count(string key, int count, params object[] args) =>
        Format(count == 1 ? key + "One" : key + "Many", args);
}
