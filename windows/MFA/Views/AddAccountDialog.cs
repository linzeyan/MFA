using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MFA.Core;
using Windows.Storage.Pickers;

namespace MFA.Views;

/// <summary>
/// The ways an account can get in on Windows (spec §1).
/// </summary>
/// <remarks>
/// No camera flow: a desktop with a webcam pointed at a screen is a worse
/// experience than reading the picture, and it would mean asking for the
/// webcam capability. So: paste the link, read a picture of the QR code, or
/// type the key.
/// <para/>
/// Built in code rather than XAML because it is one dialog with three sections
/// and no reusable parts; a XAML pair for it would be two files to keep in
/// step for no gain.
/// </remarks>
internal sealed class AddAccountDialog : ContentDialog
{
    private readonly AppModel _model;

    private readonly TextBox _pasted = new()
    {
        PlaceholderText = "otpauth://totp/…",
        AcceptsReturn = true,
        Height = 64,
    };

    private readonly ComboBox _group = new() { Header = Strings.Get("FieldGroup") };

    private readonly TextBox _issuer = new() { Header = Strings.Get("FieldService"), PlaceholderText = "GitHub" };
    private readonly TextBox _account = new() { Header = Strings.Get("FieldAccount"), PlaceholderText = "you@example.com" };
    private readonly TextBox _secret = new() { Header = Strings.Get("FieldSecret"), PlaceholderText = "JBSW Y3DP EHPK 3PXP" };
    private readonly ComboBox _algorithm = new() { Header = Strings.Get("FieldAlgorithm"), SelectedIndex = 0 };
    private readonly ComboBox _digits = new() { Header = Strings.Get("FieldDigits"), SelectedIndex = 0 };
    private readonly ComboBox _period = new() { Header = Strings.Get("FieldPeriod"), SelectedIndex = 0 };
    private readonly TextBlock _problem = new()
    {
        Visibility = Visibility.Collapsed,
        TextWrapping = TextWrapping.Wrap,
    };

    internal AddAccountDialog(AppModel model)
    {
        _model = model;

        Title = Strings.Get("AddTitle");
        CloseButtonText = Strings.Get("CommonCancel");
        PrimaryButtonText = Strings.Get("CommonAdd");
        DefaultButton = ContentDialogButton.Primary;

        GroupChoices.Fill(_group, model.Groups, null);

        TotpChoices.Fill(_algorithm, _digits, _period, [30, 60]);
        _algorithm.SelectedIndex = 0;
        _digits.SelectedIndex = 0;
        _period.SelectedIndex = 0;

        var fromPicture = new Button { Content = Strings.Get("AddFromPicture") };
        fromPicture.Click += async (_, _) => await ReadPictureAsync();

        var addLink = new Button { Content = Strings.Get("AddFromLink") };
        addLink.Click += (_, _) => AddFromLink();

        Content = new ScrollViewer
        {
            Content = new StackPanel
            {
                Spacing = 12,
                Width = 400,
                Children =
                {
                    _group,
                    fromPicture,
                    new TextBlock { Text = Strings.Get("AddPaste") },
                    _pasted,
                    addLink,
                    new TextBlock
                    {
                        Text = Strings.Get("AddManualHelp"),
                        TextWrapping = TextWrapping.Wrap,
                        Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"],
                    },
                    _issuer, _account, _secret, _algorithm, _digits, _period,
                    _problem,
                },
            },
        };

        PrimaryButtonClick += (_, args) =>
        {
            // Keeping the dialog open on a failure means the user does not
            // retype everything.
            if (!AddTyped()) args.Cancel = true;
        };
    }

    private void AddFromLink()
    {
        var uri = _pasted.Text.Trim();
        if (uri.Length == 0) return;

        if (_model.Add(uri, GroupChoices.Selected(_group)))
        {
            Hide();
        }
        else
        {
            // Add() has already reported why; this is the nudge that it was
            // not a new account.
            _pasted.Text = "";
        }
    }

    private bool AddTyped()
    {
        if (_secret.Text.Trim().Length == 0) return false;
        if (_issuer.Text.Length == 0 && _account.Text.Length == 0)
        {
            Fail(Strings.Get("NeedName"));
            return false;
        }

        _model.Add(new AccountDraft(
            Issuer: _issuer.Text.Length == 0 ? null : _issuer.Text,
            Account: _account.Text,
            Secret: _secret.Text,
            Algorithm: TotpChoices.Algorithm(_algorithm),
            Digits: TotpChoices.Digits(_digits),
            Period: TotpChoices.Period(_period)),
            GroupChoices.Selected(_group));

        return true;
    }

    private async Task ReadPictureAsync()
    {
        var picker = new FileOpenPicker();
        foreach (var extension in new[] { ".png", ".jpg", ".jpeg", ".bmp" })
        {
            picker.FileTypeFilter.Add(extension);
        }

        // An unpackaged WinUI app has to be told which window owns the picker,
        // or it throws instead of opening.
        if (App.MainWindow is { } window)
        {
            var handle = WinRT.Interop.WindowNative.GetWindowHandle(window);
            WinRT.Interop.InitializeWithWindow.Initialize(picker, handle);
        }

        var file = await picker.PickSingleFileAsync();
        if (file is null) return;

        var bytes = (await Windows.Storage.FileIO.ReadBufferAsync(file)).ToArray();
        try
        {
            var uris = Mfa.DecodeQrImage(bytes);

            // A picture can hold a migration export; those go through the
            // import, not the one-account path.
            var migrations = uris
                .Where(uri => uri.StartsWith("otpauth-migration://", StringComparison.OrdinalIgnoreCase))
                .ToList();
            if (migrations.Count > 0)
            {
                _model.ImportMigration(migrations);
                Hide();
                return;
            }

            var groupId = GroupChoices.Selected(_group);
            if (uris.Any(uri => _model.Add(uri, groupId))) Hide();
        }
        catch (MfaException exception)
        {
            Fail(exception.Kind == ErrorKind.NoQrCode
                ? Strings.Get("AddNoQr")
                : exception.Message);
        }
    }

    private void Fail(string message)
    {
        _problem.Text = message;
        _problem.Visibility = Visibility.Visible;
    }
}
