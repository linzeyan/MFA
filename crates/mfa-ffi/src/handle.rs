//! The handle a platform holds on to.
//!
//! The core is free of I/O on purpose, and that stays true here: this object
//! holds the decrypted vault and its data key in memory, and the platform does
//! every bit of reading, writing and networking. So the shape of a session is
//! always the same on all four platforms:
//!
//! 1. Get the data key from the platform's secure store, or
//!    [`crate::generate_data_key`] on first run.
//! 2. [`VaultHandle::open`] the vault file the platform read, or
//!    [`VaultHandle::create`] if there is none.
//! 3. Call methods. After anything that changes the vault, call
//!    [`VaultHandle::seal`] and write the bytes back.
//!
//! Time is always passed in — `now_ms` for edits, `now_secs` for codes — so
//! the vault never reads a clock and the same call is reproducible in a test.

use std::collections::BTreeSet;
use std::sync::Mutex;

use mfa_core::backup;
use mfa_core::crypto::{DataKey, KdfParams};
use mfa_core::migration::MigrationCollector;
use mfa_core::passkey::Passkey;
use mfa_core::sync::{self, RemoteState};
use mfa_core::vault::{self, Account, Entry, PasskeyRecord};
use mfa_core::{OtpauthUri, Uuid, Vault};

use crate::error::{ErrorKind, MfaError, Result};
use crate::types::*;

/// An open vault.
#[derive(Debug, uniffi::Object)]
pub struct VaultHandle {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    vault: Vault,
    key: DataKey,
}

#[uniffi::export]
impl VaultHandle {
    /// An empty vault, for a first run.
    ///
    /// `data_key` comes from [`crate::generate_data_key`] and must be put in
    /// the platform's secure store before the vault is sealed, or the file
    /// will not be readable again.
    #[uniffi::constructor]
    pub fn create(data_key: Vec<u8>) -> Result<Self> {
        Self::with(Vault::new(), data_key)
    }

    /// Opens a vault file read by the platform.
    #[uniffi::constructor]
    pub fn open(data_key: Vec<u8>, file: Vec<u8>) -> Result<Self> {
        let key = data_key_from(&data_key)?;
        let vault = Vault::open(&key, &file)?;
        Ok(Self {
            state: Mutex::new(State { vault, key }),
        })
    }

    /// The encrypted vault, to be written back by the platform.
    ///
    /// Write it atomically — temporary file, then rename — or a crash during
    /// the write can leave a vault that no longer decrypts.
    pub fn seal(&self) -> Result<Vec<u8>> {
        let state = self.lock();
        Ok(state.vault.seal(&state.key)?)
    }

    /// How many accounts there are.
    pub fn count(&self) -> u32 {
        self.lock().vault.len() as u32
    }

    /// Every account, in display order, with its code at `now_secs`.
    pub fn accounts(&self, now_secs: u64) -> Result<Vec<AccountView>> {
        let state = self.lock();
        let live = state.vault.live_group_ids();
        state
            .vault
            .visible()
            .into_iter()
            .map(|entry| view(&live, entry, now_secs))
            .collect()
    }

    /// Every group, in display order. The accounts from
    /// [`VaultHandle::accounts`] are already in this order, the ungrouped
    /// ones first.
    pub fn groups(&self) -> Vec<GroupView> {
        let state = self.lock();
        let counts = state.vault.group_counts();
        state
            .vault
            .groups()
            .into_iter()
            .filter_map(|record| {
                let group = record.group.as_ref()?;
                Some(GroupView {
                    id: record.id.to_string(),
                    name: group.name.clone(),
                    sort: sort_out(group.sort),
                    count: counts.get(&record.id).copied().unwrap_or(0) as u32,
                })
            })
            .collect()
    }

    /// Adds an empty group at the end and returns its id. The name is
    /// trimmed; an empty one, or one another group has ignoring case, is
    /// refused with `BadGroupName`.
    pub fn add_group(&self, name: String, now_ms: i64) -> Result<String> {
        let mut state = self.lock();
        Ok(state.vault.add_group(&name, now_ms)?.to_string())
    }

    pub fn rename_group(&self, id: String, name: String, now_ms: i64) -> Result<()> {
        let id = parse_group_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.rename_group(id, &name, now_ms)?)
    }

    /// Deletes a group. Its accounts are kept and listed as ungrouped.
    pub fn delete_group(&self, id: String, now_ms: i64) -> Result<()> {
        let id = parse_group_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.delete_group(id, now_ms)?)
    }

    /// Changes how the accounts inside one group are ordered.
    pub fn set_group_sort(&self, id: String, sort: SortMode, now_ms: i64) -> Result<()> {
        let id = parse_group_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.set_group_sort(id, sort_in(sort), now_ms)?)
    }

    /// Moves an account to the end of a group, or to the ungrouped ones with
    /// `None`.
    pub fn move_to_group(&self, id: String, group_id: Option<String>, now_ms: i64) -> Result<()> {
        let id = parse_id(&id)?;
        let group = parse_group(group_id)?;
        let mut state = self.lock();
        Ok(state.vault.move_to_group(id, group, now_ms)?)
    }

    /// Applies a drag-and-drop order to the groups.
    pub fn reorder_groups(&self, ids: Vec<String>, now_ms: i64) -> Result<()> {
        let ids: Result<Vec<Uuid>> = ids.iter().map(|id| parse_group_id(id)).collect();
        let mut state = self.lock();
        state.vault.reorder_groups(&ids?, now_ms);
        Ok(())
    }

    /// The accounts matching `query`, in display order. An empty query
    /// matches everything, so a cleared search box shows the full list.
    pub fn search(&self, query: String, now_secs: u64) -> Result<Vec<AccountView>> {
        let state = self.lock();
        let live = state.vault.live_group_ids();
        state
            .vault
            .search(&query)
            .into_iter()
            .map(|entry| view(&live, entry, now_secs))
            .collect()
    }

    /// One account's code at `now_secs`.
    pub fn code(&self, id: String, now_secs: u64) -> Result<String> {
        let state = self.lock();
        Ok(state.vault.code_at(parse_id(&id)?, now_secs)?)
    }

    /// The account as an `otpauth://` URI.
    ///
    /// **This contains the secret.** It is what a "show QR code to move this
    /// to another app" screen needs, and it should not be used for anything
    /// else — not logged, not put on the clipboard without asking.
    pub fn account_uri(&self, id: String) -> Result<String> {
        let state = self.lock();
        let entry = state
            .vault
            .get(parse_id(&id)?)
            .ok_or_else(|| MfaError::not_found(&id))?;
        let account = entry
            .account
            .as_ref()
            .ok_or_else(|| MfaError::not_found(&id))?;
        Ok(account.to_uri().to_uri_string())
    }

    /// Adds an account from a scanned or pasted `otpauth://` URI, at the end
    /// of `group_id`, or ungrouped with `None`.
    ///
    /// If the same account is already there, nothing is added or moved and
    /// its id comes back. Check with [`VaultHandle::duplicate_of_uri`] first if
    /// the UI wants to say so.
    pub fn add_uri(&self, uri: String, group_id: Option<String>, now_ms: i64) -> Result<String> {
        let parsed = OtpauthUri::parse(&uri)?;
        let group = parse_group(group_id)?;
        let mut state = self.lock();
        Ok(state.vault.add_to(parsed, group, now_ms)?.to_string())
    }

    /// The id of an account identical to what this URI describes, if any.
    pub fn duplicate_of_uri(&self, uri: String) -> Result<Option<String>> {
        let parsed = OtpauthUri::parse(&uri)?;
        let state = self.lock();
        Ok(state
            .vault
            .find_duplicate(&Account::from(parsed))
            .map(|id| id.to_string()))
    }

    /// Adds a manually typed account, at the end of `group_id`, or ungrouped
    /// with `None`.
    pub fn add_manual(
        &self,
        draft: AccountDraft,
        group_id: Option<String>,
        now_ms: i64,
    ) -> Result<String> {
        let account = account_from(draft)?;
        let group = parse_group(group_id)?;
        let mut state = self.lock();
        Ok(state.vault.add_to(account, group, now_ms)?.to_string())
    }

    /// Changes an account's note, or clears it with `None`.
    pub fn set_note(&self, id: String, note: Option<String>, now_ms: i64) -> Result<()> {
        let id = parse_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.update(id, now_ms, |account| {
            account.note = note.filter(|note| !note.trim().is_empty());
        })?)
    }

    /// Renames an account.
    pub fn rename(
        &self,
        id: String,
        issuer: Option<String>,
        account_name: String,
        now_ms: i64,
    ) -> Result<()> {
        let id = parse_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.update(id, now_ms, |account| {
            account.issuer = issuer.filter(|issuer| !issuer.trim().is_empty());
            account.account = account_name;
        })?)
    }

    /// Changes how an account's codes are generated. The secret stays as it
    /// is; values no code can be generated with are refused and change nothing.
    pub fn set_totp(
        &self,
        id: String,
        algorithm: String,
        digits: u8,
        period: u32,
        now_ms: i64,
    ) -> Result<()> {
        use core::str::FromStr as _;
        use mfa_core::totp::{Algorithm, TotpParams};

        let id = parse_id(&id)?;
        let params = TotpParams::new(Algorithm::from_str(&algorithm)?, digits, period)?;
        let mut state = self.lock();
        Ok(state
            .vault
            .update(id, now_ms, |account| account.totp = params)?)
    }

    /// Deletes an account.
    ///
    /// A tombstone stays behind so that the next sync does not bring it back
    /// from a device that has not caught up yet.
    pub fn delete(&self, id: String, now_ms: i64) -> Result<()> {
        let id = parse_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.delete(id, now_ms)?)
    }

    /// Applies a drag-and-drop order inside one group, or among the
    /// ungrouped accounts with `None`. Accounts of that section left out keep
    /// their position after the ones listed; other sections are untouched.
    pub fn reorder(&self, group_id: Option<String>, ids: Vec<String>, now_ms: i64) -> Result<()> {
        let group = parse_group(group_id)?;
        let ids: Result<Vec<Uuid>> = ids.iter().map(|id| parse_id(id)).collect();
        let mut state = self.lock();
        state.vault.reorder(group, &ids?, now_ms);
        Ok(())
    }

    /// Drops tombstones old enough that no device could still need them.
    pub fn prune_tombstones(&self, now_ms: i64) -> u32 {
        let mut state = self.lock();
        state
            .vault
            .prune_tombstones(now_ms, vault::TOMBSTONE_RETENTION_MS) as u32
    }

    // --- Google Authenticator import ------------------------------------

    /// Imports every account from a set of scanned `otpauth-migration://`
    /// URIs.
    ///
    /// A large export is split over several QR codes; pass all of them. Use
    /// [`crate::migration_progress`] while scanning to know whether any are
    /// still missing — an incomplete set is an error here rather than a
    /// partial import that looks finished.
    pub fn import_migration(&self, uris: Vec<String>, now_ms: i64) -> Result<ImportResult> {
        let mut collector = MigrationCollector::new();
        for uri in &uris {
            collector.add_uri(uri)?;
        }
        let imported = collector.finish()?;

        let mut state = self.lock();
        let before = state.vault.clone();
        for account in imported.accounts {
            state.vault.add(account, now_ms);
        }
        let summary = state.vault.report_against(&before);

        Ok(ImportResult {
            summary: summary.into(),
            skipped: imported
                .skipped
                .into_iter()
                .map(|skipped| SkippedAccountView {
                    display_name: skipped.display_name,
                    reason: skipped.reason.to_string(),
                })
                .collect(),
        })
    }

    // --- passkeys --------------------------------------------------------
    //
    // These are called from two places, and the difference matters. The app
    // itself calls `passkeys` and `delete_passkey` to show and manage the
    // list. `passkeys_for`, `create_passkey` and `sign_passkey` are called by
    // the platform's credential-provider extension, which is a separate
    // process with its own lifetime: it opens the vault, answers one request
    // and exits. Anything that changes the vault there has to be sealed and
    // written before the answer is returned, because the extension may not
    // get another chance.

    /// Every stored passkey, grouped by site.
    pub fn passkeys(&self) -> Vec<PasskeyView> {
        self.lock()
            .vault
            .passkeys()
            .into_iter()
            .filter_map(passkey_view)
            .collect()
    }

    /// How many passkeys there are.
    pub fn passkey_count(&self) -> u32 {
        self.lock().vault.passkey_count() as u32
    }

    /// The passkeys that may be offered for one relying party id.
    ///
    /// Matched on the whole `rp_id`. WebAuthn's registrable-suffix rules are
    /// the platform's to apply — it knows the origin the request came from —
    /// so pass the id the OS gave you and nothing broader.
    pub fn passkeys_for(&self, rp_id: String) -> Vec<PasskeyView> {
        self.lock()
            .vault
            .passkeys_for(&rp_id)
            .into_iter()
            .filter_map(passkey_view)
            .collect()
    }

    /// Mints a passkey for a site and returns the registration response.
    ///
    /// **Seal and write the vault before handing the response back.** The
    /// relying party will store the public key the moment it sees this; if our
    /// copy of the private key was never written, the user has an account they
    /// cannot get into.
    pub fn create_passkey(
        &self,
        request: PasskeyRequest,
        credential_key: Vec<u8>,
        user_verified: bool,
        now_ms: i64,
    ) -> Result<PasskeyRegistration> {
        let credential = DataKey::from_slice(&credential_key)?;
        let passkey = Passkey::create(
            request.rp_id,
            request.rp_name,
            request.user_handle,
            request.user_name,
            request.user_display_name,
            &credential,
            now_ms,
        )?;
        let registration = passkey.registration(&credential, user_verified)?;
        let public_key_cose = passkey.public_key_cose(&credential)?;

        let mut state = self.lock();
        let id = state.vault.add_passkey(passkey, now_ms);

        Ok(PasskeyRegistration {
            id: id.to_string(),
            credential_id: registration.credential_id,
            attestation_object: registration.attestation_object,
            authenticator_data: registration.authenticator_data,
            public_key_cose,
        })
    }

    /// Signs in with the passkey a site asked for.
    ///
    /// Nothing here says whether the caller may ask for that site; make sure of
    /// it first (on Android the OS does not). `user_verified` says whether the
    /// OS actually verified the user for *this* request — biometrics or a
    /// device credential — and must not be hardcoded true, because the relying
    /// party may be relying on it to decide whether a second factor is needed.
    ///
    /// Changes nothing, so there is nothing to seal afterwards. That is a
    /// consequence of the signature counter always being zero.
    pub fn sign_passkey(
        &self,
        credential_id: Vec<u8>,
        credential_key: Vec<u8>,
        client_data_hash: Vec<u8>,
        user_verified: bool,
    ) -> Result<PasskeyAssertion> {
        let hash: [u8; 32] = client_data_hash.as_slice().try_into().map_err(|_| {
            MfaError::bad_request(format!(
                "a client data hash is SHA-256, so 32 bytes, got {}",
                client_data_hash.len()
            ))
        })?;
        let credential = DataKey::from_slice(&credential_key)?;

        let state = self.lock();
        let assertion =
            state
                .vault
                .assert_passkey(&credential, &credential_id, &hash, user_verified)?;

        Ok(PasskeyAssertion {
            credential_id: assertion.credential_id,
            authenticator_data: assertion.authenticator_data,
            signature: assertion.signature,
            user_handle: assertion.user_handle,
        })
    }

    /// Forgets a passkey.
    ///
    /// Irreversible: the site keeps its public key, and without ours there is
    /// no way to sign in with that credential again. Say so in the UI.
    pub fn delete_passkey(&self, id: String, now_ms: i64) -> Result<()> {
        let id = parse_id(&id)?;
        let mut state = self.lock();
        Ok(state.vault.delete_passkey(id, now_ms)?)
    }

    /// Re-seals every passkey under a sync set's credential key.
    ///
    /// Call this when joining a sync set on a device that already has
    /// passkeys, with the key this device was using and the one from
    /// `mfa-sync.key`. Without it the local passkeys become unreadable the
    /// moment the new key is stored — they are sealed with a key nothing has
    /// any more.
    ///
    /// Returns how many were re-sealed, which is worth showing: it is the
    /// number of logins that just became usable on the other devices too.
    /// **Seal and write the vault afterwards**, or the re-sealing is lost and
    /// the next launch cannot open them.
    ///
    /// All or nothing. A failure here means the `from` key is wrong, and the
    /// vault is left exactly as it was rather than half-converted.
    pub fn adopt_credential_key(&self, from: Vec<u8>, to: Vec<u8>) -> Result<u32> {
        let from = DataKey::from_slice(&from)?;
        let to = DataKey::from_slice(&to)?;
        let mut state = self.lock();
        Ok(state.vault.adopt_credential_key(&from, &to)? as u32)
    }

    // --- backup ----------------------------------------------------------

    /// Encrypts the vault for export, with the user's password.
    ///
    /// This is the same password as the sync password: there is only one.
    pub fn export_backup(&self, password: String) -> Result<Vec<u8>> {
        let vault = self.lock().vault.clone();
        Ok(backup::export(&vault, &password, &KdfParams::default())?)
    }

    /// Imports a backup, merging rather than replacing. The settings in it are
    /// taken only into a vault that is still empty.
    ///
    /// The vault is untouched unless the whole file decrypted and parsed, so a
    /// wrong password cannot leave a half-restored vault.
    pub fn import_backup(&self, file: Vec<u8>, password: String) -> Result<MergeSummary> {
        let imported = backup::import(&file, &password)?;
        Ok(self.lock().vault.merge_backup(imported).into())
    }

    // --- settings --------------------------------------------------------

    pub fn lock_config(&self) -> LockConfig {
        let lock = &self.lock().vault.settings.lock;
        LockConfig {
            biometric_enabled: lock.biometric_enabled,
            background_timeout_secs: lock.background_timeout_secs,
        }
    }

    pub fn set_lock_config(&self, config: LockConfig, now_ms: i64) {
        let mut state = self.lock();
        let mut settings = state.vault.settings.clone();
        settings.lock.biometric_enabled = config.biometric_enabled;
        settings.lock.background_timeout_secs = config.background_timeout_secs;
        state.vault.set_settings(settings, now_ms);
    }

    pub fn preferences(&self) -> Preferences {
        let settings = &self.lock().vault.settings;
        Preferences {
            clipboard_clear_secs: settings.clipboard_clear_secs,
            sort: sort_out(settings.sort),
            group_sort: match settings.group_sort {
                vault::GroupSortMode::Manual => GroupSortMode::Manual,
                vault::GroupSortMode::NameAsc => GroupSortMode::NameAsc,
            },
        }
    }

    pub fn set_preferences(&self, preferences: Preferences, now_ms: i64) {
        let mut state = self.lock();
        let mut settings = state.vault.settings.clone();
        settings.clipboard_clear_secs = preferences.clipboard_clear_secs;
        settings.sort = sort_in(preferences.sort);
        settings.group_sort = match preferences.group_sort {
            GroupSortMode::Manual => vault::GroupSortMode::Manual,
            GroupSortMode::NameAsc => vault::GroupSortMode::NameAsc,
        };
        state.vault.set_settings(settings, now_ms);
    }

    // --- sync ------------------------------------------------------------

    /// The configured sync targets. Any number can be enabled at once.
    pub fn sync_targets(&self) -> Vec<SyncTargetView> {
        self.lock()
            .vault
            .settings
            .sync
            .iter()
            .map(target_view)
            .collect()
    }

    /// Adds a target, or updates it if `target.id` names one. Returns its id.
    ///
    /// Leave `id` empty to add. Credentials are not part of this: keep the
    /// token or password in the platform's secure store, because settings
    /// travel to the other devices and credentials must not.
    pub fn upsert_sync_target(&self, target: SyncTargetView, now_ms: i64) -> Result<String> {
        let id = if target.id.trim().is_empty() {
            Uuid::new_v4()
        } else {
            parse_id(&target.id)?
        };

        let updated = vault::SyncTarget {
            id,
            kind: match target.kind {
                SyncKind::Folder => vault::SyncTargetKind::Folder,
                SyncKind::GitHub => vault::SyncTargetKind::GitHub,
                SyncKind::GitLab => vault::SyncTargetKind::GitLab,
                SyncKind::Server => vault::SyncTargetKind::Server,
            },
            label: target.label,
            location: target.location,
            enabled: target.enabled,
        };

        let mut state = self.lock();
        let mut settings = state.vault.settings.clone();
        match settings.sync.iter_mut().find(|existing| existing.id == id) {
            Some(existing) => *existing = updated,
            None => settings.sync.push(updated),
        }
        state.vault.set_settings(settings, now_ms);
        Ok(id.to_string())
    }

    pub fn remove_sync_target(&self, id: String, now_ms: i64) -> Result<()> {
        let id = parse_id(&id)?;
        let mut state = self.lock();
        let mut settings = state.vault.settings.clone();
        settings.sync.retain(|target| target.id != id);
        state.vault.set_settings(settings, now_ms);
        Ok(())
    }

    /// One sync round against every target the platform fetched.
    ///
    /// The platform does the network calls and passes the bytes in. Write each
    /// returned upload back **guarded by the revision it was read at**; if a
    /// write is refused because the revision moved, fetch again and call this
    /// again. Nothing is returned for a target whose file could not be opened:
    /// it may belong to another sync set.
    ///
    /// Call [`VaultHandle::seal`] afterwards and store the result locally.
    pub fn sync(&self, remotes: Vec<RemoteFile>, sync_key: Vec<u8>) -> Result<SyncRound> {
        let key = data_key_from(&sync_key)?;
        let targets: Result<Vec<(Uuid, Option<Vec<u8>>)>> = remotes
            .into_iter()
            .map(|remote| Ok((parse_id(&remote.target)?, remote.bytes)))
            .collect();
        let targets = targets?;

        let states: Vec<RemoteState<'_>> = targets
            .iter()
            .map(|(target, bytes)| RemoteState {
                target: *target,
                bytes: bytes.as_deref(),
            })
            .collect();

        let mut state = self.lock();
        let outcome = sync::reconcile_all(&state.vault, &states, &key)?;
        state.vault = outcome.merged;

        Ok(SyncRound {
            summary: outcome.report.into(),
            uploads: outcome
                .uploads
                .into_iter()
                .map(|upload| UploadRequest {
                    target: upload.target.to_string(),
                    bytes: upload.bytes,
                })
                .collect(),
            failures: outcome
                .failures
                .into_iter()
                .map(|(target, error)| SyncFailure {
                    target: target.to_string(),
                    message: error.to_string(),
                })
                .collect(),
        })
    }
}

impl VaultHandle {
    fn with(vault: Vault, data_key: Vec<u8>) -> Result<Self> {
        Ok(Self {
            state: Mutex::new(State {
                vault,
                key: data_key_from(&data_key)?,
            }),
        })
    }

    /// The lock is only ever held inside one method, so it cannot deadlock;
    /// a poisoned lock means a method panicked, which is a bug either way.
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn data_key_from(bytes: &[u8]) -> Result<DataKey> {
    DataKey::from_slice(bytes).map_err(|_| {
        MfaError::of(
            ErrorKind::BadAccount,
            format!("a key must be 32 bytes, got {}", bytes.len()),
        )
    })
}

fn parse_id(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id).map_err(|_| MfaError::not_found(id))
}

fn parse_group_id(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id)
        .map_err(|_| MfaError::of(ErrorKind::NotFound, format!("no group with id {id}")))
}

fn parse_group(id: Option<String>) -> Result<Option<Uuid>> {
    id.map(|id| parse_group_id(&id)).transpose()
}

fn sort_in(sort: SortMode) -> vault::SortMode {
    match sort {
        SortMode::Manual => vault::SortMode::Manual,
        SortMode::IssuerAsc => vault::SortMode::IssuerAsc,
    }
}

fn sort_out(sort: vault::SortMode) -> SortMode {
    match sort {
        vault::SortMode::Manual => SortMode::Manual,
        vault::SortMode::IssuerAsc => SortMode::IssuerAsc,
    }
}

fn account_from(draft: AccountDraft) -> Result<Account> {
    use core::str::FromStr as _;
    use mfa_core::totp::{Algorithm, TotpParams};
    use mfa_core::Secret;

    Ok(Account {
        issuer: draft.issuer.filter(|issuer| !issuer.trim().is_empty()),
        account: draft.account,
        secret: Secret::from_base32(&draft.secret)?,
        totp: TotpParams::new(
            Algorithm::from_str(&draft.algorithm)?,
            draft.digits,
            draft.period,
        )?,
        note: None,
    })
}

fn view(live_groups: &BTreeSet<Uuid>, entry: &Entry, now_secs: u64) -> Result<AccountView> {
    let account = entry
        .account
        .as_ref()
        .ok_or_else(|| MfaError::of(ErrorKind::NotFound, "a deleted account has no code"))?;

    Ok(AccountView {
        id: entry.id.to_string(),
        issuer: account.issuer.clone(),
        account: account.account.clone(),
        display_name: account.display_name(),
        code: account.code_at(now_secs)?,
        remaining_secs: account.totp.remaining_secs_at(now_secs),
        period: account.totp.period,
        digits: account.totp.digits,
        algorithm: account.totp.algorithm.as_str().to_owned(),
        note: account.note.clone(),
        group_id: entry
            .group
            .filter(|id| live_groups.contains(id))
            .map(|id| id.to_string()),
    })
}

/// A live passkey record as the UI sees it, without the private key.
///
/// `None` for a tombstone, which `Vault::passkeys` does not return anyway;
/// the filter is here so that a future caller passing the raw list cannot
/// turn one into a row full of empty strings.
fn passkey_view(record: &PasskeyRecord) -> Option<PasskeyView> {
    let passkey = record.passkey.as_ref()?;
    Some(PasskeyView {
        id: record.id.to_string(),
        rp_id: passkey.rp_id.clone(),
        rp_name: passkey.rp_name.clone(),
        user_name: passkey.user_name.clone(),
        user_display_name: passkey.user_display_name.clone(),
        display_name: passkey.display_name(),
        credential_id: passkey.credential_id.clone(),
        user_handle: passkey.user_handle.clone(),
        created_at_ms: passkey.created_at,
    })
}

fn target_view(target: &vault::SyncTarget) -> SyncTargetView {
    SyncTargetView {
        id: target.id.to_string(),
        kind: match target.kind {
            vault::SyncTargetKind::Folder => SyncKind::Folder,
            vault::SyncTargetKind::GitHub => SyncKind::GitHub,
            vault::SyncTargetKind::GitLab => SyncKind::GitLab,
            vault::SyncTargetKind::Server => SyncKind::Server,
        },
        label: target.label.clone(),
        location: target.location.clone(),
        enabled: target.enabled,
    }
}
