//! Groups: named, collapsible sections of the account list, each with its own
//! order, that converge across devices by the same rule as accounts.

mod common;

use common::account;
use mfa_core::vault::{GroupSortMode, SortMode, Vault};
use mfa_core::{Error, Uuid};

const T0: i64 = 1_700_000_000_000;

fn order(vault: &Vault) -> Vec<Uuid> {
    vault.visible().iter().map(|entry| entry.id).collect()
}

fn group_names(vault: &Vault) -> Vec<String> {
    vault
        .groups()
        .iter()
        .map(|record| record.group.as_ref().unwrap().name.clone())
        .collect()
}

#[test]
fn ungrouped_accounts_come_first_then_each_group_in_its_order() {
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let home = vault.add_group("Home", T0).unwrap();
    let bank = vault.add_to(account("Bank", "a"), Some(home), T0).unwrap();
    let github = vault
        .add_to(account("GitHub", "a"), Some(work), T0)
        .unwrap();
    let loose = vault.add(account("Loose", "a"), T0);

    assert_eq!(order(&vault), vec![loose, github, bank]);
    assert_eq!(group_names(&vault), vec!["Work", "Home"]);
    assert_eq!(vault.group_of(vault.get(github).unwrap()), Some(work));
    assert_eq!(vault.group_of(vault.get(loose).unwrap()), None);
}

#[test]
fn a_group_needs_a_name_no_other_group_has_ignoring_case() {
    let mut vault = Vault::new();
    let work = vault.add_group("  Work  ", T0).unwrap();
    assert_eq!(group_names(&vault), vec!["Work"], "the name is trimmed");

    assert!(matches!(
        vault.add_group("   ", T0),
        Err(Error::EmptyGroupName)
    ));
    assert!(matches!(
        vault.add_group("work", T0),
        Err(Error::DuplicateGroupName)
    ));
    let home = vault.add_group("Home", T0).unwrap();
    assert!(matches!(
        vault.rename_group(home, "WORK", T0 + 1),
        Err(Error::DuplicateGroupName)
    ));
    assert_eq!(
        group_names(&vault),
        vec!["Work", "Home"],
        "refused, so unchanged"
    );

    // A group may change the case of its own name.
    vault.rename_group(work, "WORK", T0 + 2).unwrap();
    assert_eq!(group_names(&vault), vec!["WORK", "Home"]);
}

#[test]
fn renaming_a_group_leaves_its_accounts_untouched() {
    // A rename that rewrote every member would race with an edit to any one
    // of them on another device, and the loser would be left behind under
    // the old name. The accounts point at the group's id instead.
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let github = vault
        .add_to(account("GitHub", "a"), Some(work), T0)
        .unwrap();

    vault.rename_group(work, "Office", T0 + 5_000).unwrap();

    assert_eq!(vault.get(github).unwrap().updated_at, T0);
    assert_eq!(group_names(&vault), vec!["Office"]);
}

#[test]
fn deleting_a_group_keeps_every_account_untouched_and_lists_them_as_ungrouped() {
    // Untouched matters: stamping the members as modified would make them
    // newer than a delete another device made a moment earlier, and the
    // deleted account would come back. `deleting_a_group_never_removes_an_account`
    // in tests/properties.rs found exactly that.
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let loose = vault.add(account("Loose", "a"), T0);
    let first = vault.add_to(account("Zoom", "a"), Some(work), T0).unwrap();
    let second = vault.add_to(account("Apple", "a"), Some(work), T0).unwrap();

    vault.delete_group(work, T0 + 1_000).unwrap();

    assert_eq!(vault.len(), 3, "deleting a group deletes no account");
    assert!(vault.groups().is_empty());
    assert_eq!(order(&vault), vec![loose, first, second]);
    assert_eq!(vault.group_of(vault.get(first).unwrap()), None);
    assert_eq!(vault.get(first).unwrap().updated_at, T0);
    assert!(matches!(
        vault.delete_group(work, T0 + 2_000),
        Err(Error::NoSuchGroup)
    ));
}

#[test]
fn each_group_orders_its_own_accounts() {
    let mut vault = Vault::new();
    let by_hand = vault.add_group("By hand", T0).unwrap();
    let by_issuer = vault.add_group("By issuer", T0).unwrap();
    let zoom = vault
        .add_to(account("Zoom", "a"), Some(by_hand), T0)
        .unwrap();
    let apple = vault
        .add_to(account("Apple", "a"), Some(by_hand), T0)
        .unwrap();
    let yahoo = vault
        .add_to(account("Yahoo", "a"), Some(by_issuer), T0)
        .unwrap();
    let bank = vault
        .add_to(account("Bank", "a"), Some(by_issuer), T0)
        .unwrap();

    vault
        .set_group_sort(by_issuer, SortMode::IssuerAsc, T0 + 1)
        .unwrap();

    assert_eq!(order(&vault), vec![zoom, apple, bank, yahoo]);
}

#[test]
fn dragging_inside_one_group_leaves_the_other_sections_alone() {
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let loose_a = vault.add(account("A", "a"), T0);
    let loose_b = vault.add(account("B", "b"), T0);
    let one = vault.add_to(account("One", "a"), Some(work), T0).unwrap();
    let two = vault.add_to(account("Two", "a"), Some(work), T0).unwrap();

    vault.reorder(Some(work), &[two, one], T0 + 1_000);

    assert_eq!(order(&vault), vec![loose_a, loose_b, two, one]);
    assert_eq!(vault.get(loose_a).unwrap().updated_at, T0, "not stamped");
    assert_eq!(vault.get(loose_b).unwrap().updated_at, T0, "not stamped");

    // An id from another section in the list is ignored, not pulled in.
    vault.reorder(None, &[one, loose_b, loose_a], T0 + 2_000);
    assert_eq!(order(&vault), vec![loose_b, loose_a, two, one]);
    assert_eq!(vault.group_of(vault.get(one).unwrap()), Some(work));
}

#[test]
fn groups_are_ordered_by_hand_or_by_name() {
    let mut vault = Vault::new();
    let zeta = vault.add_group("zeta", T0).unwrap();
    let alpha = vault.add_group("Alpha", T0).unwrap();
    let mid = vault.add_group("Mid", T0).unwrap();

    vault.reorder_groups(&[mid, zeta, alpha], T0 + 1);
    assert_eq!(group_names(&vault), vec!["Mid", "zeta", "Alpha"]);

    let mut settings = vault.settings.clone();
    settings.group_sort = GroupSortMode::NameAsc;
    vault.set_settings(settings, T0 + 2);
    assert_eq!(group_names(&vault), vec!["Alpha", "Mid", "zeta"]);
}

#[test]
fn moving_an_account_puts_it_at_the_end_of_the_target_group() {
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let inside = vault
        .add_to(account("Inside", "a"), Some(work), T0)
        .unwrap();
    let mover = vault.add(account("Mover", "a"), T0);

    vault.move_to_group(mover, Some(work), T0 + 1_000).unwrap();
    assert_eq!(order(&vault), vec![inside, mover]);
    assert_eq!(vault.get(mover).unwrap().updated_at, T0 + 1_000);

    // Moving to where it already is changes nothing.
    vault.move_to_group(mover, Some(work), T0 + 2_000).unwrap();
    assert_eq!(vault.get(mover).unwrap().updated_at, T0 + 1_000);

    vault.move_to_group(mover, None, T0 + 3_000).unwrap();
    assert_eq!(vault.group_of(vault.get(mover).unwrap()), None);
}

#[test]
fn a_group_that_does_not_exist_is_refused_and_changes_nothing() {
    let mut vault = Vault::new();
    let id = vault.add(account("GitHub", "a"), T0);
    let before = vault.clone();
    let nowhere = Uuid::from_u128(7);

    assert!(matches!(
        vault.move_to_group(id, Some(nowhere), T0 + 1),
        Err(Error::NoSuchGroup)
    ));
    assert!(matches!(
        vault.add_to(account("New", "a"), Some(nowhere), T0 + 1),
        Err(Error::NoSuchGroup)
    ));
    assert!(matches!(
        vault.rename_group(nowhere, "x", T0 + 1),
        Err(Error::NoSuchGroup)
    ));
    assert!(matches!(
        vault.set_group_sort(nowhere, SortMode::IssuerAsc, T0 + 1),
        Err(Error::NoSuchGroup)
    ));
    assert_eq!(vault, before);
}

#[test]
fn adding_a_duplicate_into_a_group_leaves_the_existing_account_where_it_is() {
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    let existing = vault.add(account("GitHub", "a"), T0);

    let again = vault
        .add_to(account("GitHub", "a"), Some(work), T0 + 1)
        .unwrap();

    assert_eq!(again, existing);
    assert_eq!(vault.group_of(vault.get(existing).unwrap()), None);
}

#[test]
fn an_account_moved_into_a_group_deleted_elsewhere_shows_as_ungrouped() {
    // One device deletes the group while another, unaware, moves an account
    // into it. Both edits survive the merge: the group stays deleted and the
    // account stays, listed with the ungrouped ones.
    let mut base = Vault::new();
    let work = base.add_group("Work", T0).unwrap();
    let github = base.add(account("GitHub", "a"), T0);

    let mut deleting = base.clone();
    deleting.delete_group(work, T0 + 1_000).unwrap();
    let mut moving = base;
    moving
        .move_to_group(github, Some(work), T0 + 2_000)
        .unwrap();

    let mut one = deleting.clone();
    one.merge(moving.clone());
    let mut other = moving;
    other.merge(deleting);

    for vault in [&one, &other] {
        assert!(vault.groups().is_empty());
        assert_eq!(vault.len(), 1);
        assert_eq!(vault.group_of(vault.get(github).unwrap()), None);
        assert_eq!(order(vault), vec![github]);
    }
    assert_eq!(one.to_bytes().unwrap(), other.to_bytes().unwrap());
}

#[test]
fn a_group_made_on_one_device_arrives_on_the_other_with_its_accounts() {
    let mut a = Vault::new();
    let b = a.clone();
    let work = a.add_group("Work", T0).unwrap();
    let github = a.add_to(account("GitHub", "a"), Some(work), T0).unwrap();

    let mut merged = b;
    let report = merged.merge(a);

    assert!(report.changed);
    assert_eq!(group_names(&merged), vec!["Work"]);
    assert_eq!(merged.group_of(merged.get(github).unwrap()), Some(work));
}

#[test]
fn renaming_a_group_is_a_change_a_merge_reports() {
    let mut a = Vault::new();
    let work = a.add_group("Work", T0).unwrap();
    let mut b = a.clone();
    b.rename_group(work, "Office", T0 + 1).unwrap();

    let report = a.merge(b);
    assert!(
        report.changed,
        "a sync would otherwise never write the rename"
    );
    assert_eq!(group_names(&a), vec!["Office"]);
}

#[test]
fn a_format_1_vault_opens_and_is_written_back_as_the_current_format() {
    let old = br#"{"format":1,"entries":[]}"#;
    let vault = Vault::from_bytes(old).unwrap();
    let written = String::from_utf8(vault.to_bytes().unwrap()).unwrap();
    assert!(
        written.starts_with(r#"{"format":2,"#),
        "a build that reads only format 1 must refuse this file: {written}"
    );
}

#[test]
fn a_document_with_a_contradictory_group_is_rejected() {
    let live_without_body =
        br#"{"format":2,"entries":[],"groups":[{"id":"6ba7b810-9dad-11d1-80b4-00c04fd430c8","updated_at":1}]}"#;
    assert!(matches!(
        Vault::from_bytes(live_without_body).unwrap_err(),
        Error::MalformedVault
    ));

    let group =
        r#"{"id":"6ba7b810-9dad-11d1-80b4-00c04fd430c8","updated_at":1,"group":{"name":"Work"}}"#;
    let twice = format!(r#"{{"format":2,"entries":[],"groups":[{group},{group}]}}"#);
    assert!(matches!(
        Vault::from_bytes(twice.as_bytes()).unwrap_err(),
        Error::MalformedVault
    ));

    let once = format!(r#"{{"format":2,"entries":[],"groups":[{group}]}}"#);
    assert_eq!(
        Vault::from_bytes(once.as_bytes()).unwrap().groups().len(),
        1
    );
}

#[test]
fn an_old_group_tombstone_is_pruned_like_any_other() {
    let mut vault = Vault::new();
    let work = vault.add_group("Work", T0).unwrap();
    vault.delete_group(work, T0).unwrap();

    assert_eq!(vault.prune_tombstones(T0 + 10, 100), 0, "too recent");
    assert_eq!(vault.prune_tombstones(T0 + 1_000, 100), 1);
    assert!(vault.groups.is_empty());
}
