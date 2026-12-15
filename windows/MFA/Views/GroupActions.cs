using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using MFA.Core;

namespace MFA.Views;

/// <summary>
/// What can be done to a group, shared by the list's header menu and the
/// Groups page so the two cannot drift apart.
/// </summary>
internal static class GroupActions
{
    /// <summary>
    /// The menu for one group. <paramref name="allowMove"/> is false while the
    /// list is filtered, when moving is switched off.
    /// </summary>
    internal static MenuFlyout Menu(
        AppModel model, XamlRoot xamlRoot, GroupView group, bool allowMove)
    {
        var menu = new MenuFlyout();

        var rename = new MenuFlyoutItem { Text = Strings.Get("GroupRename") };
        rename.Click += async (_, _) => await RenameAsync(model, xamlRoot, group);
        menu.Items.Add(rename);

        var sort = new MenuFlyoutSubItem { Text = Strings.Get("GroupSortAccounts") };
        sort.Items.Add(SortItem(model, group, SortMode.Manual, "SortManual"));
        sort.Items.Add(SortItem(model, group, SortMode.IssuerAsc, "SortByService"));
        menu.Items.Add(sort);

        if (allowMove && model.Preferences()?.GroupSort == GroupSortMode.Manual)
        {
            var index = IndexOf(model, group);
            var up = new MenuFlyoutItem { Text = Strings.Get("MenuMoveUp"), IsEnabled = index > 0 };
            up.Click += (_, _) => Move(model, group, -1);
            var down = new MenuFlyoutItem
            {
                Text = Strings.Get("MenuMoveDown"),
                IsEnabled = index >= 0 && index < model.Groups.Count - 1,
            };
            down.Click += (_, _) => Move(model, group, 1);
            menu.Items.Add(new MenuFlyoutSeparator());
            menu.Items.Add(up);
            menu.Items.Add(down);
        }

        menu.Items.Add(new MenuFlyoutSeparator());

        var delete = new MenuFlyoutItem { Text = Strings.Get("GroupDeleteMenu") };
        delete.Click += async (_, _) => await DeleteAsync(model, xamlRoot, group);
        menu.Items.Add(delete);

        return menu;
    }

    private static RadioMenuFlyoutItem SortItem(
        AppModel model, GroupView group, SortMode mode, string key)
    {
        var item = new RadioMenuFlyoutItem
        {
            Text = Strings.Get(key),
            GroupName = "GroupAccountSort",
            IsChecked = group.Sort == mode,
        };
        item.Click += (_, _) =>
        {
            if (group.Sort != mode) model.SetGroupSort(group.Id, mode);
        };
        return item;
    }

    private static int IndexOf(AppModel model, GroupView group) =>
        model.Groups.ToList().FindIndex(candidate => candidate.Id == group.Id);

    private static void Move(AppModel model, GroupView group, int delta)
    {
        var ids = model.Groups.Select(candidate => candidate.Id).ToList();
        var from = ids.IndexOf(group.Id);
        var to = from + delta;
        if (from < 0 || to < 0 || to >= ids.Count) return;
        (ids[from], ids[to]) = (ids[to], ids[from]);
        model.ReorderGroups(ids);
    }

    /// <summary>
    /// Asks for a name and creates the group, optionally moving an account
    /// into it.
    /// </summary>
    internal static Task NewAsync(
        AppModel model, XamlRoot xamlRoot, string? moveAccountId = null) =>
        AskNameAsync(
            xamlRoot,
            Strings.Get("GroupNewTitle"),
            "",
            name => model.AddGroup(name, moveAccountId));

    internal static Task RenameAsync(AppModel model, XamlRoot xamlRoot, GroupView group) =>
        AskNameAsync(
            xamlRoot,
            Strings.Get("GroupRenameTitle"),
            group.Name,
            name => name == group.Name
                ? AppModel.GroupResult.Saved
                : model.RenameGroup(group.Id, name));

    internal static async Task DeleteAsync(AppModel model, XamlRoot xamlRoot, GroupView group)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = Strings.Format("GroupDeleteTitle", group.Name),
            Content = new TextBlock
            {
                Text = group.Count == 0
                    ? Strings.Get("GroupDeleteBodyEmpty")
                    : Strings.Count("GroupDeleteBody", (int)group.Count, group.Count),
                TextWrapping = TextWrapping.Wrap,
            },
            PrimaryButtonText = Strings.Get("GroupDeleteButton"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Close,
        };

        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            model.DeleteGroup(group.Id);
        }
    }

    private static async Task AskNameAsync(
        XamlRoot xamlRoot,
        string title,
        string initial,
        Func<string, AppModel.GroupResult> save)
    {
        var field = new TextBox { Header = Strings.Get("GroupNameField"), Text = initial };
        var problem = new TextBlock
        {
            Visibility = Visibility.Collapsed,
            TextWrapping = TextWrapping.Wrap,
        };
        if (Application.Current.Resources.TryGetValue("SystemFillColorCriticalBrush", out var critical)
            && critical is Brush brush)
        {
            problem.Foreground = brush;
        }

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = title,
            Content = new StackPanel { Spacing = 8, Width = 360, Children = { field, problem } },
            PrimaryButtonText = Strings.Get("CommonSave"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = initial.Trim().Length > 0,
        };

        field.TextChanged += (_, _) =>
        {
            dialog.IsPrimaryButtonEnabled = field.Text.Trim().Length > 0;
            problem.Visibility = Visibility.Collapsed;
        };

        dialog.PrimaryButtonClick += (_, args) =>
        {
            var name = field.Text.Trim();
            switch (save(name))
            {
                case AppModel.GroupResult.NameRefused:
                    problem.Text = Strings.Format("GroupNameTaken", name);
                    problem.Visibility = Visibility.Visible;
                    args.Cancel = true;
                    break;

                case AppModel.GroupResult.Failed:
                    problem.Text = Strings.Get("ErrSaveGroup");
                    problem.Visibility = Visibility.Visible;
                    args.Cancel = true;
                    break;
            }
        };

        await dialog.ShowAsync();
    }
}
