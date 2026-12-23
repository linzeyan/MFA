//! Stress run for the account list and groups: time and heap per operation at
//! growing sizes. Run through `docs/scripts/stress-groups.sh`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use mfa_ffi::{generate_data_key, SortMode, VaultHandle};

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(live, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const T0: i64 = 1_700_000_000_000;

fn measure<R>(label: &str, size: &str, reps: u32, mut run: impl FnMut(u32) -> R) {
    let start_allocs = ALLOCS.load(Relaxed);
    let base = LIVE.load(Relaxed);
    PEAK.store(base, Relaxed);
    let start = Instant::now();
    for rep in 0..reps {
        std::hint::black_box(run(rep));
    }
    let per = start.elapsed() / reps;
    let allocs = (ALLOCS.load(Relaxed) - start_allocs) / reps as usize;
    let peak_kib = (PEAK.load(Relaxed).saturating_sub(base)) / 1024;
    println!("{label:<28} {size:<14} {per:>12.2?} {allocs:>10} {peak_kib:>10}");
}

fn secret_uri(n: usize) -> String {
    // A distinct valid Base32 secret per account, so no two are duplicates.
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut secret = String::from("JBSWY3DP");
    let mut value = n;
    for _ in 0..8 {
        secret.push(ALPHABET[value % 32] as char);
        value /= 32;
    }
    format!(
        "otpauth://totp/Issuer{}:user{n}?secret={secret}&issuer=Issuer{}",
        n % 97,
        n % 97
    )
}

fn build(accounts: usize, groups: usize) -> (VaultHandle, Vec<String>, Vec<String>) {
    let vault = VaultHandle::create(generate_data_key()).unwrap();
    let group_ids: Vec<String> = (0..groups)
        .map(|g| vault.add_group(format!("Group {g}"), T0).unwrap())
        .collect();
    let ids = (0..accounts)
        .map(|n| {
            let group = if group_ids.is_empty() || n % 4 == 0 {
                None
            } else {
                Some(group_ids[n % group_ids.len()].clone())
            };
            vault.add_uri(secret_uri(n), group, T0).unwrap()
        })
        .collect();
    for (index, id) in group_ids.iter().enumerate() {
        if index % 2 == 0 {
            vault
                .set_group_sort(id.clone(), SortMode::IssuerAsc, T0)
                .unwrap();
        }
    }
    (vault, ids, group_ids)
}

fn main() {
    if let [_, flag, path] = &std::env::args().collect::<Vec<_>>()[..] {
        assert_eq!(flag, "--backup");
        let backup = build(500, 10).0.export_backup("correct horse".into());
        std::fs::write(path, backup.unwrap()).unwrap();
        return;
    }

    println!(
        "{:<28} {:<14} {:>12} {:>10} {:>10}",
        "operation", "accounts/groups", "time/op", "allocs/op", "peak KiB"
    );
    for (accounts, groups) in [(50, 5), (500, 50), (2_000, 200), (10_000, 1_000)] {
        let size = format!("{accounts}/{groups}");
        let reps = if accounts >= 10_000 { 5 } else { 50 };

        let built = Instant::now();
        let (vault, ids, group_ids) = build(accounts, groups);
        println!(
            "{:<28} {size:<14} {:>12.2?}",
            "build (adds)",
            built.elapsed()
        );

        measure("accounts() [1 Hz tick]", &size, reps, |rep| {
            vault.accounts(59 + u64::from(rep)).unwrap()
        });
        measure("groups()", &size, reps, |_| vault.groups());
        measure("search(\"issuer1\")", &size, reps, |_| {
            vault.search("issuer1".into(), 59).unwrap()
        });
        measure("add_group", &size, reps, |rep| {
            vault.add_group(format!("Extra {rep}"), T0 + 1).unwrap()
        });
        measure("rename_group", &size, reps, |rep| {
            vault
                .rename_group(group_ids[0].clone(), format!("Renamed {rep}"), T0 + 2)
                .unwrap()
        });
        measure("set_group_sort", &size, reps, |rep| {
            let sort = if rep % 2 == 0 {
                SortMode::Manual
            } else {
                SortMode::IssuerAsc
            };
            vault
                .set_group_sort(group_ids[1].clone(), sort, T0 + 3)
                .unwrap()
        });
        measure("move_to_group", &size, reps, |rep| {
            let target = group_ids[rep as usize % group_ids.len()].clone();
            vault
                .move_to_group(ids[rep as usize].clone(), Some(target), T0 + 4)
                .unwrap()
        });
        let section: Vec<String> = vault
            .accounts(59)
            .unwrap()
            .into_iter()
            .filter(|account| account.group_id.as_deref() == Some(group_ids[2].as_str()))
            .map(|account| account.id)
            .rev()
            .collect();
        measure("reorder (one group)", &size, reps, |_| {
            vault
                .reorder(Some(group_ids[2].clone()), section.clone(), T0 + 5)
                .unwrap()
        });
        let reversed: Vec<String> = group_ids.iter().rev().cloned().collect();
        measure("reorder_groups", &size, reps, |_| {
            vault.reorder_groups(reversed.clone(), T0 + 6).unwrap()
        });
        measure("seal", &size, reps, |_| vault.seal().unwrap());
        let key = generate_data_key();
        let file = {
            let copy = VaultHandle::create(key.clone()).unwrap();
            let backup = vault.export_backup("correct horse".into()).unwrap();
            measure("export_backup (Argon2id)", &size, 3, |_| {
                vault.export_backup("correct horse".into()).unwrap()
            });
            measure("import_backup (Argon2id)", &size, 3, |_| {
                VaultHandle::create(generate_data_key())
                    .unwrap()
                    .import_backup(backup.clone(), "correct horse".into())
                    .unwrap()
            });
            copy.import_backup(backup, "correct horse".into()).unwrap();
            copy.seal().unwrap()
        };
        measure("open", &size, reps, |_| {
            VaultHandle::open(key.clone(), file.clone()).unwrap()
        });
        measure("account_uri", &size, reps, |rep| {
            vault.account_uri(ids[rep as usize].clone()).unwrap()
        });
        let doomed: Vec<String> = group_ids
            .iter()
            .skip(3)
            .take(reps as usize)
            .cloned()
            .collect();
        measure(
            "delete_group",
            &size,
            reps.min(doomed.len() as u32),
            |rep| {
                vault
                    .delete_group(doomed[rep as usize].clone(), T0 + 7)
                    .unwrap()
            },
        );

        // Another device's copy of the same size, with one group renamed,
        // as the remote file of a sync round.
        let (theirs, _, their_groups) = build(accounts, groups);
        theirs
            .rename_group(their_groups[0].clone(), "Theirs".into(), T0 + 9)
            .unwrap();
        let set = mfa_ffi::new_set_keys();
        let remote = mfa_ffi::RemoteFile {
            target: "00000000-0000-0000-0000-000000000001".into(),
            bytes: None,
        };
        let round = theirs.sync(vec![remote], set.sync.clone()).unwrap();
        let upload = round.uploads.into_iter().next().map(|u| u.bytes);
        measure("sync round (merge)", &size, reps.min(5), |_| {
            vault
                .sync(
                    vec![mfa_ffi::RemoteFile {
                        target: "00000000-0000-0000-0000-000000000001".into(),
                        bytes: upload.clone(),
                    }],
                    set.sync.clone(),
                )
                .unwrap()
        });
        println!();
    }

    passkeys();

    // An hour of the 1 Hz list refresh on an everyday vault: the heap must
    // end where it started.
    let (vault, _, _) = build(50, 5);
    let before = LIVE.load(Relaxed);
    let start = Instant::now();
    for tick in 0..3_600u64 {
        std::hint::black_box(vault.accounts(59 + tick * 1_000).unwrap());
        std::hint::black_box(vault.groups());
    }
    let after = LIVE.load(Relaxed);
    println!(
        "3600 ticks of accounts()+groups() at 50/5: {:.2?} total, live heap {} -> {} bytes ({})",
        start.elapsed(),
        before,
        after,
        if after == before {
            "no growth"
        } else {
            "GROWTH"
        }
    );
}

/// Two hundred passkeys, five per site, as the list and the credential
/// provider read them.
fn passkeys() {
    let vault = VaultHandle::create(generate_data_key()).unwrap();
    let credential = mfa_ffi::generate_credential_key();
    let mut last = Vec::new();
    measure("create_passkey", "200 passkeys", 200, |rep| {
        last = vault
            .create_passkey(
                mfa_ffi::PasskeyRequest {
                    rp_id: format!("site{}.example", rep / 5),
                    rp_name: None,
                    user_handle: rep.to_le_bytes().to_vec(),
                    user_name: format!("user{rep}"),
                    user_display_name: None,
                },
                credential.clone(),
                true,
                T0,
            )
            .unwrap()
            .credential_id;
    });
    measure("passkeys()", "200 passkeys", 50, |_| vault.passkeys());
    measure("passkeys_for", "200 passkeys", 50, |_| {
        vault.passkeys_for("site7.example".into())
    });
    measure("sign_passkey", "200 passkeys", 50, |_| {
        vault
            .sign_passkey(last.clone(), credential.clone(), vec![7; 32], true)
            .unwrap()
    });
    println!();
}
