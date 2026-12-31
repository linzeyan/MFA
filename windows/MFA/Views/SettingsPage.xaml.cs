using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Navigation;
using MFA.Core;
using MFA.Platform;
using MFA.Sync;
using Windows.Storage.Pickers;

namespace MFA.Views;

/// <summary>
/// Settings. Everything here lives in the vault, so it travels to the other
/// devices, except the tokens, which are named as staying put.
/// </summary>
public sealed partial class SettingsPage : Page
{
    private MainWindow _window = null!;
    private AppModel Model => _window.Model;
    private bool _isLoading;

    private static readonly uint[] Timeouts = [0, 30, 60, 300];
    private static readonly uint[] ClipboardSeconds = [15, 30, 60];

    public SettingsPage() => InitializeComponent();

    protected override void OnNavigatedTo(NavigationEventArgs args)
    {
        _window = (MainWindow)args.Parameter;
        Load();
    }

    private void Load()
    {
        // Setting a control's value raises its changed event, which would save
        // what we have just read back over the top of it.
        _isLoading = true;

        LanguageBox.SelectedIndex = AppLanguage.SavedIndex;

        if (Model.LockConfig() is { } lock_)
        {
            LockToggle.IsOn = lock_.BiometricEnabled;
            TimeoutBox.SelectedIndex = Math.Max(0, Array.IndexOf(Timeouts, lock_.BackgroundTimeoutSecs));
            TimeoutBox.IsEnabled = lock_.BiometricEnabled;
        }

        if (Model.Preferences() is { } preferences)
        {
            ClipboardBox.SelectedIndex =
                Math.Max(0, Array.IndexOf(ClipboardSeconds, preferences.ClipboardClearSecs));
            SortBox.SelectedIndex = preferences.Sort == SortMode.Manual ? 0 : 1;
        }

        LockNote.Text = Strings.Get("LockNote");
        VersionLabel.Text = $"MFA {Mfa.LibraryVersion()}";

        ShowTargets();
        _isLoading = false;
    }

    private void ShowTargets()
    {
        var targets = Model.SyncTargets();
        Targets.ItemsSource = targets
            .Select(target => new
            {
                target.Id,
                Display = $"{target.Label} — {KindName(target.Kind)} — {target.Location}" +
                          (target.Enabled ? "" : Strings.Get("TargetOff")),
            })
            .ToList();
        Targets.DisplayMemberPath = "Display";

        SyncSetup.Visibility = Model.HasSyncKey ? Visibility.Collapsed : Visibility.Visible;
        PublishButton.IsEnabled = Model.HasSyncKey && targets.Length > 0;
    }

    private static string KindName(SyncKind kind) => Strings.Get("Kind" + kind);

    private void OnBackClick(object sender, RoutedEventArgs args) => Frame.GoBack();

    private void OnLanguageChanged(object sender, SelectionChangedEventArgs args)
    {
        if (_isLoading || LanguageBox.SelectedIndex < 0) return;
        if (LanguageBox.SelectedIndex == AppLanguage.SavedIndex) return;
        AppLanguage.Save(LanguageBox.SelectedIndex);
        LanguageRestart.IsOpen = true;
    }

    // --- lock ------------------------------------------------------------

    private void OnLockToggled(object sender, RoutedEventArgs args)
    {
        if (_isLoading || Model.LockConfig() is not { } current) return;
        Model.SetLockConfig(current with { BiometricEnabled = LockToggle.IsOn });
        TimeoutBox.IsEnabled = LockToggle.IsOn;
    }

    private void OnTimeoutChanged(object sender, SelectionChangedEventArgs args)
    {
        if (_isLoading || Model.LockConfig() is not { } current) return;
        Model.SetLockConfig(current with
        {
            BackgroundTimeoutSecs = Timeouts[Math.Max(0, TimeoutBox.SelectedIndex)],
        });
    }

    // --- list ------------------------------------------------------------

    private void OnClipboardChanged(object sender, SelectionChangedEventArgs args)
    {
        if (_isLoading || Model.Preferences() is not { } current) return;
        Model.SetPreferences(current with
        {
            ClipboardClearSecs = ClipboardSeconds[Math.Max(0, ClipboardBox.SelectedIndex)],
        });
    }

    private void OnSortChanged(object sender, SelectionChangedEventArgs args)
    {
        if (_isLoading || Model.Preferences() is not { } current) return;
        Model.SetPreferences(current with
        {
            Sort = SortBox.SelectedIndex == 0 ? SortMode.Manual : SortMode.IssuerAsc,
        });
    }

    // --- sync ------------------------------------------------------------

    private void OnCreateSyncSetClick(object sender, RoutedEventArgs args)
    {
        Model.CreateSyncSet();
        ShowTargets();
    }

    private async void OnJoinClick(object sender, RoutedEventArgs args)
    {
        var password = await AskPasswordAsync(
            Strings.Get("JoinTitle"), Strings.Get("JoinBody"));
        if (password is null) return;

        var failure = await Model.JoinSyncSetAsync(password);
        if (failure is not null) Model.PendingNotice = new AppModel.Notice(Strings.Get("ErrJoin"), failure);
        ShowTargets();
    }

    private async void OnPublishClick(object sender, RoutedEventArgs args)
    {
        var password = await AskPasswordAsync(
            Strings.Get("PublishTitle"), Strings.Get("PublishBody"),
            minimumLength: 8);
        if (password is null) return;

        var failure = await Model.PublishKeyFileAsync(password);
        if (failure is not null) Model.PendingNotice = new AppModel.Notice(Strings.Get("ErrPublish"), failure);
    }

    private async void OnAddTargetClick(object sender, RoutedEventArgs args) =>
        await EditTargetAsync(null);

    private async void OnTargetClick(object sender, ItemClickEventArgs args)
    {
        var id = args.ClickedItem?.GetType().GetProperty("Id")?.GetValue(args.ClickedItem) as string;
        var target = Model.SyncTargets().FirstOrDefault(candidate => candidate.Id == id);
        if (target is not null) await EditTargetAsync(target);
    }

    private async Task EditTargetAsync(SyncTargetView? existing)
    {
        var kind = new ComboBox { Header = Strings.Get("TargetKind") };
        foreach (var name in Enum.GetValues<SyncKind>()) kind.Items.Add(KindName(name));
        kind.SelectedIndex = existing is null ? 3 : (int)existing.Kind;
        kind.IsEnabled = existing is null;

        var label = new TextBox { Header = Strings.Get("TargetName"), Text = existing?.Label ?? "" };
        var location = new TextBox
        {
            Header = Strings.Get("TargetWhere"),
            Text = existing?.Location ?? "",
            PlaceholderText = Strings.Get("TargetWherePlaceholder"),
        };
        var token = new PasswordBox { Header = Strings.Get("TargetToken") };
        var enabled = new ToggleSwitch { Header = Strings.Get("TargetEnabled"), IsOn = existing?.Enabled ?? true };

        var problem = new TextBlock { Visibility = Visibility.Collapsed, TextWrapping = TextWrapping.Wrap };

        bool Refused()
        {
            var text = (SyncKind)kind.SelectedIndex == SyncKind.Server && enabled.IsOn
                ? HttpProvider.AddressProblem(location.Text)
                : null;
            problem.Text = text ?? "";
            problem.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
            return text is not null;
        }
        if (existing is not null) Refused();

        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = existing is null ? Strings.Get("TargetAddTitle") : existing.Label,
            Content = new StackPanel
            {
                Spacing = 8,
                Width = 420,
                Children = { kind, label, location, token, enabled, problem },
            },
            PrimaryButtonText = Strings.Get("CommonSave"),
            SecondaryButtonText = existing is null ? "" : Strings.Get("CommonRemove"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Primary,
        };
        dialog.PrimaryButtonClick += (_, buttonArgs) => buttonArgs.Cancel = Refused();

        switch (await dialog.ShowAsync())
        {
            case ContentDialogResult.Primary:
                var chosen = (SyncKind)Math.Max(0, kind.SelectedIndex);
                Model.UpsertSyncTarget(
                    new SyncTargetView(
                        existing?.Id ?? "",
                        chosen,
                        label.Text.Length == 0 ? chosen.ToString() : label.Text,
                        location.Text,
                        enabled.IsOn),
                    token.Password.Length == 0 ? null : token.Password);
                break;

            case ContentDialogResult.Secondary when existing is not null:
                Model.RemoveSyncTarget(existing.Id);
                break;
        }
        ShowTargets();
    }

    // --- backup ----------------------------------------------------------

    private async void OnExportClick(object sender, RoutedEventArgs args)
    {
        // The backup password is not a second factor here: it protects the
        // file afterwards, and whoever typed it is whoever is at an unlocked
        // machine. Exporting takes every account — and now every passkey,
        // which is a login rather than half of one — off the machine in one
        // file, so it asks who is asking (spec §4, question 10). Before the
        // password prompt, so a cancel costs nothing.
        if (await WindowsHello.AuthorizeAsync(Strings.Get("HelloExport"))
            != WindowsHello.Outcome.Succeeded)
        {
            return;
        }

        var password = await AskPasswordAsync(
            Strings.Get("ExportTitle"),
            Strings.Get("ExportBody"),
            minimumLength: 8,
            confirm: true);
        if (password is null) return;

        var bytes = Model.ExportBackup(password);
        if (bytes is null) return;

        var picker = new FileSavePicker { SuggestedFileName = "mfa-backup" };
        picker.FileTypeChoices.Add(Strings.Get("BackupFileType"), [".mfabackup"]);
        Attach(picker);

        var file = await picker.PickSaveFileAsync();
        if (file is not null) await Windows.Storage.FileIO.WriteBytesAsync(file, bytes);
    }

    private async void OnImportClick(object sender, RoutedEventArgs args)
    {
        var picker = new FileOpenPicker();
        picker.FileTypeFilter.Add(".mfabackup");
        picker.FileTypeFilter.Add("*");
        Attach(picker);

        var file = await picker.PickSingleFileAsync();
        if (file is null) return;

        var bytes = (await Windows.Storage.FileIO.ReadBufferAsync(file)).ToArray();
        var password = await AskPasswordAsync(
            Strings.Get("ImportTitle"), Strings.Get("ImportBody"));
        if (password is null) return;

        Model.ImportBackup(bytes, password);
    }

    // --- reset -----------------------------------------------------------

    private async void OnResetClick(object sender, RoutedEventArgs args)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Strings.Get("ResetTitle"),
            Content = new TextBlock
            {
                Text = Strings.Get("ResetBody"),
                TextWrapping = TextWrapping.Wrap,
            },
            PrimaryButtonText = Strings.Get("CommonDelete"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Close,
        };

        if (await dialog.ShowAsync() == ContentDialogResult.Primary) Model.ResetEverything();
    }

    // --- shared ----------------------------------------------------------

    /// <summary>Asks for a password, or null if the user backed out.</summary>
    private async Task<string?> AskPasswordAsync(
        string title,
        string explanation,
        int minimumLength = 1,
        bool confirm = false)
    {
        var first = new PasswordBox { Header = Strings.Get("PasswordField") };
        var again = new PasswordBox { Header = Strings.Get("PasswordAgain") };
        var problem = new TextBlock { Visibility = Visibility.Collapsed, TextWrapping = TextWrapping.Wrap };

        var panel = new StackPanel
        {
            Spacing = 8,
            Width = 380,
            Children = { new TextBlock { Text = explanation, TextWrapping = TextWrapping.Wrap }, first },
        };
        if (confirm) panel.Children.Add(again);
        panel.Children.Add(problem);

        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = title,
            Content = panel,
            PrimaryButtonText = Strings.Get("CommonContinue"),
            CloseButtonText = Strings.Get("CommonCancel"),
            DefaultButton = ContentDialogButton.Primary,
        };

        dialog.PrimaryButtonClick += (_, buttonArgs) =>
        {
            if (first.Password.Length < minimumLength)
            {
                problem.Text = Strings.Format("PasswordMin", minimumLength);
                problem.Visibility = Visibility.Visible;
                buttonArgs.Cancel = true;
            }
            else if (confirm && first.Password != again.Password)
            {
                problem.Text = Strings.Get("PasswordMismatch");
                problem.Visibility = Visibility.Visible;
                buttonArgs.Cancel = true;
            }
        };

        return await dialog.ShowAsync() == ContentDialogResult.Primary ? first.Password : null;
    }

    /// <summary>
    /// Tells a picker which window owns it. An unpackaged WinUI app throws
    /// without this instead of opening the picker.
    /// </summary>
    private static void Attach(object picker)
    {
        if (App.MainWindow is not { } window) return;
        var handle = WinRT.Interop.WindowNative.GetWindowHandle(window);
        WinRT.Interop.InitializeWithWindow.Initialize(picker, handle);
    }
}
