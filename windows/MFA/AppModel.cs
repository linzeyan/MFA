using System.ComponentModel;
using System.Runtime.CompilerServices;
using MFA.Core;
using MFA.Platform;
using MFA.Sync;

namespace MFA;

/// <summary>
/// The one piece of state the whole app reads.
/// </summary>
/// <remarks>
/// It owns the open vault, and nothing else holds a <see cref="VaultHandle"/>,
/// so there is a single place where "change something, then seal and write"
/// happens. Every mutation goes through <see cref="Mutate"/>, which means a
/// change can never be left unsaved by a code path that forgot.
/// </remarks>
internal sealed class AppModel : INotifyPropertyChanged
{
    internal enum Phase { Loading, NeedsSetup, Locked, Unlocked }

    internal sealed record Notice(string Title, string Body);

    private readonly VaultStore _store = new();
    private VaultHandle? _vault;
    private DateTimeOffset? _leftForeground;

    public event PropertyChangedEventHandler? PropertyChanged;

    private Phase _current = Phase.Loading;
    internal Phase Current
    {
        get => _current;
        private set => Set(ref _current, value);
    }

    private IReadOnlyList<AccountView> _accounts = [];
    internal IReadOnlyList<AccountView> Accounts
    {
        get => _accounts;
        private set => Set(ref _accounts, value);
    }

    private IReadOnlyList<GroupView> _groups = [];
    internal IReadOnlyList<GroupView> Groups
    {
        get => _groups;
        private set => Set(ref _groups, value);
    }

    private string _query = "";
    internal string Query
    {
        get => _query;
        set { Set(ref _query, value); Refresh(); }
    }

    private string? _status;
    internal string? Status
    {
        get => _status;
        private set => Set(ref _status, value);
    }

    private Notice? _pendingNotice;

    /// <summary>
    /// Something to tell the user. The window clears it once it has been
    /// shown, so setting it again shows it again.
    /// </summary>
    internal Notice? PendingNotice
    {
        get => _pendingNotice;
        set => Set(ref _pendingNotice, value);
    }

    private bool _isSyncing;
    internal bool IsSyncing
    {
        get => _isSyncing;
        private set => Set(ref _isSyncing, value);
    }

    internal bool HasSyncKey => ProtectedSecrets.Load(ProtectedSecrets.SyncKeyName) is not null;

    /// <summary>
    /// Whether the app locks, and after how long.
    /// </summary>
    /// <remarks>
    /// Mirrored outside the vault because the vault cannot be read until the
    /// app is unlocked, and deciding whether to show the lock screen is the
    /// thing that happens first. Neither value is secret.
    /// </remarks>
    private static bool IsLockEnabled
    {
        get => LocalSetting.GetBool("lock-enabled", true);
        set => LocalSetting.SetBool("lock-enabled", value);
    }

    private static int BackgroundTimeoutSeconds
    {
        get => LocalSetting.GetInt("lock-timeout", 30);
        set => LocalSetting.SetInt("lock-timeout", value);
    }

    // --- lifecycle -------------------------------------------------------

    /// <summary>Works out whether this is a first run, and whether to lock.</summary>
    internal void Start()
    {
        if (!_store.Exists)
        {
            Current = Phase.NeedsSetup;
            return;
        }
        Current = IsLockEnabled ? Phase.Locked : Phase.Unlocked;
        if (Current == Phase.Unlocked) OpenVault();
    }

    /// <summary>First run: make a key, store it, and write an empty vault.</summary>
    internal void CreateVault() => Report(Strings.Get("ErrCreateVault"), () =>
    {
        var key = Mfa.GenerateDataKey();
        // Store the key before sealing anything with it: the other order
        // leaves a vault file nothing can read.
        ProtectedSecrets.Store(ProtectedSecrets.VaultKeyName, key);

        var vault = VaultHandle.Create(key);
        _store.Write(vault.Seal());
        Adopt(vault);
    });

    /// <summary>Called once Windows Hello has verified the user.</summary>
    internal void OnUnlocked() => OpenVault();

    internal void Lock()
    {
        _vault?.Dispose();
        _vault = null;
        Groups = [];
        Accounts = [];
        Query = "";
        Current = Phase.Locked;
    }

    internal void EnteredBackground() => _leftForeground = DateTimeOffset.UtcNow;

    /// <summary>Re-locks if the window was away longer than the user asked.</summary>
    internal void EnteredForeground()
    {
        var left = _leftForeground;
        _leftForeground = null;
        if (left is null || Current != Phase.Unlocked || !IsLockEnabled) return;

        if ((DateTimeOffset.UtcNow - left.Value).TotalSeconds >= BackgroundTimeoutSeconds)
        {
            Lock();
        }
    }

    private void OpenVault() => Report(Strings.Get("ErrOpenVault"), () =>
    {
        var key = ProtectedSecrets.Load(ProtectedSecrets.VaultKeyName);
        if (key is null)
        {
            // The file is here but the key cannot be unprotected: a different
            // Windows account, or a copied profile. The ciphertext is useless
            // now, and saying so beats an unexplained failure.
            PendingNotice = new Notice(
                Strings.Get("VaultForeignTitle"),
                Strings.Get("VaultForeignBody"));
            Current = Phase.NeedsSetup;
            return;
        }

        var file = _store.Read();
        if (file is null)
        {
            Current = Phase.NeedsSetup;
            return;
        }
        Adopt(VaultHandle.Open(key, file));
    });

    private void Adopt(VaultHandle vault)
    {
        _vault = vault;
        EnsureCredentialKey();
        MirrorLockSettings();
        Current = Phase.Unlocked;
        Refresh();
    }

    /// <summary>
    /// Mints this device's credential key if it does not have one, so that
    /// "the vault is open" implies "the passkey key exists".
    /// </summary>
    /// <remarks>
    /// This app cannot create or use passkeys, but it can be the device that
    /// starts a sync set, and the set's key file carries both keys. Without one
    /// here, an Android or Apple device joining a Windows-started set would
    /// have no key to seal passkeys under.
    /// </remarks>
    private static void EnsureCredentialKey()
    {
        if (ProtectedSecrets.Load(ProtectedSecrets.CredentialKeyName) is null)
        {
            ProtectedSecrets.Store(ProtectedSecrets.CredentialKeyName,
                                   Mfa.GenerateCredentialKey());
        }
    }

    private void MirrorLockSettings()
    {
        if (_vault is null) return;
        var config = _vault.LockConfig();
        IsLockEnabled = config.BiometricEnabled;
        BackgroundTimeoutSeconds = (int)config.BackgroundTimeoutSecs;
    }

    /// <summary>
    /// Recomputes the list. Called once a second by the window's timer, so the
    /// codes and countdown rings stay right without every row owning a timer.
    /// </summary>
    internal void Refresh()
    {
        if (_vault is null) return;
        var now = (ulong)DateTimeOffset.UtcNow.ToUnixTimeSeconds();

        try
        {
            // Groups first, and only when they differ: the list page rebuilds
            // on Accounts, which changes every second, but the Groups page
            // must not rebuild under an open menu.
            var groups = _vault.Groups();
            if (!groups.SequenceEqual(_groups)) Groups = groups;

            Accounts = string.IsNullOrWhiteSpace(Query)
                ? _vault.Accounts(now)
                : _vault.Search(Query, now);
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrReadAccounts"), exception.Message);
        }
    }

    // --- mutations -------------------------------------------------------

    private static long NowMs => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

    private void Mutate(string title, Action<VaultHandle> change)
    {
        if (_vault is null) return;
        Report(title, () =>
        {
            change(_vault);
            _store.Write(_vault.Seal());
            MirrorLockSettings();
            Refresh();
        });
    }

    /// <summary>Adds a scanned or pasted URI. Returns whether it was new.</summary>
    internal bool Add(string uri, string? groupId = null)
    {
        if (_vault is null) return false;

        string? existing = null;
        try
        {
            existing = _vault.DuplicateOfUri(uri);
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrAdd"), exception.Message);
            return false;
        }

        Mutate(Strings.Get("ErrAdd"), vault => vault.AddUri(uri, groupId, NowMs));
        Show(Strings.Get(existing is null ? "StatusAdded" : "StatusDuplicate"));
        return existing is null;
    }

    internal void Add(AccountDraft draft, string? groupId = null)
    {
        Mutate(Strings.Get("ErrAdd"), vault => vault.AddManual(draft, groupId, NowMs));
        Show(Strings.Get("StatusAdded"));
    }

    internal void Delete(string id) =>
        Mutate(Strings.Get("ErrDelete"), vault => vault.Delete(id, NowMs));

    internal void SetNote(string id, string? note) =>
        Mutate(Strings.Get("ErrSaveNote"), vault => vault.SetNote(id, note, NowMs));

    internal void Rename(string id, string? issuer, string account) =>
        Mutate(Strings.Get("ErrRename"), vault => vault.Rename(id, issuer, account, NowMs));

    internal void SetTotp(string id, string algorithm, byte digits, uint period) =>
        Mutate(Strings.Get("ErrSetTotp"),
               vault => vault.SetTotp(id, algorithm, digits, period, NowMs));

    /// <summary>Reorders one section: null is the ungrouped one. Pass that section's ids only.</summary>
    internal void Reorder(string? groupId, IEnumerable<string> ids) =>
        Mutate(Strings.Get("ErrReorder"), vault => vault.Reorder(groupId, ids, NowMs));

    internal void MoveToGroup(string id, string? groupId) =>
        Mutate(Strings.Get("ErrMoveToGroup"), vault => vault.MoveToGroup(id, groupId, NowMs));

    // --- groups ----------------------------------------------------------

    internal enum GroupResult { Saved, NameRefused, Failed }

    /// <summary>
    /// Creates a group, and optionally moves an account into it in the same
    /// write. A refused name comes back to the caller instead of becoming a
    /// notice, because the dialog shows it under the field.
    /// </summary>
    internal GroupResult AddGroup(string name, string? moveAccountId = null) =>
        MutateGroup(vault =>
        {
            var id = vault.AddGroup(name, NowMs);
            if (moveAccountId is not null) vault.MoveToGroup(moveAccountId, id, NowMs);
        });

    internal GroupResult RenameGroup(string id, string name) =>
        MutateGroup(vault => vault.RenameGroup(id, name, NowMs));

    internal void DeleteGroup(string id) =>
        Mutate(Strings.Get("ErrDeleteGroup"), vault => vault.DeleteGroup(id, NowMs));

    internal void SetGroupSort(string id, SortMode sort) =>
        Mutate(Strings.Get("ErrSaveGroup"), vault => vault.SetGroupSort(id, sort, NowMs));

    internal void ReorderGroups(IEnumerable<string> ids) =>
        Mutate(Strings.Get("ErrReorder"), vault => vault.ReorderGroups(ids, NowMs));

    private GroupResult MutateGroup(Action<VaultHandle> change)
    {
        var vault = _vault;
        if (vault is null) return GroupResult.Failed;

        var refused = false;
        var saved = false;
        Report(Strings.Get("ErrSaveGroup"), () =>
        {
            try
            {
                change(vault);
            }
            catch (MfaException exception) when (exception.Kind == ErrorKind.BadGroupName)
            {
                refused = true;
                return;
            }
            _store.Write(vault.Seal());
            Refresh();
            saved = true;
        });
        return refused ? GroupResult.NameRefused : saved ? GroupResult.Saved : GroupResult.Failed;
    }

    // --- collapsed groups (per device, not in the vault) ------------------

    internal void ToggleCollapsed(string groupId)
    {
        var collapsed = CollapsedGroups;
        if (!collapsed.Remove(groupId)) collapsed.Add(groupId);
        LocalSetting.SetString("collapsed-groups", string.Join(',', collapsed));
        Refresh();
    }

    // Ids are UUIDs, so a comma cannot occur inside one. An id whose group
    // is gone just sits here unused.
    internal static HashSet<string> CollapsedGroups =>
        LocalSetting.GetString("collapsed-groups", "")
            .Split(',', StringSplitOptions.RemoveEmptyEntries)
            .ToHashSet();

    internal void Copy(AccountView account)
    {
        var seconds = _vault?.Preferences().ClipboardClearSecs ?? 30;
        ClipboardCopier.Copy(account.Code, seconds);
        Show(Strings.Get("StatusCopied"));
    }

    /// <summary>
    /// The URI for a QR code to move the account elsewhere.
    /// <b>This contains the secret</b>, which is why it is a separate call.
    /// </summary>
    internal string? ExportUri(string id)
    {
        try
        {
            return _vault?.AccountUri(id);
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrReadAccount"), exception.Message);
            return null;
        }
    }

    // --- settings --------------------------------------------------------

    internal LockConfig? LockConfig() => _vault?.LockConfig();
    internal Preferences? Preferences() => _vault?.Preferences();
    internal SyncTargetView[] SyncTargets() => _vault?.SyncTargets() ?? [];

    internal void SetLockConfig(LockConfig config) =>
        Mutate(Strings.Get("ErrSaveLock"), vault => vault.SetLockConfig(config, NowMs));

    internal void SetPreferences(Preferences preferences) =>
        Mutate(Strings.Get("ErrSavePrefs"), vault => vault.SetPreferences(preferences, NowMs));

    internal void UpsertSyncTarget(SyncTargetView target, string? token)
    {
        if (_vault is null) return;
        Report(Strings.Get("ErrSaveTarget"), () =>
        {
            var id = _vault.UpsertSyncTarget(target, NowMs);
            _store.Write(_vault.Seal());
            if (!string.IsNullOrEmpty(token)) ProtectedSecrets.StoreToken(id, token);
            Refresh();
        });
    }

    internal void RemoveSyncTarget(string id)
    {
        Mutate(Strings.Get("ErrRemoveTarget"), vault => vault.RemoveSyncTarget(id, NowMs));
        ProtectedSecrets.DeleteToken(id);
    }

    // --- backup ----------------------------------------------------------

    internal byte[]? ExportBackup(string password)
    {
        try
        {
            return _vault?.ExportBackup(password);
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrExport"), exception.Message);
            return null;
        }
    }

    internal void ImportBackup(byte[] file, string password)
    {
        if (_vault is null) return;
        try
        {
            var summary = _vault.ImportBackup(file, password);
            // Only write once the import succeeded: the core leaves the vault
            // untouched on a wrong password, and so should the file.
            _store.Write(_vault.Seal());
            Refresh();
            Show(summary.Added == 0
                ? Strings.Get("BackupNothingNew")
                : Strings.Count("BackupRestored", (int)summary.Added, summary.Added));
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrImport"), exception.Message);
        }
    }

    // --- migration -------------------------------------------------------

    internal void ImportMigration(IReadOnlyList<string> uris)
    {
        if (_vault is null) return;
        try
        {
            var result = _vault.ImportMigration(uris, NowMs);
            _store.Write(_vault.Seal());
            Refresh();

            if (result.Skipped.Length == 0)
            {
                Show(Strings.Count("Imported", (int)result.Summary.Added, result.Summary.Added));
            }
            else
            {
                // Never silent: a user told nothing will assume everything
                // came across and find out when they cannot log in.
                PendingNotice = new Notice(
                    Strings.Format("ImportPartialTitle", result.Summary.Added, result.Skipped.Length),
                    string.Join("\n", result.Skipped.Select(s => $"{s.DisplayName} — {s.Reason}")));
            }
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(Strings.Get("ErrImport"), exception.Message);
        }
    }

    // --- sync ------------------------------------------------------------

    internal async Task SyncNowAsync()
    {
        if (_vault is null || IsSyncing) return;

        var key = ProtectedSecrets.Load(ProtectedSecrets.SyncKeyName);
        if (key is null)
        {
            PendingNotice = new Notice(Strings.Get("SyncNotSetTitle"), Strings.Get("SyncNotSetBody"));
            return;
        }

        IsSyncing = true;
        try
        {
            var result = await new SyncCoordinator(_vault, key).RunAsync();
            _store.Write(_vault.Seal());
            Refresh();

            if (result.Problems.Count > 0)
            {
                PendingNotice = new Notice(Strings.Get("SyncProblemTitle"),
                    string.Join("\n", result.Problems.Select(p => $"{p.Label}: {p.Message}")));
            }
            else
            {
                Show(SummaryLine(result.Summary));
            }
        }
        catch (Exception exception)
        {
            PendingNotice = new Notice(Strings.Get("SyncFailedTitle"), exception.Message);
        }
        finally
        {
            IsSyncing = false;
        }
    }

    /// <summary>
    /// Starts a new sync set on this device.
    /// </summary>
    /// <remarks>
    /// The set brings its own credential key, so any passkeys already in this
    /// vault — put there by another device — are resealed under it first. The
    /// vault is written before the stored keys are replaced: if the write
    /// fails, nothing has changed and the user can try again.
    /// </remarks>
    internal void CreateSyncSet() => Report(Strings.Get("ErrSetupSync"), () =>
    {
        if (_vault is null) return;
        var keys = Mfa.NewSetKeys();
        var current = ProtectedSecrets.Load(ProtectedSecrets.CredentialKeyName);
        if (current is not null)
        {
            _vault.AdoptCredentialKey(current, keys.Credential);
            _store.Write(_vault.Seal());
        }
        ProtectedSecrets.Store(ProtectedSecrets.SyncKeyName, keys.Sync);
        ProtectedSecrets.Store(ProtectedSecrets.CredentialKeyName, keys.Credential);
        Show(Strings.Get("StatusSyncSetUp"));
    });

    internal async Task<string?> PublishKeyFileAsync(string password)
    {
        if (_vault is null) return Strings.Get("VaultNotOpen");
        var key = ProtectedSecrets.Load(ProtectedSecrets.SyncKeyName);
        var credential = ProtectedSecrets.Load(ProtectedSecrets.CredentialKeyName);
        if (key is null || credential is null) return Strings.Get("SyncNotSetHere");

        try
        {
            await new SyncCoordinator(_vault, key).PublishKeyFileAsync(credential, password);
            Show(Strings.Get("StatusKeyPublished"));
            return null;
        }
        catch (Exception exception)
        {
            return exception.Message;
        }
    }

    /// <summary>
    /// Joins an existing sync set. Same ordering as <see cref="CreateSyncSet"/>,
    /// for the same reason.
    /// </summary>
    internal async Task<string?> JoinSyncSetAsync(string password)
    {
        if (_vault is null) return Strings.Get("VaultNotOpen");

        try
        {
            // Any key will do to build the providers; only the targets and
            // their tokens matter for reading the key file.
            var placeholder = ProtectedSecrets.Load(ProtectedSecrets.SyncKeyName) ?? new byte[32];
            var keyFile = await new SyncCoordinator(_vault, placeholder).FetchKeyFileAsync();
            if (keyFile is null)
            {
                return Strings.Get("NoKeyFile");
            }

            var keys = Mfa.UnwrapSetKeys(keyFile, password);
            var current = ProtectedSecrets.Load(ProtectedSecrets.CredentialKeyName);
            if (current is not null)
            {
                _vault.AdoptCredentialKey(current, keys.Credential);
                _store.Write(_vault.Seal());
            }
            ProtectedSecrets.Store(ProtectedSecrets.SyncKeyName, keys.Sync);
            ProtectedSecrets.Store(ProtectedSecrets.CredentialKeyName, keys.Credential);
            Show(Strings.Get("StatusJoined"));
            return null;
        }
        catch (Exception exception)
        {
            return exception.Message;
        }
    }

    private static string SummaryLine(MergeSummary summary)
    {
        if (!summary.Changed) return Strings.Get("SummaryUpToDate");

        var parts = new List<string>();
        if (summary.Added > 0) parts.Add(Strings.Format("SummaryAdded", summary.Added));
        if (summary.Updated > 0) parts.Add(Strings.Format("SummaryUpdated", summary.Updated));
        if (summary.Deleted > 0) parts.Add(Strings.Format("SummaryRemoved", summary.Deleted));
        if (summary.Deduped > 0)
        {
            parts.Add(Strings.Count("SummaryMerged", (int)summary.Deduped, summary.Deduped));
        }
        return parts.Count == 0
            ? Strings.Get("SummarySynced")
            : Strings.Format("SummarySyncedWith", string.Join(Strings.Get("SummarySeparator"), parts));
    }

    // --- reset -----------------------------------------------------------

    /// <summary>
    /// Deletes everything on this machine.
    /// </summary>
    /// <remarks>
    /// Takes the keys as well as the file: leaving them behind would mean a
    /// recovered file could still be read.
    /// </remarks>
    internal void ResetEverything()
    {
        Lock();
        _store.DeleteFile();
        ProtectedSecrets.DeleteEverything();
        Current = Phase.NeedsSetup;
    }

    // --- reporting -------------------------------------------------------

    private void Show(string text)
    {
        Status = text;
        _ = ClearStatusLaterAsync(text);
    }

    private async Task ClearStatusLaterAsync(string text)
    {
        await Task.Delay(TimeSpan.FromSeconds(3));
        if (Status == text) Status = null;
    }

    /// <summary>Runs a block, turning any failure into something readable.</summary>
    private void Report(string title, Action block)
    {
        try
        {
            block();
        }
        catch (MfaException exception)
        {
            PendingNotice = new Notice(title, exception.Message);
        }
        catch (Exception exception)
        {
            PendingNotice = new Notice(title, exception.Message);
        }
    }

    private void Set<T>(ref T field, T value, [CallerMemberName] string? name = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value)) return;
        field = value;
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
    }
}

/// <summary>
/// The two non-secret settings the app needs before the vault is open.
/// </summary>
/// <remarks>
/// A plain file rather than <c>ApplicationData</c>, because the app has to run
/// unpackaged as well as packaged and the WinRT settings API is not available
/// unpackaged.
/// </remarks>
internal static class LocalSetting
{
    private static readonly string Path = System.IO.Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "MFA",
        "settings.json");

    internal static bool GetBool(string name, bool fallback) =>
        Read().TryGetValue(name, out var value) && bool.TryParse(value, out var parsed)
            ? parsed : fallback;

    internal static void SetBool(string name, bool value) => Write(name, value.ToString());

    internal static int GetInt(string name, int fallback) =>
        Read().TryGetValue(name, out var value) && int.TryParse(value, out var parsed)
            ? parsed : fallback;

    internal static void SetInt(string name, int value) => Write(name, value.ToString());

    internal static string GetString(string name, string fallback) =>
        Read().TryGetValue(name, out var value) ? value : fallback;

    internal static void SetString(string name, string value) => Write(name, value);

    private static Dictionary<string, string> Read()
    {
        if (!File.Exists(Path)) return [];
        try
        {
            return System.Text.Json.JsonSerializer
                .Deserialize<Dictionary<string, string>>(File.ReadAllText(Path)) ?? [];
        }
        catch (Exception)
        {
            return [];
        }
    }

    private static void Write(string name, string value)
    {
        var settings = Read();
        settings[name] = value;
        Directory.CreateDirectory(System.IO.Path.GetDirectoryName(Path)!);
        File.WriteAllText(Path, System.Text.Json.JsonSerializer.Serialize(settings));
    }
}
