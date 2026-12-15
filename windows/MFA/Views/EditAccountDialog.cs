using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MFA.Core;

namespace MFA.Views;

internal sealed class EditAccountDialog : ContentDialog
{
    private readonly AppModel _model;
    private readonly AccountView _account;

    private readonly TextBox _issuer = new() { Header = Strings.Get("FieldService") };
    private readonly TextBox _name = new() { Header = Strings.Get("FieldAccount") };
    private readonly TextBox _note = new()
    {
        Header = Strings.Get("FieldNote"),
        AcceptsReturn = true,
        TextWrapping = TextWrapping.Wrap,
        MinHeight = 72,
    };
    private readonly ComboBox _group = new() { Header = Strings.Get("FieldGroup") };
    private readonly ComboBox _algorithm = new() { Header = Strings.Get("FieldAlgorithm") };
    private readonly ComboBox _digits = new() { Header = Strings.Get("FieldDigits") };
    private readonly ComboBox _period = new() { Header = Strings.Get("FieldPeriod") };
    private readonly TextBlock _problem = new()
    {
        Visibility = Visibility.Collapsed,
        TextWrapping = TextWrapping.Wrap,
    };

    internal EditAccountDialog(AppModel model, AccountView account)
    {
        _model = model;
        _account = account;

        Title = Strings.Get("EditTitle");
        PrimaryButtonText = Strings.Get("CommonSave");
        CloseButtonText = Strings.Get("CommonCancel");
        DefaultButton = ContentDialogButton.Primary;

        GroupChoices.Fill(_group, model.Groups, account.GroupId);

        var periods = new List<uint> { 30, 60 };
        if (!periods.Contains(account.Period)) periods.Add(account.Period);
        TotpChoices.Fill(_algorithm, _digits, _period, periods);

        _issuer.Text = account.Issuer ?? "";
        _name.Text = account.Account;
        _note.Text = account.Note ?? "";
        _algorithm.SelectedIndex = Math.Max(0, _algorithm.Items.IndexOf(account.Algorithm.ToUpperInvariant()));
        _digits.SelectedIndex = Math.Max(0, _digits.Items.IndexOf(account.Digits.ToString()));
        _period.SelectedIndex = periods.IndexOf(account.Period);

        Content = new ScrollViewer
        {
            Content = new StackPanel
            {
                Spacing = 12,
                Width = 400,
                Children =
                {
                    _issuer, _name, _note, _group, _algorithm, _digits, _period,
                    new TextBlock
                    {
                        Text = Strings.Get("EditTotpHelp"),
                        TextWrapping = TextWrapping.Wrap,
                        Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
                    },
                    _problem,
                },
            },
        };

        PrimaryButtonClick += (_, args) =>
        {
            if (!Save()) args.Cancel = true;
        };
    }

    private bool Save()
    {
        var issuer = _issuer.Text.Trim();
        var name = _name.Text.Trim();
        if (issuer.Length == 0 && name.Length == 0)
        {
            _problem.Text = Strings.Get("NeedName");
            _problem.Visibility = Visibility.Visible;
            return false;
        }

        if (issuer != (_account.Issuer ?? "") || name != _account.Account)
        {
            _model.Rename(_account.Id, issuer.Length == 0 ? null : issuer, name);
        }

        if (_note.Text != (_account.Note ?? ""))
        {
            _model.SetNote(_account.Id, _note.Text.Length == 0 ? null : _note.Text);
        }

        var groupId = GroupChoices.Selected(_group);
        if (groupId != _account.GroupId)
        {
            _model.MoveToGroup(_account.Id, groupId);
        }

        var algorithm = TotpChoices.Algorithm(_algorithm);
        var digits = TotpChoices.Digits(_digits);
        var period = TotpChoices.Period(_period);
        if (!string.Equals(algorithm, _account.Algorithm, StringComparison.OrdinalIgnoreCase)
            || digits != _account.Digits
            || period != _account.Period)
        {
            _model.SetTotp(_account.Id, algorithm, digits, period);
        }

        return true;
    }
}
