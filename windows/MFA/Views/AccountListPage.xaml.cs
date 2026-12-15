using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Microsoft.UI.Xaml.Navigation;
using MFA.Core;
using MFA.Platform;
using Windows.UI.ViewManagement;

namespace MFA.Views;

/// <summary>The main screen: every account, its code, and how long it has left.</summary>
public sealed partial class AccountListPage : Page
{
    private MainWindow _window = null!;
    private AppModel Model => _window.Model;

    public AccountListPage() => InitializeComponent();

    private static readonly UISettings Ui = new();

    // The list is rebuilt from scratch on every change, so the chevron that
    // was clicked no longer exists by the time the new state is shown. The new
    // one starts from the old angle instead.
    private string? _toggledGroup;

    protected override void OnNavigatedTo(NavigationEventArgs args)
    {
        _window = (MainWindow)args.Parameter;
        Model.PropertyChanged += OnModelChanged;
        ShowAccounts();
        ShowStatus();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs args) =>
        Model.PropertyChanged -= OnModelChanged;

    private void OnModelChanged(object? sender, PropertyChangedEventArgs changed)
    {
        switch (changed.PropertyName)
        {
            case nameof(AppModel.Accounts): ShowAccounts(); break;
            case nameof(AppModel.Status):
            case nameof(AppModel.IsSyncing): ShowStatus(); break;
        }
    }

    private bool IsSearching => !string.IsNullOrWhiteSpace(Model.Query);

    private void ShowAccounts()
    {
        // Ungrouped first, then each group in the order the core gave. The
        // core has already sorted every section, so this only splits.
        var searching = IsSearching;
        var collapsed = AppModel.CollapsedGroups;
        var known = Model.Groups.Select(group => group.Id).ToHashSet();

        var rows = new List<ListRow>();
        rows.AddRange(Model.Accounts
            .Where(account => account.GroupId is null || !known.Contains(account.GroupId))
            .Select(account => new AccountRow(account)));

        foreach (var group in Model.Groups)
        {
            var members = Model.Accounts.Where(account => account.GroupId == group.Id).ToList();
            if (searching && members.Count == 0) continue;

            var expanded = searching || !collapsed.Contains(group.Id);
            rows.Add(new GroupHeaderRow(
                group, searching ? members.Count : (int)group.Count, expanded, Toggleable: !searching));
            if (!expanded) continue;

            if (members.Count == 0) rows.Add(new EmptyGroupRow(group.Id));
            else rows.AddRange(members.Select(account => new AccountRow(account)));
        }

        Accounts.ItemsSource = rows;

        var isEmpty = rows.Count == 0;
        Accounts.Visibility = isEmpty ? Visibility.Collapsed : Visibility.Visible;
        EmptyState.Visibility = isEmpty ? Visibility.Visible : Visibility.Collapsed;

        if (!isEmpty) return;
        EmptyTitle.Text = Strings.Get(searching ? "EmptyNoMatchTitle" : "EmptyTitle");
        EmptyBody.Text = Strings.Get(searching ? "EmptyNoMatchBody" : "EmptyBody");
    }

    private void ShowStatus()
    {
        SyncButton.IsEnabled = Model.HasSyncKey && !Model.IsSyncing;

        var text = Model.IsSyncing ? Strings.Get("StatusSyncing") : Model.Status;
        StatusBar.Message = text ?? "";
        StatusBar.IsOpen = text is not null;
    }

    private void OnSearchChanged(object sender, TextChangedEventArgs args) =>
        Model.Query = SearchBox.Text;

    private void OnAccountClick(object sender, ItemClickEventArgs args)
    {
        if (args.ClickedItem is AccountRow row) Model.Copy(row.Account);
    }

    private void OnHeaderClick(object sender, RoutedEventArgs args)
    {
        if (sender is not Button { Tag: string id }) return;
        _toggledGroup = id;
        Model.ToggleCollapsed(id);
    }

    private void OnChevronLoaded(object sender, RoutedEventArgs args)
    {
        if (sender is not FontIcon { Tag: string id, RenderTransform: RotateTransform rotate }
            || id != _toggledGroup)
        {
            return;
        }
        _toggledGroup = null;
        if (!Ui.AnimationsEnabled) return;

        var to = rotate.Angle;
        var animation = new DoubleAnimation
        {
            From = to > 0 ? 0 : 90,
            To = to,
            Duration = new Duration(TimeSpan.FromMilliseconds(200)),
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut },
        };
        Storyboard.SetTarget(animation, rotate);
        Storyboard.SetTargetProperty(animation, nameof(RotateTransform.Angle));
        var board = new Storyboard();
        board.Children.Add(animation);
        board.Begin();
    }

    private void OnHeaderContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (sender is not FrameworkElement { Tag: string id } element) return;
        var group = Model.Groups.FirstOrDefault(candidate => candidate.Id == id);
        if (group is null) return;

        var menu = GroupActions.Menu(Model, XamlRoot, group, allowMove: !IsSearching);
        args.Handled = true;
        if (args.TryGetPosition(sender, out var point)) menu.ShowAt(sender, point);
        else menu.ShowAt(element);
    }

    private async void OnMoreClick(object sender, RoutedEventArgs args)
    {
        if (sender is not Button { Tag: string id }) return;
        var account = Model.Accounts.FirstOrDefault(candidate => candidate.Id == id);
        if (account is null) return;

        var menu = new MenuFlyout();

        var copy = new MenuFlyoutItem { Text = Strings.Get("MenuCopyCode") };
        copy.Click += (_, _) => Model.Copy(account);
        menu.Items.Add(copy);

        var edit = new MenuFlyoutItem { Text = Strings.Get("MenuEdit") };
        edit.Click += async (_, _) => await new EditAccountDialog(Model, account) { XamlRoot = XamlRoot }.ShowAsync();
        menu.Items.Add(edit);

        var showQr = new MenuFlyoutItem { Text = Strings.Get("MenuShowLink") };
        showQr.Click += async (_, _) => await ShowUriAsync(account);
        menu.Items.Add(showQr);

        menu.Items.Add(MoveToGroupMenu(account));

        if (!IsSearching && IsManual(account.GroupId))
        {
            var section = Model.Accounts.Where(other => other.GroupId == account.GroupId).ToList();
            var index = section.FindIndex(other => other.Id == account.Id);

            var up = new MenuFlyoutItem { Text = Strings.Get("MenuMoveUp"), IsEnabled = index > 0 };
            up.Click += (_, _) => MoveAccount(section, index, -1);
            menu.Items.Add(up);

            var down = new MenuFlyoutItem
            {
                Text = Strings.Get("MenuMoveDown"),
                IsEnabled = index >= 0 && index < section.Count - 1,
            };
            down.Click += (_, _) => MoveAccount(section, index, 1);
            menu.Items.Add(down);
        }

        menu.Items.Add(new MenuFlyoutSeparator());

        var delete = new MenuFlyoutItem { Text = Strings.Get("MenuDelete") };
        delete.Click += async (_, _) => await ConfirmDeleteAsync(account);
        menu.Items.Add(delete);

        menu.ShowAt((Button)sender);
        await Task.CompletedTask;
    }

    private MenuFlyoutSubItem MoveToGroupMenu(AccountView account)
    {
        var submenu = new MenuFlyoutSubItem { Text = Strings.Get("MenuMoveToGroup") };

        submenu.Items.Add(GroupChoice(
            Strings.Get("GroupNone"), account.GroupId is null, () => Model.MoveToGroup(account.Id, null)));
        foreach (var group in Model.Groups)
        {
            var target = group;
            submenu.Items.Add(GroupChoice(
                target.Name,
                account.GroupId == target.Id,
                () => Model.MoveToGroup(account.Id, target.Id)));
        }

        submenu.Items.Add(new MenuFlyoutSeparator());
        var create = new MenuFlyoutItem { Text = Strings.Get("GroupNewMenu") };
        create.Click += async (_, _) => await GroupActions.NewAsync(Model, XamlRoot, account.Id);
        submenu.Items.Add(create);
        return submenu;
    }

    private static RadioMenuFlyoutItem GroupChoice(string text, bool isCurrent, Action move)
    {
        var item = new RadioMenuFlyoutItem
        {
            Text = text,
            GroupName = "MoveToGroup",
            IsChecked = isCurrent,
        };
        item.Click += (_, _) =>
        {
            if (!isCurrent) move();
        };
        return item;
    }

    /// <summary>Whether the section the account sits in is ordered by hand.</summary>
    private bool IsManual(string? groupId) => groupId is null
        ? Model.Preferences()?.Sort == SortMode.Manual
        : Model.Groups.FirstOrDefault(group => group.Id == groupId)?.Sort == SortMode.Manual;

    private void MoveAccount(List<AccountView> section, int index, int delta)
    {
        var to = index + delta;
        if (index < 0 || to < 0 || to >= section.Count) return;
        var ids = section.Select(account => account.Id).ToList();
        (ids[index], ids[to]) = (ids[to], ids[index]);
        Model.Reorder(section[index].GroupId, ids);
    }

    /// <summary>
    /// Shows the account's <c>otpauth://</c> URI.
    /// </summary>
    /// <remarks>
    /// <b>This contains the secret</b>, so it is behind a deliberate choice
    /// and the dialog says what it is. There is no QR image here yet: the core
    /// can read one but not draw one, and the link is enough to move an
    /// account to another app on the same machine.
    /// </remarks>
    private async Task ShowUriAsync(AccountView account)
    {
        // The deliberate choice is not enough on its own: the app may have
        // been unlocked minutes ago, or left unlocked at a desk. This is the
        // one action that puts a secret on screen, so it asks again
        // (spec §4, question 10).
        if (await WindowsHello.AuthorizeAsync(Strings.Format("HelloShowSecret", account.DisplayName))
            != WindowsHello.Outcome.Succeeded)
        {
            return;
        }

        var uri = Model.ExportUri(account.Id);
        if (uri is null) return;

        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Strings.Format("MoveTitle", account.DisplayName),
            Content = new StackPanel
            {
                Spacing = 12,
                Children =
                {
                    new TextBlock
                    {
                        Text = Strings.Get("MoveBody"),
                        TextWrapping = TextWrapping.Wrap,
                    },
                    new TextBox { Text = uri, IsReadOnly = true, TextWrapping = TextWrapping.Wrap },
                },
            },
            CloseButtonText = Strings.Get("CommonDone"),
        };
        await dialog.ShowAsync();
    }

    private async Task ConfirmDeleteAsync(AccountView account)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Strings.Format("DeleteTitle", account.DisplayName),
            Content = new TextBlock
            {
                Text = Strings.Get("DeleteBody"),
                TextWrapping = TextWrapping.Wrap,
            },
            PrimaryButtonText = Strings.Get("CommonDelete"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Close,
        };

        if (await dialog.ShowAsync() == ContentDialogResult.Primary)
        {
            Model.Delete(account.Id);
        }
    }

    private async void OnAddClick(object sender, RoutedEventArgs args) =>
        await new AddAccountDialog(Model) { XamlRoot = XamlRoot }.ShowAsync();

    private void OnSyncClick(object sender, RoutedEventArgs args) => _ = Model.SyncNowAsync();

    private void OnGroupsClick(object sender, RoutedEventArgs args) =>
        Frame.Navigate(typeof(GroupsPage), _window);

    private void OnSettingsClick(object sender, RoutedEventArgs args) =>
        Frame.Navigate(typeof(SettingsPage), _window);

    private void OnLockClick(object sender, RoutedEventArgs args) => Model.Lock();
}
