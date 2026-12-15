using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Navigation;
using MFA.Core;

namespace MFA.Views;

/// <summary>
/// Manage groups: how they are ordered, and add, rename, reorder, delete.
/// </summary>
/// <remarks>
/// A page rather than a dialog: a ContentDialog cannot open another one, and
/// naming and deleting are both dialogs.
/// </remarks>
public sealed partial class GroupsPage : Page
{
    private MainWindow _window = null!;
    private AppModel Model => _window.Model;
    private bool _isLoading;

    public GroupsPage()
    {
        InitializeComponent();

        Heading.Text = Strings.Get("GroupsTitle");
        OrderBox.Header = Strings.Get("GroupOrderHeader");
        OrderBox.Items.Add(Strings.Get("SortManual"));
        OrderBox.Items.Add(Strings.Get("GroupOrderByName"));
        EmptyTitle.Text = Strings.Get("GroupsEmptyTitle");
        EmptyBody.Text = Strings.Get("GroupsEmptyBody");
        NewButton.Content = Strings.Get("GroupNewButton");
    }

    protected override void OnNavigatedTo(NavigationEventArgs args)
    {
        _window = (MainWindow)args.Parameter;
        Model.PropertyChanged += OnModelChanged;
        Load();
    }

    protected override void OnNavigatedFrom(NavigationEventArgs args) =>
        Model.PropertyChanged -= OnModelChanged;

    private void OnModelChanged(object? sender, PropertyChangedEventArgs changed)
    {
        if (changed.PropertyName == nameof(AppModel.Groups)) Load();
    }

    private void Load()
    {
        // Setting the selection raises its changed event, which would save
        // what was just read back over the top of it.
        _isLoading = true;
        OrderBox.SelectedIndex =
            Model.Preferences()?.GroupSort == GroupSortMode.NameAsc ? 1 : 0;
        _isLoading = false;

        GroupList.Children.Clear();
        foreach (var group in Model.Groups) GroupList.Children.Add(Row(group));

        var isEmpty = Model.Groups.Count == 0;
        EmptyState.Visibility = isEmpty ? Visibility.Visible : Visibility.Collapsed;
        OrderBox.Visibility = isEmpty ? Visibility.Collapsed : Visibility.Visible;
    }

    private UIElement Row(GroupView group)
    {
        var title = new TextBlock
        {
            Text = group.Name,
            MaxLines = 1,
            TextTrimming = TextTrimming.CharacterEllipsis,
            VerticalAlignment = VerticalAlignment.Center,
        };
        var count = new TextBlock
        {
            Text = group.Count.ToString(),
            VerticalAlignment = VerticalAlignment.Center,
        };
        Typography.SetNumeralAlignment(count, FontNumeralAlignment.Tabular);
        if (Application.Current.Resources.TryGetValue("TextFillColorSecondaryBrush", out var muted)
            && muted is Brush brush)
        {
            count.Foreground = brush;
        }

        var label = new Grid
        {
            ColumnSpacing = 8,
            ColumnDefinitions =
            {
                new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) },
                new ColumnDefinition { Width = GridLength.Auto },
            },
            Children = { title, count },
        };
        Grid.SetColumn(count, 1);

        var name = new Button
        {
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            MinHeight = 40,
            Content = label,
        };
        AutomationProperties.SetName(
            name, Strings.Count("GroupSpoken", (int)group.Count, group.Name, group.Count));
        name.Click += async (_, _) => await GroupActions.RenameAsync(Model, XamlRoot, group);

        var more = new Button
        {
            Content = "\uE712",
            FontFamily = new FontFamily("Segoe Fluent Icons"),
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(more, Strings.Get("GroupMoreButton"));
        more.Click += (_, _) => GroupActions.Menu(Model, XamlRoot, group, allowMove: true).ShowAt(more);

        var row = new Grid
        {
            ColumnSpacing = 8,
            ColumnDefinitions =
            {
                new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) },
                new ColumnDefinition { Width = GridLength.Auto },
            },
            Children = { name, more },
        };
        Grid.SetColumn(more, 1);
        row.ContextRequested += (sender, args) =>
        {
            args.Handled = true;
            var menu = GroupActions.Menu(Model, XamlRoot, group, allowMove: true);
            if (args.TryGetPosition(sender, out var point)) menu.ShowAt(sender, point);
            else menu.ShowAt(row);
        };
        return row;
    }

    private void OnBackClick(object sender, RoutedEventArgs args) => Frame.GoBack();

    private void OnOrderChanged(object sender, SelectionChangedEventArgs args)
    {
        if (_isLoading || Model.Preferences() is not { } current) return;
        Model.SetPreferences(current with
        {
            GroupSort = OrderBox.SelectedIndex == 1 ? GroupSortMode.NameAsc : GroupSortMode.Manual,
        });
    }

    private async void OnNewClick(object sender, RoutedEventArgs args) =>
        await GroupActions.NewAsync(Model, XamlRoot);
}
