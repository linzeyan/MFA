using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MFA.Core;

namespace MFA.Views;

/// <summary>The "Group" picker of the add and edit dialogs: No group, then each group in order.</summary>
internal static class GroupChoices
{
    /// <summary>Hidden when there are no groups, so a vault without any looks as it did.</summary>
    internal static void Fill(ComboBox box, IReadOnlyList<GroupView> groups, string? current)
    {
        // The id rides on the item, not the position: the list can change
        // under an open dialog.
        box.Items.Add(new ComboBoxItem { Content = Strings.Get("GroupNone") });
        foreach (var group in groups)
        {
            box.Items.Add(new ComboBoxItem { Content = group.Name, Tag = group.Id });
        }

        var index = groups.ToList().FindIndex(group => group.Id == current);
        box.SelectedIndex = index < 0 ? 0 : index + 1;
        box.Visibility = groups.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
    }

    internal static string? Selected(ComboBox box) =>
        box.SelectedItem is ComboBoxItem { Tag: string id } ? id : null;
}
