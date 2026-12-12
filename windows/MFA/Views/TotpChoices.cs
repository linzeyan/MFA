using Microsoft.UI.Xaml.Controls;

namespace MFA.Views;

internal static class TotpChoices
{
    internal static void Fill(
        ComboBox algorithm, ComboBox digits, ComboBox period, IEnumerable<uint> periods)
    {
        foreach (var name in new[] { "SHA1", "SHA256", "SHA512" }) algorithm.Items.Add(name);
        foreach (var count in new[] { "6", "7", "8" }) digits.Items.Add(count);
        foreach (var seconds in periods)
        {
            period.Items.Add(new ComboBoxItem
            {
                Content = Strings.Format("PeriodSeconds", seconds),
                Tag = seconds,
            });
        }
    }

    internal static string Algorithm(ComboBox box) => (string)(box.SelectedItem ?? "SHA1");

    internal static byte Digits(ComboBox box) => byte.Parse((string)(box.SelectedItem ?? "6"));

    internal static uint Period(ComboBox box) =>
        box.SelectedItem is ComboBoxItem { Tag: uint seconds } ? seconds : 30u;
}
