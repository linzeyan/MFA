using Microsoft.Windows.Globalization;

namespace MFA.Platform;

internal static class AppLanguage
{
    internal static readonly string[] Tags = ["", "en-US", "zh-Hant"];

    internal static int SavedIndex => Math.Max(0, Array.IndexOf(Tags, LocalSetting.GetString("language", "")));

    internal static void ApplySaved() =>
        ApplicationLanguages.PrimaryLanguageOverride = Tags[SavedIndex];

    internal static void Save(int index)
    {
        LocalSetting.SetString("language", Tags[index]);
        ApplicationLanguages.PrimaryLanguageOverride = Tags[index];
    }
}
