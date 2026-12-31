//! The account document: what is stored, and how two copies of it merge.
//!
//! Every entry carries a UUID, a modification time and a tombstone flag from
//! v1, so adding file-based sync later (spec §3) needs no format change. The
//! merge rule is deterministic and commutative — `merge(a, b)` and
//! `merge(b, a)` produce the same document — which is what makes two devices
//! writing the same file converge instead of ping-ponging.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::container::{self, Kind};
use crate::crypto::DataKey;
use crate::error::{Error, Result};
use crate::passkey::{Assertion, CredentialKey, Passkey};
use crate::secret::Secret;
use crate::totp::TotpParams;
use crate::uri::OtpauthUri;

/// Milliseconds since the Unix epoch. Time is always passed in, never read.
pub type Millis = i64;

/// The document format version this build writes.
///
/// 2 added groups. A build that reads only 1 would drop them on its next
/// write, so it has to refuse the file instead.
pub const VAULT_FORMAT: u32 = 2;

/// How long a tombstone is kept. It has to outlive the longest plausible gap
/// between a device's syncs, or deleting on one device and syncing months
/// later on another would resurrect the account.
pub const TOMBSTONE_RETENTION_MS: Millis = 180 * 24 * 60 * 60 * 1000;

/// Default seconds in the background before the app locks again (spec §4).
pub const DEFAULT_BACKGROUND_TIMEOUT_SECS: u32 = 30;
/// Default seconds before a copied code is cleared from the clipboard.
pub const DEFAULT_CLIPBOARD_CLEAR_SECS: u32 = 30;

/// One account's data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    pub account: String,
    pub secret: Secret,
    pub totp: TotpParams,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Account {
    /// What the list shows: `Issuer (account)`, or whichever one exists.
    pub fn display_name(&self) -> String {
        match (&self.issuer, self.account.is_empty()) {
            (Some(issuer), false) => format!("{issuer} ({})", self.account),
            (Some(issuer), true) => issuer.clone(),
            (None, _) => self.account.clone(),
        }
    }

    /// The text a search query is matched against.
    fn haystack(&self) -> String {
        let mut text = self.issuer.clone().unwrap_or_default();
        text.push('\u{1}');
        text.push_str(&self.account);
        if let Some(note) = &self.note {
            text.push('\u{1}');
            text.push_str(note);
        }
        text.to_lowercase()
    }

    /// The code for the step containing `now`.
    pub fn code_at(&self, now_secs: u64) -> Result<String> {
        self.totp.code_at(&self.secret, now_secs)
    }

    /// Re-exports the account as an `otpauth://` URI.
    pub fn to_uri(&self) -> OtpauthUri {
        OtpauthUri {
            issuer: self.issuer.clone(),
            account: self.account.clone(),
            secret: self.secret.clone(),
            params: self.totp,
        }
    }
}

impl From<OtpauthUri> for Account {
    fn from(uri: OtpauthUri) -> Self {
        Self {
            issuer: uri.issuer,
            account: uri.account,
            secret: uri.secret,
            totp: uri.params,
            note: None,
        }
    }
}

/// One record in the vault: either an account or the tombstone that replaced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Uuid,
    /// Last modification, used by [`Vault::merge`].
    pub updated_at: Millis,
    /// Position in the manually sorted list.
    #[serde(default)]
    pub order: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// `None` exactly when `deleted` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// The group it is listed under. An id that names no live group lists the
    /// account as ungrouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Uuid>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// What the merge rule needs of a row, whatever the row holds.
///
/// Accounts and passkeys are different enough in every other way — one is
/// ordered by hand and deduplicated, the other is neither — but they converge
/// by exactly the same rule, and writing that rule twice is how two copies of
/// it end up disagreeing. The bug fixed in `Vault::dedupe` was one subtle
/// reading of this rule going wrong in one place; there is no appetite for a
/// second place it could go wrong in.
trait Row: Serialize {
    fn id(&self) -> Uuid;
    fn updated_at(&self) -> Millis;
    fn deleted(&self) -> bool;
}

impl Row for Entry {
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated_at(&self) -> Millis {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
}

/// Decides which of two versions of the same row survives a merge.
///
/// Later modification wins. On an exact tie a tombstone beats a live row — a
/// delete that raced with an edit should not come back — and two live versions
/// are broken by comparing their serialised form, so that the outcome does not
/// depend on which side was called the local one.
fn supersedes<T: Row>(incoming: &T, mine: &T) -> bool {
    match incoming.updated_at().cmp(&mine.updated_at()) {
        core::cmp::Ordering::Greater => true,
        core::cmp::Ordering::Less => false,
        core::cmp::Ordering::Equal => match (incoming.deleted(), mine.deleted()) {
            (true, false) => true,
            (false, true) => false,
            _ => fingerprint(incoming) < fingerprint(mine),
        },
    }
}

/// Takes in another copy's rows, keeping whichever version supersedes.
///
/// A row we have never seen is kept even when it is a tombstone: drop it and
/// a third device still holding the live version would re-add it next round.
fn absorb_rows<T: Row>(mine: &mut Vec<T>, theirs: Vec<T>) {
    let mut index: BTreeMap<Uuid, usize> = mine
        .iter()
        .enumerate()
        .map(|(position, row)| (row.id(), position))
        .collect();

    for incoming in theirs {
        match index.get(&incoming.id()).copied() {
            None => {
                index.insert(incoming.id(), mine.len());
                mine.push(incoming);
            }
            Some(position) => {
                if supersedes(&incoming, &mine[position]) {
                    mine[position] = incoming;
                }
            }
        }
    }

    mine.sort_by_key(|row| row.id());
}

/// One passkey in the vault, or the tombstone that replaced it.
///
/// No `order` field: passkeys are never dragged into a position. The platform
/// asks for them by relying party id, and a human reading the list wants them
/// grouped by site, so display order is derived (see [`Vault::passkeys`])
/// rather than stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasskeyRecord {
    pub id: Uuid,
    /// Last modification, used by [`Vault::merge`].
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// `None` exactly when `deleted` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passkey: Option<Passkey>,
}

impl Row for PasskeyRecord {
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated_at(&self) -> Millis {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
}

/// A named section of the account list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    /// Position among the groups when they are in manual order.
    #[serde(default)]
    pub order: i64,
    /// How the accounts inside this group are ordered.
    #[serde(default)]
    pub sort: SortMode,
}

/// One group in the vault, or the tombstone that replaced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupRecord {
    pub id: Uuid,
    /// Last modification, used by [`Vault::merge`].
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    /// `None` exactly when `deleted` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Group>,
}

impl Row for GroupRecord {
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated_at(&self) -> Millis {
        self.updated_at
    }
    fn deleted(&self) -> bool {
        self.deleted
    }
}

/// How the groups themselves are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupSortMode {
    /// The user's drag order.
    #[default]
    Manual,
    /// Alphabetical by name.
    NameAsc,
}

/// A stable fingerprint of a value's canonical JSON.
///
/// Used wherever two records have to be compared or grouped deterministically.
/// Hashing rather than keeping the JSON means no extra plaintext copy of a
/// secret lingers in memory for the life of a merge.
fn fingerprint<T: serde::Serialize>(value: &T) -> [u8; 32] {
    let mut json = serde_json::to_string(value).unwrap_or_default();
    let digest = Sha256::digest(json.as_bytes());
    json.zeroize();
    digest.into()
}

/// How the list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    /// The user's drag order.
    #[default]
    Manual,
    /// Alphabetical by issuer, then account.
    IssuerAsc,
}

/// App-lock settings (spec §4).
///
/// There is no PIN here. The app lock is the platform's own — Face ID or
/// Touch ID falling back to the device passcode, BiometricPrompt falling back
/// to the device credential, Windows Hello falling back to the account
/// password — and each of those fallbacks is stronger than four digits we
/// would check inside our own process. A PIN of ours also could not have been
/// the unlock fallback even if we wanted it to be: its verifier would live in
/// the vault that the unlock is there to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockSettings {
    pub biometric_enabled: bool,
    /// Seconds in the background before the app requires unlocking again.
    pub background_timeout_secs: u32,
}

impl Default for LockSettings {
    fn default() -> Self {
        Self {
            biometric_enabled: true,
            background_timeout_secs: DEFAULT_BACKGROUND_TIMEOUT_SECS,
        }
    }
}

/// Where a copy of the vault is synced to.
///
/// Several can be enabled at once: the local vault is the hub, and each
/// target is reconciled against it independently. That works because the
/// merge rule is commutative and idempotent, so the order the targets are
/// synced in does not change where they all end up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTargetKind {
    /// A folder the OS already syncs: iCloud Drive, Google Drive, OneDrive.
    Folder,
    /// A file in a GitHub repository, over the API.
    GitHub,
    /// A file in a GitLab repository, over the API.
    GitLab,
    /// A self-hosted sync server, which stores ciphertext and nothing else.
    Server,
}

/// One configured sync target.
///
/// These travel with the vault, so adding a target on one device offers it on
/// the others. Credentials never travel: the token or password for a target
/// stays in each device's own secure store, and a device without them simply
/// cannot sync that target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncTarget {
    pub id: Uuid,
    pub kind: SyncTargetKind,
    /// What the user called it, e.g. "iCloud Drive" or "work GitHub".
    pub label: String,
    /// Where it is: a folder path, `owner/repo/branch`, or a base URL.
    pub location: String,
    /// The per-target switch. A disabled target is neither read nor written.
    pub enabled: bool,
}

/// Settings travel with the vault so they survive a restore, and merge as one
/// unit by their own modification time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub updated_at: Millis,
    #[serde(default)]
    pub lock: LockSettings,
    pub clipboard_clear_secs: u32,
    /// How the ungrouped accounts are ordered. Each group has its own.
    #[serde(default)]
    pub sort: SortMode,
    #[serde(default)]
    pub group_sort: GroupSortMode,
    /// Configured sync targets, any number of which may be enabled.
    #[serde(default)]
    pub sync: Vec<SyncTarget>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            updated_at: 0,
            lock: LockSettings::default(),
            clipboard_clear_secs: DEFAULT_CLIPBOARD_CLEAR_SECS,
            sort: SortMode::default(),
            group_sort: GroupSortMode::default(),
            sync: Vec::new(),
        }
    }
}

/// What a merge did, for the UI to report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub added: usize,
    pub updated: usize,
    pub deleted: usize,
    pub unchanged: usize,
    /// Entries collapsed by [`Vault::dedupe`] because another entry described
    /// exactly the same account.
    pub deduped: usize,
    /// Passkey records the merge added, changed or tombstoned.
    ///
    /// One number rather than three: the counters above are read out to the
    /// user as "2 added, 1 updated", and folding a passkey into those would
    /// make the sentence about accounts untrue. Nobody has yet needed to know
    /// which of the three it was.
    pub passkeys_changed: usize,
    pub settings_updated: bool,
    /// Whether the document ended up different from how it started.
    ///
    /// This is not implied by the counters: a duplicate arriving from another
    /// device is reported in `deduped` but leaves the document as it was.
    pub changed: bool,
}

impl MergeReport {
    /// Whether the merge left the document exactly as it was.
    pub fn is_empty(&self) -> bool {
        !self.changed
    }
}

/// The whole document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    pub format: u32,
    #[serde(default)]
    pub settings: Settings,
    /// Accounts and tombstones, kept sorted by id.
    ///
    /// One canonical order means a vault that has been through a save, a
    /// backup or a merge compares equal to the one it came from, and that two
    /// devices holding the same accounts write byte-identical files. Display
    /// order is a separate thing: see [`Vault::visible`].
    pub entries: Vec<Entry>,
    /// Passkeys and their tombstones, kept sorted by id.
    ///
    /// `default` so that a vault file written before passkeys existed still
    /// opens. That is not a compatibility shim for outside users — there are
    /// none — but for the owner's own vault surviving an app update, which is
    /// the one upgrade path that has to work.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passkeys: Vec<PasskeyRecord>,
    /// Groups and their tombstones, kept sorted by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GroupRecord>,
}

impl Default for Vault {
    fn default() -> Self {
        Self {
            format: VAULT_FORMAT,
            settings: Settings::default(),
            entries: Vec::new(),
            passkeys: Vec::new(),
            groups: Vec::new(),
        }
    }
}

impl Vault {
    pub fn new() -> Self {
        Self::default()
    }

    // --- reading ---------------------------------------------------------

    /// Live entries in display order: the ungrouped ones first, then each
    /// group's in the order of [`Vault::groups`], each section sorted by its
    /// own [`SortMode`].
    pub fn visible(&self) -> Vec<&Entry> {
        let sections: BTreeMap<Uuid, (usize, SortMode)> = self
            .groups()
            .into_iter()
            .enumerate()
            .filter_map(|(position, record)| {
                let group = record.group.as_ref()?;
                Some((record.id, (position + 1, group.sort)))
            })
            .collect();

        let mut entries: Vec<&Entry> = self.entries.iter().filter(|entry| !entry.deleted).collect();
        entries.sort_by_cached_key(|entry| {
            let (section, sort) = entry
                .group
                .and_then(|id| sections.get(&id).copied())
                .unwrap_or((0, self.settings.sort));
            let order = match sort {
                SortMode::Manual => entry.order,
                SortMode::IssuerAsc => 0,
            };
            (section, order, sort_key(entry))
        });
        entries
    }

    /// The live group an entry is listed under, or `None` for ungrouped.
    pub fn group_of(&self, entry: &Entry) -> Option<Uuid> {
        entry.group.filter(|id| self.group(*id).is_some())
    }

    /// The ids of the live groups, for looking up many entries' groups at
    /// once without a scan per entry.
    pub fn live_group_ids(&self) -> BTreeSet<Uuid> {
        self.groups
            .iter()
            .filter(|record| !record.deleted)
            .map(|record| record.id)
            .collect()
    }

    /// How many live accounts each live group holds. Empty groups are absent.
    pub fn group_counts(&self) -> BTreeMap<Uuid, usize> {
        let live = self.live_group_ids();
        let mut counts = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| !entry.deleted) {
            if let Some(group) = entry.group.filter(|id| live.contains(id)) {
                *counts.entry(group).or_insert(0) += 1;
            }
        }
        counts
    }

    /// Live groups in display order.
    pub fn groups(&self) -> Vec<&GroupRecord> {
        let mut records: Vec<&GroupRecord> = self
            .groups
            .iter()
            .filter(|record| !record.deleted)
            .collect();
        let by_hand = self.settings.group_sort == GroupSortMode::Manual;
        records.sort_by_cached_key(|record| {
            let group = record.group.as_ref();
            let order = if by_hand {
                group.map_or(0, |group| group.order)
            } else {
                0
            };
            let name = group
                .map(|group| group.name.to_lowercase())
                .unwrap_or_default();
            (order, name, record.id)
        });
        records
    }

    /// One live group.
    pub fn group(&self, id: Uuid) -> Option<&Group> {
        self.groups
            .iter()
            .find(|record| record.id == id && !record.deleted)
            .and_then(|record| record.group.as_ref())
    }

    /// Live entries matching `query`, case-insensitively, in display order.
    ///
    /// An empty or whitespace query matches everything, so a search box that
    /// has been cleared shows the full list.
    pub fn search(&self, query: &str) -> Vec<&Entry> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.visible();
        }
        self.visible()
            .into_iter()
            .filter(|entry| {
                entry
                    .account
                    .as_ref()
                    .is_some_and(|account| account.haystack().contains(&needle))
            })
            .collect()
    }

    /// The id of a live entry describing exactly the same account, if any.
    ///
    /// Every field has to match, the note included: two entries that differ
    /// at all are two accounts as far as this is concerned.
    pub fn find_duplicate(&self, account: &Account) -> Option<Uuid> {
        self.entries
            .iter()
            .find(|entry| entry.account.as_ref() == Some(account))
            .map(|entry| entry.id)
    }

    pub fn get(&self, id: Uuid) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.id == id && !entry.deleted)
    }

    /// Number of live accounts.
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.deleted).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The code for one account at `now_secs`.
    pub fn code_at(&self, id: Uuid, now_secs: u64) -> Result<String> {
        self.get(id)
            .and_then(|entry| entry.account.as_ref())
            .ok_or(Error::NoSuchAccount)?
            .code_at(now_secs)
    }

    // --- reading passkeys ------------------------------------------------

    /// Live passkeys grouped by site, for a list a human reads.
    pub fn passkeys(&self) -> Vec<&PasskeyRecord> {
        let mut records: Vec<&PasskeyRecord> = self
            .passkeys
            .iter()
            .filter(|record| !record.deleted)
            .collect();
        records.sort_by_key(|record| {
            let passkey = record.passkey.as_ref();
            (
                passkey
                    .map(|key| key.rp_id.to_lowercase())
                    .unwrap_or_default(),
                passkey
                    .map(|key| key.user_name.to_lowercase())
                    .unwrap_or_default(),
                record.id,
            )
        });
        records
    }

    /// The passkeys a relying party may be offered.
    ///
    /// Matched on the whole `rp_id` and nothing else. WebAuthn's registrable
    /// suffix rules — whether `login.example.com` may use a credential scoped
    /// to `example.com` — are the platform's to apply: it knows the origin the
    /// request actually came from, and we do not. Being stricter here than the
    /// platform is safe; being looser would offer a credential to a site it
    /// was not minted for.
    pub fn passkeys_for(&self, rp_id: &str) -> Vec<&PasskeyRecord> {
        self.passkeys()
            .into_iter()
            .filter(|record| {
                record
                    .passkey
                    .as_ref()
                    .is_some_and(|passkey| passkey.rp_id == rp_id)
            })
            .collect()
    }

    /// The live passkey with this credential id, which is how the platform
    /// identifies the one a site asked to sign with.
    pub fn passkey_by_credential(&self, credential_id: &[u8]) -> Option<&Passkey> {
        self.passkeys
            .iter()
            .filter(|record| !record.deleted)
            .filter_map(|record| record.passkey.as_ref())
            .find(|passkey| passkey.credential_id == credential_id)
    }

    /// Number of live passkeys.
    pub fn passkey_count(&self) -> usize {
        self.passkeys
            .iter()
            .filter(|record| !record.deleted)
            .count()
    }

    // --- writing ---------------------------------------------------------

    /// Adds an account and returns its id.
    ///
    /// If a live entry already describes exactly the same account — every
    /// field equal — nothing is added and that entry's id comes back:
    /// scanning the same QR code twice should not produce two rows. Use
    /// [`Vault::find_duplicate`] first when the UI wants to say so.
    pub fn add(&mut self, account: impl Into<Account>, now: Millis) -> Uuid {
        let account = account.into();
        if let Some(existing) = self.find_duplicate(&account) {
            return existing;
        }

        let id = Uuid::new_v4();
        self.entries.push(Entry {
            id,
            updated_at: now,
            order: self.next_entry_order(),
            deleted: false,
            account: Some(account),
            group: None,
        });
        self.normalize();
        id
    }

    /// [`Vault::add`], listed at the end of `group`.
    ///
    /// An account that is already there stays where it is: the duplicate's id
    /// comes back and nothing moves.
    pub fn add_to(
        &mut self,
        account: impl Into<Account>,
        group: Option<Uuid>,
        now: Millis,
    ) -> Result<Uuid> {
        self.require_group(group)?;
        let account = account.into();
        if let Some(existing) = self.find_duplicate(&account) {
            return Ok(existing);
        }
        let id = self.add(account, now);
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.group = group;
        }
        Ok(id)
    }

    /// Moves an account to the end of another group, or out of every group
    /// with `None`.
    pub fn move_to_group(&mut self, id: Uuid, group: Option<Uuid>, now: Millis) -> Result<()> {
        self.require_group(group)?;
        let entry = self.get(id).ok_or(Error::NoSuchAccount)?;
        if self.group_of(entry) == group {
            return Ok(());
        }
        let order = self.next_entry_order();
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && !entry.deleted)
            .ok_or(Error::NoSuchAccount)?;
        entry.group = group;
        entry.order = order;
        entry.updated_at = now;
        Ok(())
    }

    fn next_entry_order(&self) -> i64 {
        self.entries
            .iter()
            .map(|entry| entry.order)
            .max()
            .map_or(0, |max| max + 1)
    }

    fn require_group(&self, group: Option<Uuid>) -> Result<()> {
        match group {
            Some(id) if self.group(id).is_none() => Err(Error::NoSuchGroup),
            _ => Ok(()),
        }
    }

    /// Edits an account in place, stamping it as modified.
    pub fn update<F>(&mut self, id: Uuid, now: Millis, edit: F) -> Result<()>
    where
        F: FnOnce(&mut Account),
    {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && !entry.deleted)
            .ok_or(Error::NoSuchAccount)?;
        edit(entry.account.as_mut().ok_or(Error::NoSuchAccount)?);
        entry.updated_at = now;
        Ok(())
    }

    /// Replaces an account with a tombstone, dropping (and so wiping) the
    /// secret. The tombstone has to stay: without it, the next sync with a
    /// device that still has the account would bring it back.
    pub fn delete(&mut self, id: Uuid, now: Millis) -> Result<()> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && !entry.deleted)
            .ok_or(Error::NoSuchAccount)?;
        entry.account = None;
        entry.deleted = true;
        entry.updated_at = now;
        Ok(())
    }

    /// Applies a drag-and-drop order inside one group, or among the ungrouped
    /// accounts with `None`. Accounts of that section that are not listed keep
    /// their position after the ones that are; other sections are untouched.
    pub fn reorder(&mut self, group: Option<Uuid>, ordered_ids: &[Uuid], now: Millis) {
        let positions: BTreeMap<Uuid, i64> = ordered_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index as i64))
            .collect();
        let tail = ordered_ids.len() as i64;
        let live = self.live_group_ids();
        let in_section: BTreeSet<Uuid> = self
            .entries
            .iter()
            .filter(|entry| !entry.deleted && entry.group.filter(|id| live.contains(id)) == group)
            .map(|entry| entry.id)
            .collect();

        for entry in &mut self.entries {
            if !in_section.contains(&entry.id) {
                continue;
            }
            let order = positions
                .get(&entry.id)
                .copied()
                .unwrap_or(tail + entry.order);
            if entry.order != order {
                entry.order = order;
                entry.updated_at = now;
            }
        }
    }

    // --- writing groups --------------------------------------------------

    /// Adds an empty group at the end and returns its id.
    pub fn add_group(&mut self, name: &str, now: Millis) -> Result<Uuid> {
        let name = self.checked_group_name(name, None)?;
        let id = Uuid::new_v4();
        let order = self
            .groups
            .iter()
            .filter_map(|record| record.group.as_ref())
            .map(|group| group.order)
            .max()
            .map_or(0, |max| max + 1);
        self.groups.push(GroupRecord {
            id,
            updated_at: now,
            deleted: false,
            group: Some(Group {
                name,
                order,
                sort: SortMode::Manual,
            }),
        });
        self.normalize();
        Ok(id)
    }

    pub fn rename_group(&mut self, id: Uuid, name: &str, now: Millis) -> Result<()> {
        let name = self.checked_group_name(name, Some(id))?;
        self.edit_group(id, now, |group| group.name = name)
    }

    /// Changes how the accounts inside one group are ordered.
    pub fn set_group_sort(&mut self, id: Uuid, sort: SortMode, now: Millis) -> Result<()> {
        self.edit_group(id, now, |group| group.sort = sort)
    }

    /// Replaces a group with a tombstone. Its accounts are kept, untouched,
    /// and listed with the ungrouped ones.
    pub fn delete_group(&mut self, id: Uuid, now: Millis) -> Result<()> {
        let record = self
            .groups
            .iter_mut()
            .find(|record| record.id == id && !record.deleted)
            .ok_or(Error::NoSuchGroup)?;
        record.group = None;
        record.deleted = true;
        record.updated_at = now;
        Ok(())
    }

    /// Applies a drag-and-drop order to the groups. Groups not listed keep
    /// their position after the ones that are.
    pub fn reorder_groups(&mut self, ordered_ids: &[Uuid], now: Millis) {
        let positions: BTreeMap<Uuid, i64> = ordered_ids
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index as i64))
            .collect();
        let tail = ordered_ids.len() as i64;

        for record in &mut self.groups {
            let Some(group) = record.group.as_mut() else {
                continue;
            };
            let order = positions
                .get(&record.id)
                .copied()
                .unwrap_or(tail + group.order);
            if group.order != order {
                group.order = order;
                record.updated_at = now;
            }
        }
    }

    fn edit_group<F>(&mut self, id: Uuid, now: Millis, edit: F) -> Result<()>
    where
        F: FnOnce(&mut Group),
    {
        let record = self
            .groups
            .iter_mut()
            .find(|record| record.id == id && !record.deleted)
            .ok_or(Error::NoSuchGroup)?;
        edit(record.group.as_mut().ok_or(Error::NoSuchGroup)?);
        record.updated_at = now;
        Ok(())
    }

    /// The trimmed name, if it is not empty and no other live group already
    /// has it, ignoring case.
    fn checked_group_name(&self, name: &str, renaming: Option<Uuid>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyGroupName);
        }
        let lower = name.to_lowercase();
        let taken = self.groups.iter().any(|record| {
            Some(record.id) != renaming
                && record
                    .group
                    .as_ref()
                    .is_some_and(|group| group.name.to_lowercase() == lower)
        });
        if taken {
            return Err(Error::DuplicateGroupName);
        }
        Ok(name.to_owned())
    }

    // --- writing passkeys ------------------------------------------------

    /// Stores a freshly minted passkey and returns its record id.
    ///
    /// No duplicate check, unlike [`Vault::add`]. Two passkeys for the same
    /// account on the same site are two distinct credentials as far as the
    /// relying party is concerned — it stored both credential ids and may ask
    /// for either — so collapsing them would destroy a working login.
    pub fn add_passkey(&mut self, passkey: Passkey, now: Millis) -> Uuid {
        let id = Uuid::new_v4();
        self.passkeys.push(PasskeyRecord {
            id,
            updated_at: now,
            deleted: false,
            passkey: Some(passkey),
        });
        self.normalize();
        id
    }

    /// Replaces a passkey with a tombstone, dropping the private key.
    ///
    /// The site keeps its copy of the public key either way; this is the user
    /// giving up the ability to sign in with it, which is irreversible and
    /// should be worded that way in the UI.
    pub fn delete_passkey(&mut self, id: Uuid, now: Millis) -> Result<()> {
        let record = self
            .passkeys
            .iter_mut()
            .find(|record| record.id == id && !record.deleted)
            .ok_or(Error::NoSuchPasskey)?;
        record.passkey = None;
        record.deleted = true;
        record.updated_at = now;
        Ok(())
    }

    /// Signs an assertion with the passkey a site asked for.
    ///
    /// The one operation the platform's credential provider needs from an
    /// unlocked vault, and the reason it lives here rather than in the shell:
    /// looking up the credential and signing with it should not require
    /// handing a private key across the FFI boundary.
    pub fn assert_passkey(
        &self,
        credential: &CredentialKey,
        credential_id: &[u8],
        client_data_hash: &[u8; 32],
        user_verified: bool,
    ) -> Result<Assertion> {
        self.passkey_by_credential(credential_id)
            .ok_or(Error::NoSuchPasskey)?
            .assertion(credential, client_data_hash, user_verified)
    }

    /// Re-seals every passkey under a different [`CredentialKey`].
    ///
    /// For the one case that needs it: a device that already holds passkeys
    /// joins a sync set, and the set has a credential key of its own. Records
    /// sealed with this device's old key would be readable nowhere — not even
    /// here, once the old key is gone — so they are re-sealed before the new
    /// key is adopted.
    ///
    /// All or nothing, the same rule as `backup::import_into` and for the same
    /// reason: a vault half under one key and half under another has no honest
    /// state to report and no way back. Every record is opened and re-sealed
    /// into a copy, and the copy replaces the originals only once all of them
    /// have succeeded.
    pub fn adopt_credential_key(
        &mut self,
        from: &CredentialKey,
        to: &CredentialKey,
    ) -> Result<usize> {
        let mut resealed = self.passkeys.clone();
        for record in &mut resealed {
            if let Some(passkey) = &mut record.passkey {
                passkey.reseal(from, to)?;
            }
        }
        let count = resealed.iter().filter(|r| r.passkey.is_some()).count();
        self.passkeys = resealed;
        Ok(count)
    }

    /// Replaces the settings, stamping them as modified.
    pub fn set_settings(&mut self, settings: Settings, now: Millis) {
        self.settings = Settings {
            updated_at: now,
            ..settings
        };
    }

    // --- merging ---------------------------------------------------------

    /// Merges `other` into this vault, entry by entry.
    ///
    /// Exact duplicates are collapsed afterwards (see [`Vault::dedupe`]), so
    /// two devices that each scanned the same QR code end up with one row.
    ///
    /// Commutative and idempotent: `merge(a, b)` and `merge(b, a)` produce
    /// byte-identical documents, and merging the same copy twice changes
    /// nothing. Both are checked as properties over generated histories in
    /// `tests/properties.rs`.
    ///
    /// **Associativity is not claimed, and nothing here needs it.** A sync
    /// round never nests merges: [`crate::sync::reconcile_all`] absorbs every
    /// target and collapses duplicates once, at the end, and *that* is the
    /// order-independent operation spec §3 relies on
    /// (`a_sync_round_is_order_independent`). Code that merges several
    /// documents in a row — importing two backup files, say — should not
    /// assume the order is irrelevant without checking.
    ///
    /// Until the duplicate collapse started leaving a tombstone, it was
    /// outright *not* associative, and for a reason worth remembering: a
    /// discarded row takes the memory of its own id with it. See
    /// [`Vault::dedupe`].
    pub fn merge(&mut self, other: Vault) -> MergeReport {
        let before = self.clone();
        self.absorb(other);
        let collapsed = self.dedupe();
        self.report_after_merge(&before, &collapsed)
    }

    /// Merges a backup file into this vault: the accounts, groups and passkeys
    /// always, the settings only when nothing has happened in this vault yet.
    ///
    /// A backup can be somebody else's, and its settings say whether the app
    /// locks and where the vault is synced to. Restoring on a new device is the
    /// one case that wants them, and it starts from an empty vault. The user's
    /// own devices exchange settings through [`crate::sync::reconcile_all`],
    /// which does not come through here.
    pub fn merge_backup(&mut self, mut backup: Vault) -> MergeReport {
        if *self != Vault::new() {
            backup.settings = self.settings.clone();
        }
        self.merge(backup)
    }

    /// Takes in another copy's entries and settings, without deduping or
    /// reporting.
    ///
    /// Separate from [`Vault::merge`] so that syncing against several targets
    /// at once can absorb each of them and then dedupe and report once, for
    /// the whole round rather than per target.
    pub(crate) fn absorb(&mut self, other: Vault) {
        absorb_rows(&mut self.entries, other.entries);
        // Passkeys need nothing of their own here: the signature counter is
        // always zero (see [`crate::passkey`]), so a passkey record only ever
        // changes when the user creates or deletes one, and the same
        // last-write-wins rule settles it.
        absorb_rows(&mut self.passkeys, other.passkeys);
        absorb_rows(&mut self.groups, other.groups);

        // Settings merge as one unit by their own modification time. A tie
        // needs breaking the same way an entry's does: two devices that
        // changed a setting in the same millisecond would otherwise each keep
        // its own, so `merge(a, b)` and `merge(b, a)` would disagree and the
        // pair would never converge. That is worse here than for one entry,
        // because the sync target list lives in here — the two devices would
        // go on disagreeing about which targets exist and rewriting each
        // other's copy every round.
        let take_theirs = match other.settings.updated_at.cmp(&self.settings.updated_at) {
            core::cmp::Ordering::Greater => true,
            core::cmp::Ordering::Less => false,
            core::cmp::Ordering::Equal => {
                fingerprint(&other.settings) < fingerprint(&self.settings)
            }
        };
        if take_theirs {
            self.settings = other.settings;
        }
        self.normalize();
    }

    /// Counts how this vault differs from `before`, the way a merge reports it.
    ///
    /// Everything but `deduped`, which a diff cannot tell apart from an entry
    /// that simply went away; the caller sets it.
    pub fn report_against(&self, before: &Vault) -> MergeReport {
        let previous: BTreeMap<Uuid, [u8; 32]> = before
            .entries
            .iter()
            .map(|entry| (entry.id, fingerprint(entry)))
            .collect();

        let mut report = MergeReport {
            // Compared by content, not by timestamp: a tie broken in the
            // incoming copy's favour changes the settings while leaving
            // `updated_at` exactly where it was.
            settings_updated: fingerprint(&self.settings) != fingerprint(&before.settings),
            ..MergeReport::default()
        };
        for entry in &self.entries {
            match previous.get(&entry.id) {
                None => {
                    if !entry.deleted {
                        report.added += 1;
                    }
                }
                Some(before) if *before == fingerprint(entry) => report.unchanged += 1,
                Some(_) if entry.deleted => report.deleted += 1,
                Some(_) => report.updated += 1,
            }
        }

        let surviving: BTreeSet<Uuid> = self.entries.iter().map(|entry| entry.id).collect();
        let dropped = previous.keys().filter(|id| !surviving.contains(id)).count();

        // Passkeys get one counter, so this is a straight count of records
        // that are new or whose content moved.
        let before_passkeys: BTreeMap<Uuid, [u8; 32]> = before
            .passkeys
            .iter()
            .map(|record| (record.id, fingerprint(record)))
            .collect();
        report.passkeys_changed = self
            .passkeys
            .iter()
            .filter(|record| before_passkeys.get(&record.id) != Some(&fingerprint(record)))
            .count();

        let before_groups: BTreeMap<Uuid, [u8; 32]> = before
            .groups
            .iter()
            .map(|record| (record.id, fingerprint(record)))
            .collect();
        let groups_changed = self.groups.len() != before.groups.len()
            || self
                .groups
                .iter()
                .any(|record| before_groups.get(&record.id) != Some(&fingerprint(record)));

        report.changed = report.settings_updated
            || dropped > 0
            || report.passkeys_changed > 0
            || self.passkeys.len() != before.passkeys.len()
            || groups_changed
            || report.added + report.updated + report.deleted > 0;

        report
    }

    /// The report a merge or a sync round hands back: the diff, except that a
    /// duplicate collapsed by [`Vault::dedupe`] is counted as `deduped` and
    /// not as a deletion.
    ///
    /// The two look identical in the document — a live row became a tombstone
    /// — so [`Vault::report_against`] has no way to tell them apart. The
    /// difference matters to whoever reads the message: "1 removed" about an
    /// account that is still in the list under another id is alarming and
    /// wrong.
    pub fn report_after_merge(&self, before: &Vault, collapsed: &BTreeSet<Uuid>) -> MergeReport {
        let mut report = self.report_against(before);

        // Only the ones that were live here before the merge; a duplicate that
        // arrived in this very merge was never counted as a deletion.
        let folded_in = before
            .entries
            .iter()
            .filter(|entry| !entry.deleted && collapsed.contains(&entry.id))
            .count();
        debug_assert!(report.deleted >= folded_in, "a collapse counted twice");
        report.deleted = report.deleted.saturating_sub(folded_in);

        report.deduped = collapsed.len();
        // The tombstone a collapse leaves behind is a change to the document
        // that the diff above cannot see either.
        report.changed = report.changed || !collapsed.is_empty();
        report
    }

    /// Drops tombstones older than `retain_ms`, returning how many went.
    pub fn prune_tombstones(&mut self, now: Millis, retain_ms: Millis) -> usize {
        let before = self.entries.len() + self.passkeys.len() + self.groups.len();
        self.entries
            .retain(|entry| !(entry.deleted && entry.updated_at < now - retain_ms));
        self.passkeys
            .retain(|record| !(record.deleted && record.updated_at < now - retain_ms));
        self.groups
            .retain(|record| !(record.deleted && record.updated_at < now - retain_ms));
        before - self.entries.len() - self.passkeys.len() - self.groups.len()
    }

    /// Collapses live entries that describe exactly the same account into the
    /// one with the smallest id, tombstoning the rest. Returns their ids,
    /// which [`Vault::report_after_merge`] needs in order not to report them
    /// as deletions.
    ///
    /// Two devices scanning the same QR code each mint their own UUID, so a
    /// merge would otherwise leave the user with two identical rows and no
    /// way to tell which is which. Keeping the smallest id is arbitrary, but
    /// it is the same choice on every device, so they all converge on it
    /// without having to record the decision anywhere.
    ///
    /// Only exact duplicates go. An entry that differs in any field — a note
    /// added on one device, a different period — is a different account here,
    /// and is left for the user to deal with.
    ///
    /// **A tombstone, not a removal, and the id and timestamp are left as
    /// they were.** Dropping the row outright loses the fact that the id was
    /// ever considered, and with it the tie-break that chose between two
    /// versions of it. A copy of that entry arriving again — the same sync
    /// target read twice — would then be taken for something new and adopted
    /// wholesale, which is the version that *lost* the tie. Keeping the
    /// timestamp is what makes the tombstone win the rematch: `supersedes`
    /// gives a tie to the tombstone. Found by `merging_is_idempotent` in
    /// `tests/properties.rs`, which is the only reason anyone knows.
    pub fn dedupe(&mut self) -> BTreeSet<Uuid> {
        self.normalize();

        let mut seen: BTreeMap<[u8; 32], Uuid> = BTreeMap::new();
        let mut doomed: BTreeSet<Uuid> = BTreeSet::new();

        // `entries` is sorted by id, so the first of a group is the one kept.
        for entry in &self.entries {
            let Some(account) = &entry.account else {
                continue;
            };
            let key = fingerprint(account);
            match seen.get(&key) {
                Some(_) => {
                    doomed.insert(entry.id);
                }
                None => {
                    seen.insert(key, entry.id);
                }
            }
        }

        for entry in &mut self.entries {
            if doomed.contains(&entry.id) {
                entry.deleted = true;
                entry.account = None;
            }
        }
        doomed
    }

    /// Restores the canonical row order after a mutation.
    fn normalize(&mut self) {
        self.entries.sort_by_key(|entry| entry.id);
        self.passkeys.sort_by_key(|record| record.id);
        self.groups.sort_by_key(|record| record.id);
    }

    // --- serialising -----------------------------------------------------

    /// The document as canonical JSON.
    ///
    /// `entries` is normally already in canonical order; it is sorted again
    /// here because the field is public and a caller may have appended to it.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut canonical = self.clone();
        canonical.normalize();
        serde_json::to_vec(&canonical).map_err(|_| Error::MalformedVault)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut vault: Vault = serde_json::from_slice(bytes).map_err(|_| Error::MalformedVault)?;
        if vault.format > VAULT_FORMAT {
            return Err(Error::UnsupportedFormat {
                found: u8::try_from(vault.format).unwrap_or(u8::MAX),
                supported: u8::try_from(VAULT_FORMAT).unwrap_or(u8::MAX),
            });
        }
        let mut ids: BTreeSet<Uuid> = BTreeSet::new();
        for entry in &vault.entries {
            // Two entries sharing an id breaks the thing every other
            // operation assumes: `absorb` indexes by id and would see one of
            // them, so `delete` could tombstone the first while the second
            // stayed visible, and two devices would never converge. Our own
            // writes cannot produce it, but a backup file or a sync file is
            // someone else's document until it has been checked.
            if !ids.insert(entry.id) {
                return Err(Error::MalformedVault);
            }
            // A live entry without an account, or a tombstone with one, would
            // make `visible()` and `merge()` disagree about what exists.
            if entry.deleted == entry.account.is_some() {
                return Err(Error::MalformedVault);
            }
            if let Some(account) = &entry.account {
                account.totp.validate()?;
            }
        }

        // The same two checks for passkeys, for the same two reasons. Ids are
        // checked in their own namespace: a passkey record and an entry are
        // never looked up together, so sharing an id between them is harmless,
        // and rejecting it would be a rule nothing relies on.
        let mut passkey_ids: BTreeSet<Uuid> = BTreeSet::new();
        for record in &vault.passkeys {
            if !passkey_ids.insert(record.id) {
                return Err(Error::MalformedVault);
            }
            if record.deleted == record.passkey.is_some() {
                return Err(Error::MalformedVault);
            }
            if let Some(passkey) = &record.passkey {
                // A passkey with no rp_id could never be offered to anyone,
                // and an empty user handle is one WebAuthn forbids; both mean
                // this file was not written by us.
                if passkey.rp_id.is_empty() || passkey.user_handle.is_empty() {
                    return Err(Error::MalformedVault);
                }
            }
        }

        let mut group_ids: BTreeSet<Uuid> = BTreeSet::new();
        for record in &vault.groups {
            if !group_ids.insert(record.id) || record.deleted == record.group.is_some() {
                return Err(Error::MalformedVault);
            }
        }

        vault.format = VAULT_FORMAT;
        vault.normalize();
        Ok(vault)
    }

    /// Encrypts the vault with the data key from the platform secure store.
    pub fn seal(&self, key: &DataKey) -> Result<Vec<u8>> {
        container::seal_with_key(Kind::Vault, key, &self.to_bytes()?)
    }

    /// Decrypts a vault file.
    pub fn open(key: &DataKey, bytes: &[u8]) -> Result<Self> {
        Self::from_bytes(&container::open_with_key(Kind::Vault, key, bytes)?)
    }
}

/// Alphabetical key: issuer, then account, case-insensitive.
fn sort_key(entry: &Entry) -> (String, String) {
    match &entry.account {
        Some(account) => (
            account.issuer.clone().unwrap_or_default().to_lowercase(),
            account.account.to_lowercase(),
        ),
        None => (String::new(), String::new()),
    }
}
