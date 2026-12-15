using System.Reflection;
using System.Xml.Linq;

namespace MFA;

/// <summary>
/// The app's <c>Strings</c> needs WinRT's ResourceLoader, which does not exist
/// here; this reads the same English .resw instead, so the messages under test
/// are the ones the app shows.
/// </summary>
internal static class Strings
{
    private static readonly Dictionary<string, string> Table = Load();

    internal static string Get(string key) =>
        Table.TryGetValue(key, out var value)
            ? value
            : throw new KeyNotFoundException($"no string `{key}` in Resources.resw");

    internal static string Format(string key, params object[] args) =>
        string.Format(Get(key), args);

    private static Dictionary<string, string> Load()
    {
        using var stream = Assembly.GetExecutingAssembly()
            .GetManifestResourceStream("Resources.resw")
            ?? throw new InvalidOperationException("Resources.resw is not embedded");
        return XDocument.Load(stream).Root!
            .Elements("data")
            .ToDictionary(
                data => (string)data.Attribute("name")!,
                data => (string?)data.Element("value") ?? "");
    }
}
