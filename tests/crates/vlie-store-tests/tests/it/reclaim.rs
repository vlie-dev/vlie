// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the reclaim pass removes, and what it leaves.

use std::time::Duration;

use rustc_hash::FxHashSet;
use vlie_store::{CheckoutId, Keying, StoreError, Table, content_key, path_key};

use crate::support::{DAY, LONG, Shared, file, now_ms, payload, raw, retire};

const MINUTE: Duration = Duration::from_secs(60);

fn touch_key(content: &[u8; 16]) -> Vec<u8> {
    [&b"touch:"[..], content].concat()
}

/// A time record `age` ago.
fn ago(age: Duration) -> [u8; 8] {
    (now_ms() - u64::try_from(age.as_millis()).unwrap()).to_le_bytes()
}

/// An entry goes only when no checkout references it and its content was
/// given up longer ago than the limit.
#[test]
fn reclaim_removes_only_old_entries_no_checkout_references() {
    let mut shared = Shared::new();
    let (main, linked) = (shared.checkout("main"), shared.checkout("linked"));
    let (old, new, other) = (file("A.java", 1), file("A.java", 2), file("B.java", 3));
    shared.put_all(&[old, new, other]);
    let store = shared.store();
    store.reference_exactly(&main, &[old, other]).unwrap();
    store.reference_exactly(&linked, &[old, other]).unwrap();

    // One worktree edits the file: the other still holds the old text.
    store.reference_exactly(&main, &[new, other]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(shared.holds(old), [true, true]);

    // Both have edited it, but only just.
    store.reference_exactly(&linked, &[new, other]).unwrap();
    assert_eq!(store.reclaim(DAY).unwrap(), 0);
    assert_eq!(shared.holds(old), [true, true]);

    shared.age(2 * DAY);
    let store = shared.store();
    assert_eq!(store.reclaim(3 * DAY).unwrap(), 0);
    assert_eq!(store.reclaim(DAY).unwrap(), 2);
    assert_eq!(shared.holds(old), [false, false]);
    assert_eq!(shared.holds(new), [true, true]);
    assert_eq!(shared.holds(other), [true, true]);
}

/// The limit counts from the last touch: an age of exactly the limit is past
/// it, a shorter one isn't, and a touch ahead of the clock has no age.
#[test]
fn the_limit_counts_from_the_last_touch() {
    let mut shared = Shared::new();
    let [due, young, ahead] = [1, 2, 3].map(|n| file(&format!("{n}.java"), n));
    shared.put_all(&[due, young, ahead]);
    shared.edit(|records| {
        records.put("meta", &touch_key(&due.content), &ago(DAY));
        records.put("meta", &touch_key(&young.content), &ago(DAY - MINUTE));
        let later = (now_ms() + 3_600_000).to_le_bytes();
        records.put("meta", &touch_key(&ahead.content), &later);
    });
    assert_eq!(shared.store().reclaim(DAY).unwrap(), 2);
    assert_eq!(shared.holds(due), [false, false]);
    assert_eq!(shared.holds(young), [true, true]);
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 2);
    assert_eq!(shared.holds(young), [false, false]);
    assert_eq!(shared.holds(ahead), [true, true]);
    shared.edit(|records| {
        let left = records.entries("meta", b"touch:");
        assert_eq!(left.len(), 1, "a record goes with its entries");
        assert_eq!(left[0].0, touch_key(&ahead.content));
    });
}

/// A deleted worktree gives up its references as of its last use, and
/// never those another worktree shares.
#[test]
fn a_deleted_checkout_gives_up_its_references() {
    let mut shared = Shared::new();
    let (main, linked) = (shared.checkout("main"), shared.checkout("linked"));
    let (common, own) = (file("A.java", 1), file("B.java", 2));
    shared.put_all(&[common, own]);
    let store = shared.store();
    store.reference_exactly(&main, &[common]).unwrap();
    store.reference_exactly(&linked, &[common, own]).unwrap();
    shared.age(2 * DAY);
    assert_eq!(shared.store().reclaim(DAY).unwrap(), 0, "both still exist");

    std::fs::remove_dir(linked.root()).unwrap();
    assert_eq!(shared.store().reclaim(3 * DAY).unwrap(), 0);
    assert_eq!(shared.store().reclaim(DAY).unwrap(), 2);
    assert_eq!(shared.holds(own), [false, false]);
    assert_eq!(shared.holds(common), [true, true]);
    shared.edit(|records| {
        let left = records.entries("meta", b"checkout:");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, [&b"checkout:"[..], &main.id()].concat());
        let held = records.entries("meta", b"ref:");
        assert!(held.iter().all(|(key, _)| key[4..20] == main.id()));
    });
}

/// Two checkout IDs can share their first byte without sharing ownership.
#[test]
fn retiring_claims_distinguishes_checkout_ids_with_the_same_prefix() {
    let kept: CheckoutId = [15; 16];
    let mut dropped = kept;
    dropped[15] = 16;
    let claims = [kept, dropped];
    let holders = FxHashSet::from_iter([kept]);

    assert_eq!(
        retire(claims.as_flattened(), &holders).unwrap(),
        Some(kept.to_vec())
    );
}

/// A renamed file keeps its content entry, which the new path shares, and
/// loses the entry of the old path.
#[test]
fn a_rename_gives_up_only_the_path_entry() {
    let shared = Shared::new();
    let main = shared.checkout("main");
    let (before, after) = (file("A.java", 1), file("B.java", 1));
    shared.put_all(&[before, after]);
    shared.store().reference_exactly(&main, &[before]).unwrap();
    shared.store().reference_exactly(&main, &[after]).unwrap();
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(shared.holds(before), [true, false]);
    assert_eq!(shared.holds(after), [true, true]);
}

/// An entry a killed run wrote without a reference counts from the first
/// pass that finds it, so no pass removes an entry of unknown age. A time
/// that can't be read is no time.
#[test]
fn an_entry_without_a_time_survives_the_pass_that_finds_it() {
    for time in [None, Some(&b"short"[..])] {
        let mut shared = Shared::new();
        let orphan = file("A.java", 1);
        shared.put(orphan);
        if let Some(time) = time {
            shared.edit(|records| records.put("meta", &touch_key(&orphan.content), time));
        }
        let begun = now_ms();
        assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 0);
        assert_eq!(shared.holds(orphan), [true, true]);
        shared.edit(|records| {
            let started = records.number(&touch_key(&orphan.content)).unwrap();
            assert!((begun..=now_ms()).contains(&started));
        });
        assert_eq!(shared.store().reclaim(DAY).unwrap(), 0, "the wait began");
        assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 2);
    }
}

/// Builds with other value formats key a file alike, so the pass covers the
/// entries of every version. Only tables keyed by a file take part.
#[test]
fn reclaim_covers_every_version_of_the_tables_keyed_by_a_file() {
    let mut shared = Shared::new();
    let old = file("A.java", 1);
    let content = content_key(&old.content, 1);
    let path = path_key(&old.identity, &old.content);
    shared.edit(|records| {
        records.put("meta", &touch_key(&old.content), &ago(DAY));
        for table in Table::ALL {
            let key: &[u8] = match table.keying() {
                Keying::Content => &content,
                Keying::Path => &path,
                // Shaped as if it named the old file.
                Keying::Other => &path,
            };
            for version in [0, 7] {
                let key = raw::versioned(version, key);
                records.put(table.name(), &key, &raw::framed(b"value"));
            }
        }
    });
    assert_eq!(shared.store().reclaim(DAY).unwrap(), 16);
    shared.edit(|records| {
        for table in Table::ALL {
            let left = records.entries(table.name(), b"").len();
            let kept = table.keying() == Keying::Other;
            assert_eq!(left, if kept { 2 } else { 0 }, "{table:?}");
        }
    });
}

/// A key too short to name a content tells nothing about its use, so the
/// entry stays.
#[test]
fn an_entry_whose_key_names_no_content_stays() {
    let mut shared = Shared::new();
    shared.edit(|records| {
        for key in [&b""[..], b"ver", &[0; 4], &[0; 4 + 15]] {
            if !key.is_empty() {
                records.put("usage", key, &raw::framed(b"odd"));
            }
        }
    });
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(shared.store().reclaim(Duration::ZERO).unwrap(), 0);
    shared.edit(|records| assert_eq!(records.entries("usage", b"").len(), 3));
}

/// A complete pass records when it began and releases its own claim, if
/// scheduled.
#[test]
fn a_complete_pass_records_its_start() {
    for scheduled in [false, true] {
        let mut shared = Shared::new();
        let begun = now_ms();
        if scheduled {
            shared.store().reclaim_if_due().unwrap();
        } else {
            shared.store().reclaim(LONG).unwrap();
        }
        shared.edit(|records| {
            let started = records.number(b"reclaimed").unwrap();
            assert!((begun..=now_ms()).contains(&started));
            assert_eq!(records.get("meta", b"reclaiming"), None);
        });
    }
}

/// A value that stays because one checkout holds its file loses the parts of
/// the checkouts that gave the content up, once that is longer ago than the
/// limit.
#[test]
fn reclaim_retires_the_claims_of_checkouts_that_gave_a_content_up() {
    let shared = Shared::new();
    let (main, linked) = (shared.checkout("main"), shared.checkout("linked"));
    let (old, new) = (file("A.java", 1), file("A.java", 2));
    let claims = [main.id(), linked.id()];
    assert_ne!(claims[0], claims[1]);
    let store = shared.store();
    store.retire_claims_with(Table::Usage, retire);
    let key = path_key(&old.identity, &old.content);
    store
        .write(|w| w.put_raw(Table::Usage, &key, claims.as_flattened()))
        .unwrap();
    let stored = || payload(store, Table::Usage, &key);
    store.reference_exactly(&main, &[old]).unwrap();
    store.reference_exactly(&linked, &[old]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(stored(), Some(claims.as_flattened().to_vec()));

    store.reference_exactly(&linked, &[new]).unwrap();
    store.reclaim(DAY).unwrap();
    assert_eq!(
        stored(),
        Some(claims.as_flattened().to_vec()),
        "only just given up"
    );
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(stored(), Some(claims[0].to_vec()));

    // Another version's value is in a format this build can't read.
    store.use_table_version(Table::Usage, 7).unwrap();
    store.reference_exactly(&linked, &[old]).unwrap();
    store.reference_exactly(&main, &[]).unwrap();
    store.reclaim(Duration::ZERO).unwrap();
    store.use_table_version(Table::Usage, 0).unwrap();
    assert_eq!(stored(), Some(claims[0].to_vec()));
    assert_eq!(
        store.reclaim(Duration::ZERO).unwrap(),
        1,
        "no claim is left"
    );
    assert_eq!(stored(), None);
}

/// A table without a function for its claims records none, so its values stay
/// whole.
#[test]
fn a_table_without_claims_keeps_its_values_whole() {
    let shared = Shared::new();
    let main = shared.checkout("main");
    let held = file("A.java", 1);
    let key = path_key(&held.identity, &held.content);
    let store = shared.store();
    store.retire_claims_with(Table::Usage, retire);
    let mut strangers = main.id();
    strangers[15] = strangers[15].wrapping_add(1);
    store
        .write(|w| {
            w.put_raw(Table::Usage, &key, &strangers)?;
            w.put_raw(Table::TypeIndex, &key, &strangers)
        })
        .unwrap();
    store.reference_exactly(&main, &[held]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(payload(store, Table::Usage, &key), None);
    assert_eq!(
        payload(store, Table::TypeIndex, &key),
        Some(strangers.to_vec())
    );
}

/// The first function given for a table stays, as every opening of the store
/// names the same one.
#[test]
fn a_table_keeps_the_first_function_for_its_claims() {
    let shared = Shared::new();
    let main = shared.checkout("main");
    let held = file("A.java", 1);
    let key = path_key(&held.identity, &held.content);
    let store = shared.store();
    store.retire_claims_with(Table::Usage, |_, _| Ok(None));
    store.retire_claims_with(Table::Usage, retire);
    let claim = main.id();
    store
        .write(|w| w.put_raw(Table::Usage, &key, &claim))
        .unwrap();
    store.reference_exactly(&main, &[held]).unwrap();
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 1);
}

/// A record that can't be read names no checkout to ask about, a reference
/// without a whole content can't be given up, and a value that fails its
/// checksum has no claims. Each fails the pass and sets the store aside,
/// instead of being skipped for ever or tried again and again.
#[test]
fn malformed_records_fail_the_pass_as_corrupt() {
    type Damage = fn(&mut raw::Records, [u8; 16]);
    let held = file("A.java", 1);
    let cases: [(&str, &str, Damage); 5] = [
        ("a short checkout key", "meta", |records, _| {
            let record = [&ago(DAY)[..], b"/nowhere"].concat();
            records.put("meta", b"checkout:short", &record);
        }),
        ("a checkout without a time", "meta", |records, id| {
            records.put("meta", &[&b"checkout:"[..], &id].concat(), b"short");
        }),
        ("a short content", "meta", |records, id| {
            let gone = [&ago(DAY)[..], b"/nowhere/at/all"].concat();
            records.put("meta", &[&b"checkout:"[..], &id].concat(), &gone);
            for file in 0u8..4 {
                let key = [&b"ref:"[..], &id, &[file; 16]].concat();
                records.put("meta", &key, b"short");
            }
        }),
        ("a short file", "meta", |records, id| {
            let gone = [&ago(DAY)[..], b"/nowhere/at/all"].concat();
            records.put("meta", &[&b"checkout:"[..], &id].concat(), &gone);
            records.put("meta", &[&b"ref:"[..], &id, b"odd"].concat(), &[1; 16]);
        }),
        ("a value with a wrong checksum", "usage", |records, _| {
            let held = file("A.java", 1);
            let key = path_key(&held.identity, &held.content);
            records.put("usage", &raw::versioned(0, &key), b"checksumvalue");
            records.put("meta", &touch_key(&held.content), &ago(DAY));
        }),
    ];
    for (name, table, damage) in cases {
        let mut shared = Shared::new();
        let main = shared.checkout("main");
        shared.store().reference_exactly(&main, &[held]).unwrap();
        shared.edit(|records| damage(records, main.id()));
        let store = shared.store();
        store.retire_claims_with(Table::Usage, retire);
        let failed = store.reclaim(Duration::ZERO);
        assert!(
            matches!(&failed, Err(StoreError::Corrupt { table: found }) if *found == table),
            "{name}: {failed:?}"
        );
        assert!(store.is_corrupt(), "{name}");
    }
}

/// The pass leaves the entries of what some checkout holds, of what was
/// touched within the limit and of what it finds without a time, and removes
/// the others, for any mix of them and any size of a step.
#[test]
fn random_mixes_leave_the_entries_in_use() {
    use crate::support::{Random, numbered_file, small};

    let mut random = Random(0x6223);
    for batch in [1, 3, 4096] {
        let mut shared = Shared::within(vlie_store::StoreOptions {
            reclaim_batch: batch,
            ..small()
        });
        let main = shared.checkout("main");
        let files: Vec<_> = (0..40).map(numbered_file).collect();
        let uses: Vec<_> = files.iter().map(|_| random.below(4)).collect();
        let used = |wanted: usize| {
            files
                .iter()
                .zip(&uses)
                .filter(move |(_, found)| **found == wanted)
                .map(|(file, _)| *file)
        };
        let (held, old) = (0, 1);
        shared.put_all(&files);
        let held: Vec<_> = used(held).collect();
        shared.store().reference_exactly(&main, &held).unwrap();
        shared.edit(|records| {
            // Held content of any age stays.
            for file in held.iter().copied().chain(used(old)) {
                records.put("meta", &touch_key(&file.content), &ago(DAY));
            }
            for file in used(2) {
                records.put("meta", &touch_key(&file.content), &ago(MINUTE));
            }
        });
        let removed = shared.store().reclaim(DAY).unwrap();
        assert_eq!(removed, 2 * used(old).count(), "steps of {batch}");
        for (file, found) in files.iter().zip(&uses) {
            assert_eq!(shared.holds(*file), [*found != old; 2], "steps of {batch}");
        }
        assert_eq!(shared.store().reclaim(DAY).unwrap(), 0);
    }
}
