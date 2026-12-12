//! The decrypted vault document.
//!
//! Authenticated before it gets here, so an attacker needs the key — but a
//! member of a sync set has it, and corruption needs no key at all. Every
//! invariant the rest of the code assumes has to be established here.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mfa_core::crypto::DataKey;
use mfa_core::vault::Vault;
use std::collections::BTreeSet;

fuzz_target!(|data: &[u8]| {
    if let Ok(vault) = Vault::from_bytes(data) {
        let mut ids = BTreeSet::new();
        for entry in &vault.entries {
            assert!(ids.insert(entry.id), "accepted a duplicate entry id");
            assert_eq!(
                entry.deleted,
                entry.account.is_none(),
                "accepted an entry that is both deleted and present"
            );
        }

        // The same invariants for passkeys, in their own id namespace, plus
        // the two fields that have to be non-empty for a record to mean
        // anything: a passkey with no relying party could never be offered to
        // anyone, and WebAuthn forbids an empty user handle.
        let mut passkey_ids = BTreeSet::new();
        for record in &vault.passkeys {
            assert!(passkey_ids.insert(record.id), "accepted a duplicate passkey id");
            assert_eq!(
                record.deleted,
                record.passkey.is_none(),
                "accepted a passkey record that is both deleted and present"
            );
            if let Some(passkey) = &record.passkey {
                assert!(!passkey.rp_id.is_empty(), "accepted a passkey with no rp_id");
                assert!(
                    !passkey.user_handle.is_empty(),
                    "accepted a passkey with no user handle"
                );

                // The calls a credential provider makes, on a key that came
                // off someone else's disk. None may panic: the shells reach
                // these from inside an OS extension, where an unwind is an
                // abort that takes the host process with it.
                //
                // The credential key is a fixed one the input cannot match, so
                // these exercise the refusal path rather than the signing one.
                // That is the path a corrupt file actually reaches, and it is
                // the one that must not panic; the signing path is covered by
                // the property tests, which can seal first.
                let credential = DataKey::from_bytes([0u8; 32]);
                let _ = passkey.public_key_cose(&credential);
                let _ = passkey.registration(&credential, true);
                let _ = passkey.assertion(&credential, &[0x11; 32], true);
            }
        }

        // Canonical on the way out, whatever order it arrived in.
        let bytes = vault.to_bytes().expect("a parsed vault serialises");
        let again = Vault::from_bytes(&bytes).expect("our own document");
        assert_eq!(again.to_bytes().unwrap(), bytes);

        // The reads the account list makes every second.
        for entry in vault.visible() {
            if let Some(account) = &entry.account {
                let _ = account.code_at(1_700_000_000);
                let _ = account.totp.remaining_secs_at(1_700_000_000);
            }
        }
    }
});
