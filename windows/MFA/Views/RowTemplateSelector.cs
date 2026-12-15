using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MFA.Views;

/// <summary>
/// Picks the template for each kind of list row. Public because XAML
/// instantiates it; the row types it switches on are not.
/// </summary>
public sealed partial class RowTemplateSelector : DataTemplateSelector
{
    public DataTemplate? Account { get; set; }
    public DataTemplate? Header { get; set; }
    public DataTemplate? StaticHeader { get; set; }
    public DataTemplate? Empty { get; set; }

    protected override DataTemplate? SelectTemplateCore(object item) => item switch
    {
        GroupHeaderRow { Toggleable: true } => Header,
        GroupHeaderRow => StaticHeader,
        EmptyGroupRow => Empty,
        _ => Account,
    };

    protected override DataTemplate? SelectTemplateCore(object item, DependencyObject container) =>
        SelectTemplateCore(item);
}
