//! A whole session through the API the generated bindings call.
//!
//! The Swift and Kotlin bindings are generated from exactly these functions,
//! so what passes here is what the platform shells will see. The only thing
//! not covered is the generated glue itself.

use mfa_ffi::*;

const T0: i64 = 1_700_000_000_000;
const URI: &str = "otpauth://totp/Example:alice@example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example";

fn opened() -> (VaultHandle, Vec<u8>) {
    let key = generate_data_key();
    let vault = VaultHandle::create(key.clone()).expect("a fresh vault");
    (vault, key)
}

#[test]
fn the_first_run_flow_works_end_to_end() {
    // 1. A key from the platform, 2. an empty vault, 3. add, 4. seal and let
    // the platform write it.
    let (vault, key) = opened();
    assert_eq!(vault.count(), 0);

    let id = vault.add_uri(URI.to_owned(), None, T0).unwrap();
    assert_eq!(vault.count(), 1);

    let accounts = vault.accounts(59).unwrap();
    assert_eq!(accounts.len(), 1);
    let account = &accounts[0];
    assert_eq!(account.id, id);
    assert_eq!(account.display_name, "Example (alice@example.com)");
    // Cross-checked against Python's hmac (tools/totp_ref.py).
    assert_eq!(account.code, "996554");
    assert_eq!(account.remaining_secs, 1);
    assert_eq!(account.period, 30);
    assert_eq!(account.digits, 6);
    assert_eq!(account.algorithm, "SHA1");

    // Reopening the sealed file gives the same account back.
    let file = vault.seal().unwrap();
    let reopened = VaultHandle::open(key, file).unwrap();
    assert_eq!(reopened.accounts(59).unwrap(), accounts);
}

#[test]
fn a_bad_key_length_is_refused_clearly() {
    let error = VaultHandle::create(vec![0u8; 16]).unwrap_err();
    assert!(error.to_string().contains("32 bytes"), "got {error}");
}

#[test]
fn the_wrong_key_reports_a_kind_the_ui_can_branch_on() {
    let (vault, _) = opened();
    let file = vault.seal().unwrap();

    let error = VaultHandle::open(generate_data_key(), file).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::CannotDecrypt);
}

#[test]
fn a_preview_does_not_carry_the_secret() {
    // A confirmation screen has no use for it, and anything the UI holds can
    // end up in a log or a screenshot.
    let preview = preview_uri(URI.to_owned()).unwrap();
    assert_eq!(preview.display_name, "Example (alice@example.com)");
    assert_eq!(preview.digits, 6);

    let rendered = format!("{preview:?}");
    assert!(!rendered.contains("JBSWY3DP"), "leaked: {rendered}");
}

#[test]
fn a_bad_uri_is_reported_as_such() {
    let error = preview_uri("https://example.com".to_owned()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadUri);

    // And HOTP is reported as unsupported rather than as a parse failure, so
    // the UI can say why.
    let hotp =
        preview_uri("otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP&counter=1".to_owned()).unwrap_err();
    assert_eq!(hotp.kind(), ErrorKind::Unsupported);
}

#[test]
fn a_manual_entry_matches_the_same_account_scanned() {
    let (vault, _) = opened();

    let scanned = vault.add_uri(URI.to_owned(), None, T0).unwrap();
    let typed = vault
        .add_manual(
            AccountDraft {
                issuer: Some("Example".to_owned()),
                account: "alice@example.com".to_owned(),
                // Spaces and case are what a person actually types.
                secret: "jbswy3dp ehpk3pxp".to_owned(),
                ..AccountDraft::default()
            },
            None,
            T0 + 1_000,
        )
        .unwrap();

    // Identical in every field, so it is the same account, not a second row.
    assert_eq!(typed, scanned);
    assert_eq!(vault.count(), 1);
}

#[test]
fn the_ui_can_ask_before_adding_a_duplicate() {
    let (vault, _) = opened();
    assert_eq!(vault.duplicate_of_uri(URI.to_owned()).unwrap(), None);

    let id = vault.add_uri(URI.to_owned(), None, T0).unwrap();
    assert_eq!(vault.duplicate_of_uri(URI.to_owned()).unwrap(), Some(id));
}

/// RFC 6238 appendix B: the SHA-1 seed "12345678901234567890" gives
/// 94287082 at T = 59 with eight digits. An account that a site described
/// wrongly has to be fixable in place, without re-entering the secret.
#[test]
fn changing_digits_and_algorithm_changes_the_code_and_nothing_else() {
    let (vault, _) = opened();
    let id = vault
        .add_uri(
            "otpauth://totp/Site:dave?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Site"
                .to_owned(),
            None,
            T0,
        )
        .unwrap();
    assert_eq!(vault.code(id.clone(), 59).unwrap(), "287082");

    vault
        .set_totp(id.clone(), "SHA1".to_owned(), 8, 30, T0 + 1_000)
        .unwrap();
    assert_eq!(vault.code(id.clone(), 59).unwrap(), "94287082");
    let account = &vault.accounts(59).unwrap()[0];
    assert_eq!(
        (account.digits, account.display_name.as_str()),
        (8, "Site (dave)")
    );

    vault
        .set_totp(id.clone(), "sha-256".to_owned(), 8, 30, T0 + 2_000)
        .unwrap();
    assert_eq!(vault.accounts(59).unwrap()[0].algorithm, "SHA256");

    for (algorithm, digits, period) in [("MD5", 8, 30), ("SHA1", 3, 30), ("SHA1", 6, 0)] {
        let refused = vault.set_totp(id.clone(), algorithm.to_owned(), digits, period, T0 + 3_000);
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::BadAccount);
    }
    let account = &vault.accounts(59).unwrap()[0];
    assert_eq!(
        (account.algorithm.as_str(), account.digits, account.period),
        ("SHA256", 8, 30)
    );
}

#[test]
fn editing_searching_and_reordering() {
    let (vault, _) = opened();
    let github = vault
        .add_uri(
            "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub".to_owned(),
            None,
            T0,
        )
        .unwrap();
    let bank = vault
        .add_uri(
            "otpauth://totp/Bank:carol?secret=GEZDGNBVGY3TQOJQ&issuer=Bank".to_owned(),
            None,
            T0 + 1_000,
        )
        .unwrap();

    vault
        .set_note(bank.clone(), Some("savings".to_owned()), T0 + 2_000)
        .unwrap();
    let found = vault.search("savings".to_owned(), 59).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].note.as_deref(), Some("savings"));

    vault
        .rename(
            github.clone(),
            Some("GitHub Inc".to_owned()),
            "alice@work".to_owned(),
            T0 + 3_000,
        )
        .unwrap();
    assert_eq!(
        vault.search("github inc".to_owned(), 59).unwrap()[0].display_name,
        "GitHub Inc (alice@work)"
    );

    // An empty note or issuer clears rather than storing blankness.
    vault
        .set_note(bank.clone(), Some("  ".to_owned()), T0 + 4_000)
        .unwrap();
    assert!(vault.search("savings".to_owned(), 59).unwrap().is_empty());

    vault
        .reorder(None, vec![bank.clone(), github.clone()], T0 + 5_000)
        .unwrap();
    let order: Vec<String> = vault
        .accounts(59)
        .unwrap()
        .into_iter()
        .map(|account| account.id)
        .collect();
    assert_eq!(order, vec![bank.clone(), github]);

    vault.delete(bank.clone(), T0 + 6_000).unwrap();
    assert_eq!(vault.count(), 1);
    assert_eq!(
        vault.code(bank, 59).unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn an_unknown_id_is_not_found_rather_than_a_crash() {
    let (vault, _) = opened();
    for id in ["not-a-uuid", "6ba7b810-9dad-11d1-80b4-00c04fd430c8"] {
        assert_eq!(
            vault.code(id.to_owned(), 59).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }
}

#[test]
fn the_account_uri_is_available_for_a_move_to_another_app() {
    let (vault, _) = opened();
    let id = vault.add_uri(URI.to_owned(), None, T0).unwrap();

    let uri = vault.account_uri(id).unwrap();
    let back = preview_uri(uri).unwrap();
    assert_eq!(back.display_name, "Example (alice@example.com)");
}

#[test]
fn backup_export_and_import() {
    let (vault, _) = opened();
    vault.add_uri(URI.to_owned(), None, T0).unwrap();
    let file = vault
        .export_backup("correct horse battery".to_owned())
        .unwrap();

    // The UI can show the cost before asking for the password.
    let info = inspect_backup(file.clone()).unwrap();
    assert_eq!(info.memory_kib, 64 * 1024);
    assert_eq!(info.iterations, 3);

    let (fresh, _) = opened();
    let summary = fresh
        .import_backup(file.clone(), "correct horse battery".to_owned())
        .unwrap();
    assert_eq!(summary.added, 1);
    assert!(summary.changed);
    assert_eq!(fresh.count(), 1);

    // A wrong password is its own kind, and changes nothing.
    let error = fresh.import_backup(file, "wrong".to_owned()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::WrongPassword);
    assert_eq!(fresh.count(), 1);
}

/// Turns the lock off and points sync at a folder, later than anything else in
/// these tests.
fn change_settings(vault: &VaultHandle) {
    let mut lock = vault.lock_config();
    lock.biometric_enabled = false;
    vault.set_lock_config(lock, T0 + 1_000_000);
    vault
        .upsert_sync_target(
            SyncTargetView {
                id: String::new(),
                kind: SyncKind::Folder,
                label: "Sync".to_owned(),
                location: r"\\host.example\share".to_owned(),
                enabled: true,
            },
            T0 + 1_000_000,
        )
        .unwrap();
}

#[test]
fn only_sync_carries_settings_into_a_vault_in_use() {
    // Every shell imports with `import_backup` and syncs with `sync`, so this
    // is where "somebody's file" and "my other device" are told apart.
    let (other, _) = opened();
    other.add_uri(URI.to_owned(), None, T0).unwrap();
    change_settings(&other);

    let (mine, _) = opened();
    mine.add_manual(
        AccountDraft {
            account: "me".to_owned(),
            secret: "GEZDGNBVGY3TQOJQ".to_owned(),
            ..AccountDraft::default()
        },
        None,
        T0,
    )
    .unwrap();

    let file = other.export_backup("correct horse".to_owned()).unwrap();
    let summary = mine
        .import_backup(file, "correct horse".to_owned())
        .unwrap();
    assert_eq!(summary.added, 1);
    assert!(
        mine.lock_config().biometric_enabled,
        "the backup turned the lock off"
    );
    assert!(mine.sync_targets().is_empty());

    let key = new_sync_key();
    let target = "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned();
    let published = other
        .sync(
            vec![RemoteFile {
                target: target.clone(),
                bytes: None,
            }],
            key.clone(),
        )
        .unwrap();
    mine.sync(
        vec![RemoteFile {
            target,
            bytes: Some(published.uploads[0].bytes.clone()),
        }],
        key,
    )
    .unwrap();
    assert!(!mine.lock_config().biometric_enabled);
    assert_eq!(mine.sync_targets().len(), 1);
}

#[test]
fn a_short_backup_password_is_refused() {
    let (vault, _) = opened();
    assert!(vault.export_backup("short".to_owned()).is_err());
}

#[test]
fn a_google_authenticator_export_imports_and_says_what_it_skipped() {
    // Two importable TOTP accounts and one HOTP entry, from tools/ga_encode.py.
    const SINGLE: &str = "otpauth-migration://offline?data=Ci4KCkhlbGxvId6tvu8SEWFsaWNlQGV4YW1wbGUuY29tGgdFeGFtcGxlIAEoATACCisKFDEyMzQ1Njc4OTAxMjM0NTY3ODkwEgNib2IaCEJpZyBDb3JwIAIoAjACCiYKCkhlbGxvId6tvu8SBmxlZ2FjeRoIT2xkIEJhbmsgASgBMAE4BRABGAEgACiHrUs%3D";

    let progress = migration_progress(vec![SINGLE.to_owned()]).unwrap();
    assert!(progress.complete);
    assert_eq!(progress.scanned, 1);

    let (vault, _) = opened();
    let result = vault.import_migration(vec![SINGLE.to_owned()], T0).unwrap();

    assert_eq!(result.summary.added, 2);
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].display_name, "Old Bank (legacy)");
    assert!(result.skipped[0].reason.contains("HOTP"));
}

#[test]
fn a_half_scanned_export_refuses_rather_than_half_importing() {
    // Code 1 of 2.
    const BATCH_0: &str = "otpauth-migration://offline?data=CioKCkhlbGxvId6tvu8SEWZpcnN0QGV4YW1wbGUuY29tGgNPbmUgASgBMAIQARgCIAAosvIZ";

    let progress = migration_progress(vec![BATCH_0.to_owned()]).unwrap();
    assert!(!progress.complete);
    assert_eq!(progress.expected, 2);
    assert_eq!(progress.missing, vec![1]);

    let (vault, _) = opened();
    let error = vault
        .import_migration(vec![BATCH_0.to_owned()], T0)
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::IncompleteImport);
    assert_eq!(vault.count(), 0, "nothing was imported");
}

#[test]
fn the_lock_settings_round_trip_and_survive_a_save() {
    let (vault, key) = opened();

    let config = vault.lock_config();
    assert!(config.biometric_enabled);
    assert_eq!(config.background_timeout_secs, 30);

    vault.set_lock_config(
        LockConfig {
            biometric_enabled: false,
            background_timeout_secs: 120,
        },
        T0,
    );
    assert_eq!(vault.lock_config().background_timeout_secs, 120);

    // The lock settings live in the vault because they travel to the other
    // devices, so they have to come back after a reopen.
    let file = vault.seal().unwrap();
    let reopened = VaultHandle::open(key, file).unwrap();
    let config = reopened.lock_config();
    assert!(!config.biometric_enabled);
    assert_eq!(config.background_timeout_secs, 120);
}

#[test]
fn preferences_round_trip() {
    let (vault, _) = opened();
    assert_eq!(vault.preferences().clipboard_clear_secs, 30);

    vault.set_preferences(
        Preferences {
            clipboard_clear_secs: 15,
            sort: SortMode::IssuerAsc,
            group_sort: GroupSortMode::NameAsc,
        },
        T0,
    );
    let preferences = vault.preferences();
    assert_eq!(preferences.clipboard_clear_secs, 15);
    assert_eq!(preferences.sort, SortMode::IssuerAsc);
}

#[test]
fn sync_targets_can_be_added_changed_and_removed() {
    let (vault, _) = opened();
    assert!(vault.sync_targets().is_empty());

    let id = vault
        .upsert_sync_target(
            SyncTargetView {
                id: String::new(), // empty means "add"
                kind: SyncKind::Server,
                label: "home server".to_owned(),
                location: "https://mfa.example.com".to_owned(),
                enabled: true,
            },
            T0,
        )
        .unwrap();

    let targets = vault.sync_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].id, id);
    assert_eq!(targets[0].kind, SyncKind::Server);

    // Several can be live at once.
    vault
        .upsert_sync_target(
            SyncTargetView {
                id: String::new(),
                kind: SyncKind::Folder,
                label: "iCloud Drive".to_owned(),
                location: "~/Library/Mobile Documents".to_owned(),
                enabled: true,
            },
            T0 + 1_000,
        )
        .unwrap();
    assert_eq!(vault.sync_targets().len(), 2);

    // Upserting the same id edits rather than adding.
    vault
        .upsert_sync_target(
            SyncTargetView {
                id: id.clone(),
                kind: SyncKind::Server,
                label: "home server".to_owned(),
                location: "https://mfa.example.com".to_owned(),
                enabled: false,
            },
            T0 + 2_000,
        )
        .unwrap();
    assert_eq!(vault.sync_targets().len(), 2);
    assert!(!vault
        .sync_targets()
        .iter()
        .any(|target| target.enabled && target.id == id));

    vault.remove_sync_target(id, T0 + 3_000).unwrap();
    assert_eq!(vault.sync_targets().len(), 1);
}

#[test]
fn two_devices_sync_through_the_platform() {
    // The platform fetches the bytes and writes back what it is given; this is
    // the whole of the core's part.
    let sync_key = new_sync_key();
    let target = "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned();

    let (device_a, _) = opened();
    device_a.add_uri(URI.to_owned(), None, T0).unwrap();
    let (device_b, _) = opened();
    device_b
        .add_uri(
            "otpauth://totp/GitHub:bob?secret=GEZDGNBVGY3TQOJQ&issuer=GitHub".to_owned(),
            None,
            T0 + 1_000,
        )
        .unwrap();

    // A publishes into an empty target.
    let round = device_a
        .sync(
            vec![RemoteFile {
                target: target.clone(),
                bytes: None,
            }],
            sync_key.clone(),
        )
        .unwrap();
    assert_eq!(round.uploads.len(), 1);
    assert!(round.failures.is_empty());
    let mut remote = round.uploads[0].bytes.clone();

    // B merges and republishes.
    let round = device_b
        .sync(
            vec![RemoteFile {
                target: target.clone(),
                bytes: Some(remote.clone()),
            }],
            sync_key.clone(),
        )
        .unwrap();
    assert_eq!(round.summary.added, 1);
    remote = round.uploads[0].bytes.clone();
    assert_eq!(device_b.count(), 2);

    // A catches up and has nothing left to write.
    let round = device_a
        .sync(
            vec![RemoteFile {
                target,
                bytes: Some(remote),
            }],
            sync_key,
        )
        .unwrap();
    assert_eq!(device_a.count(), 2);
    assert!(round.uploads.is_empty());
    assert!(!round.summary.changed || round.summary.added == 1);
}

#[test]
fn a_target_we_cannot_read_is_reported_not_overwritten() {
    let (vault, _) = opened();
    vault.add_uri(URI.to_owned(), None, T0).unwrap();

    let foreign = {
        let (other, _) = opened();
        other
            .sync(
                vec![RemoteFile {
                    target: "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned(),
                    bytes: None,
                }],
                new_sync_key(),
            )
            .unwrap()
            .uploads[0]
            .bytes
            .clone()
    };

    let round = vault
        .sync(
            vec![RemoteFile {
                target: "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned(),
                bytes: Some(foreign),
            }],
            new_sync_key(),
        )
        .unwrap();

    assert_eq!(round.failures.len(), 1);
    assert!(round.uploads.is_empty(), "nothing is written over it");
}

#[test]
fn a_device_joins_a_sync_set_with_the_password() {
    let keys = new_set_keys();
    let key_file = wrap_set_keys(
        SyncSetKeys {
            sync: keys.sync.clone(),
            credential: keys.credential.clone(),
        },
        "correct horse battery".to_owned(),
    )
    .unwrap();

    // Both keys come back, and that is the point of the file carrying two:
    // a device with only the sync key could read every account and not one
    // passkey, which is a failure the user would experience as "my passkeys
    // did not sync" with nothing to explain it.
    let joined = unwrap_set_keys(key_file.clone(), "correct horse battery".to_owned()).unwrap();
    assert_eq!(joined.sync, keys.sync);
    assert_eq!(joined.credential, keys.credential);
    assert_ne!(
        joined.sync, joined.credential,
        "one key published twice is not two keys"
    );

    assert_eq!(
        unwrap_set_keys(key_file, "wrong".to_owned())
            .unwrap_err()
            .kind(),
        ErrorKind::WrongPassword
    );
}

#[test]
fn the_version_is_reportable() {
    assert!(!library_version().is_empty());
}

#[test]
fn a_credential_provider_signs_from_the_file_the_app_wrote() {
    // The shape of the real thing, and the reason it is worth a test: a
    // passkey is registered by the app, but it is *signed with* by a separate
    // process — an AutoFill extension on Apple, a CredentialProviderService on
    // Android — which starts cold, opens the vault file, answers one request
    // and exits. So the key has to survive the seal, and the extension has to
    // be able to find it knowing only what the relying party sent.
    let (app, key) = opened();
    // A device with no sync set mints its own; joining one later re-seals.
    let credential = generate_credential_key();

    let registration = app
        .create_passkey(
            PasskeyRequest {
                rp_id: "example.com".to_owned(),
                rp_name: Some("Example".to_owned()),
                user_handle: vec![7; 16],
                user_name: "ada@example.com".to_owned(),
                user_display_name: Some("Ada".to_owned()),
            },
            credential.clone(),
            true,
            T0,
        )
        .expect("the request is well formed");

    // Sealing before answering the relying party is not optional: it has the
    // public key the moment it sees this response, and a private key we never
    // wrote is an account the user cannot get back into.
    let file = app.seal().expect("seals");

    let extension = VaultHandle::open(key, file).expect("the file the app wrote");
    let offered = extension.passkeys_for("example.com".to_owned());
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].credential_id, registration.credential_id);
    assert_eq!(offered[0].user_handle, vec![7; 16]);

    let assertion = extension
        .sign_passkey(
            registration.credential_id.clone(),
            credential.clone(),
            vec![0x11; 32],
            true,
        )
        .expect("the credential is in the file");
    assert_eq!(assertion.credential_id, registration.credential_id);
    // Echoed back so the site can tell which of its accounts just signed in.
    assert_eq!(assertion.user_handle, vec![7; 16]);
    assert_eq!(assertion.signature[0], 0x30, "DER SEQUENCE");

    // Signing changes nothing, which is what makes it safe to do in a process
    // that may be killed the moment it returns. Checked on the document
    // itself in `mfa-core/tests/passkey.rs`; it cannot be checked by comparing
    // two `seal()` results, because every seal picks a fresh nonce.
    assert_eq!(extension.passkey_count(), 1);

    // Deterministic nonces mean the same request twice is the same signature,
    // so a relying party cannot tell two attempts apart by the bytes. That is
    // RFC 6979 working as intended, not a replay problem: the client data hash
    // is different every time in practice, because it contains the challenge.
    let again = extension
        .sign_passkey(
            registration.credential_id,
            credential.clone(),
            vec![0x11; 32],
            true,
        )
        .expect("signs again");
    assert_eq!(again.signature, assertion.signature);
}

#[test]
fn a_synced_passkey_arrives_on_the_other_device() {
    // Both of the set's keys, because a passkey needs both to be useful on a
    // second device: the sync key moves the document, the credential key opens
    // the private key inside it.
    let keys = new_set_keys();
    let target = "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned();

    let (phone, _) = opened();
    let created = phone
        .create_passkey(
            PasskeyRequest {
                rp_id: "example.com".to_owned(),
                rp_name: None,
                user_handle: vec![1, 2, 3],
                user_name: "ada@example.com".to_owned(),
                user_display_name: None,
            },
            keys.credential.clone(),
            true,
            T0,
        )
        .expect("well formed");

    let round = phone
        .sync(
            vec![RemoteFile {
                target: target.clone(),
                bytes: None,
            }],
            keys.sync.clone(),
        )
        .unwrap();
    let remote = round.uploads[0].bytes.clone();

    let (laptop, _) = opened();
    let round = laptop
        .sync(
            vec![RemoteFile {
                target,
                bytes: Some(remote),
            }],
            keys.sync.clone(),
        )
        .unwrap();

    // Reported separately from the account counters, so a UI message about
    // accounts does not become untrue when a passkey arrives.
    assert_eq!(round.summary.added, 0);
    assert_eq!(round.summary.passkeys_changed, 1);
    assert!(round.summary.changed);

    // And it works there: the laptop can sign for the site without ever
    // having talked to it.
    let assertion = laptop
        .sign_passkey(
            created.credential_id.clone(),
            keys.credential.clone(),
            vec![0x22; 32],
            true,
        )
        .expect("the passkey came across");
    assert_eq!(assertion.credential_id, created.credential_id);
}

#[test]
fn the_sync_key_alone_carries_the_record_but_cannot_sign_with_it() {
    // The property the whole sealed-private-key change exists to buy, stated
    // as one test. A holder of the sync key gets everything needed to decide
    // what to offer a site — which is what Android's credential provider does
    // in a callback with no UI — and nothing needed to sign.
    //
    // It is also what a device sees if it joins a sync set and stores the sync
    // key without the credential key: the passkeys are visibly there and
    // refuse to work, so the failure has to be legible.
    let keys = new_set_keys();
    let target = "6ba7b810-9dad-11d1-80b4-00c04fd430c8".to_owned();

    let (phone, _) = opened();
    let created = phone
        .create_passkey(
            PasskeyRequest {
                rp_id: "example.com".to_owned(),
                rp_name: None,
                user_handle: vec![1, 2, 3],
                user_name: "ada@example.com".to_owned(),
                user_display_name: None,
            },
            keys.credential,
            true,
            T0,
        )
        .expect("well formed");

    let remote = phone
        .sync(
            vec![RemoteFile {
                target: target.clone(),
                bytes: None,
            }],
            keys.sync.clone(),
        )
        .unwrap()
        .uploads[0]
        .bytes
        .clone();

    let (laptop, _) = opened();
    laptop
        .sync(
            vec![RemoteFile {
                target,
                bytes: Some(remote),
            }],
            keys.sync,
        )
        .unwrap();

    // Everything a chooser needs.
    let offered = laptop.passkeys_for("example.com".to_owned());
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].credential_id, created.credential_id);
    assert_eq!(offered[0].user_name, "ada@example.com");

    // And nothing it does not. A different credential key is what any other
    // device would have.
    let error = laptop
        .sign_passkey(
            created.credential_id,
            generate_credential_key(),
            vec![0x22; 32],
            true,
        )
        .expect_err("signed without the set's credential key");

    // CannotDecrypt rather than NotFound: the record is right there. A shell
    // told "no such passkey" would offer to register a new credential, which
    // silently replaces one the user still has on their other devices.
    assert_eq!(error.kind(), ErrorKind::CannotDecrypt);
}

#[test]
fn groups_section_the_list_and_survive_a_seal() {
    let (vault, key) = opened();
    let work = vault.add_group("Work".to_owned(), T0).unwrap();
    let loose = vault.add_uri(URI.to_owned(), None, T0).unwrap();
    let github = vault
        .add_uri(
            "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub".to_owned(),
            Some(work.clone()),
            T0,
        )
        .unwrap();

    let accounts = vault.accounts(59).unwrap();
    let ids: Vec<&str> = accounts.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![loose.as_str(), github.as_str()],
        "ungrouped first"
    );
    assert_eq!(accounts[0].group_id, None);
    assert_eq!(accounts[1].group_id.as_deref(), Some(work.as_str()));

    let groups = vault.groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].name, "Work");
    assert_eq!(groups[0].count, 1);
    assert_eq!(groups[0].sort, SortMode::Manual);

    let error = vault.add_group(" work ".to_owned(), T0).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BadGroupName);

    vault
        .rename_group(work.clone(), "Office".to_owned(), T0 + 1)
        .unwrap();
    vault
        .set_group_sort(work.clone(), SortMode::IssuerAsc, T0 + 2)
        .unwrap();
    vault
        .move_to_group(loose.clone(), Some(work.clone()), T0 + 3)
        .unwrap();

    let reopened = VaultHandle::open(key, vault.seal().unwrap()).unwrap();
    let groups = reopened.groups();
    assert_eq!(groups[0].name, "Office");
    assert_eq!(groups[0].sort, SortMode::IssuerAsc);
    assert_eq!(groups[0].count, 2);

    reopened.delete_group(work.clone(), T0 + 4).unwrap();
    assert!(reopened.groups().is_empty());
    assert_eq!(reopened.count(), 2, "deleting a group deletes no account");
    assert!(reopened
        .accounts(59)
        .unwrap()
        .iter()
        .all(|account| account.group_id.is_none()));
    assert_eq!(
        reopened
            .move_to_group(loose, Some(work), T0 + 5)
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
}

/// The apps refresh the list once a second on the main thread. Deriving the
/// backup key takes tens to hundreds of milliseconds; holding the vault for
/// that long freezes the screen even when the export runs in the background.
#[test]
fn the_list_stays_readable_while_a_backup_key_is_derived() {
    use std::sync::Arc;

    let (vault, _) = opened();
    vault.add_uri(URI.to_owned(), None, T0).unwrap();
    let vault = Arc::new(vault);

    let reads_during = |work: Box<dyn FnOnce() + Send>| {
        let running = std::thread::spawn(work);
        let mut reads = 0;
        while !running.is_finished() {
            vault.accounts(59).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1));
            reads += 1;
        }
        running.join().unwrap();
        reads
    };

    let backup = vault.export_backup("correct horse".into()).unwrap();
    let exporting = Arc::clone(&vault);
    let reads = reads_during(Box::new(move || {
        exporting.export_backup("correct horse".into()).unwrap();
    }));
    assert!(reads > 5, "{reads} reads during an export");

    let importing = Arc::clone(&vault);
    let reads = reads_during(Box::new(move || {
        importing
            .import_backup(backup, "correct horse".into())
            .unwrap();
    }));
    assert!(reads > 5, "{reads} reads during an import");
}
