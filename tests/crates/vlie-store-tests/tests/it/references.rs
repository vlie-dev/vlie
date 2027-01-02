// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The references checkouts record, and who holds a file by them.

use std::sync::Barrier;
use std::sync::atomic::Ordering;
use std::time::Duration;

use rustc_hash::FxHashSet;
use vlie_store::{Checkout, FileReference, StoreError, path_identity};

use crate::support::{Random, Shared, events, file, now_ms, raw};

fn checkout_key(checkout: &Checkout) -> Vec<u8> {
    [&b"checkout:"[..], &checkout.id()].concat()
}

fn reference_key(checkout: &Checkout, file: &FileReference) -> Vec<u8> {
    [&b"ref:"[..], &checkout.id(), &file.identity].concat()
}

fn holder_key(checkout: &Checkout, file: &FileReference) -> Vec<u8> {
    [&b"cref:"[..], &file.content, &file.identity, &checkout.id()].concat()
}

fn touch_key(file: &FileReference) -> Vec<u8> {
    [&b"touch:"[..], &file.content].concat()
}

fn holders(shared: &Shared, file: &FileReference) -> FxHashSet<[u8; 16]> {
    shared.store().write(|w| w.holders(file)).unwrap()
}

#[test]
fn a_checkout_is_named_by_its_directory() {
    let shared = Shared::new();
    let main = shared.checkout("main");
    assert_eq!(main, Checkout::new(main.root()));
    assert_ne!(main.id(), shared.checkout("linked").id());
    let digest = xxhash_rust::xxh3::xxh3_128(main.root().as_os_str().as_encoded_bytes());
    assert_eq!(main.id(), digest.to_be_bytes(), "every build agrees on it");
}

/// An update of one file leaves what the checkout holds of the others.
#[test]
fn updating_some_files_keeps_the_references_of_the_rest() {
    let shared = Shared::new();
    let store = shared.store();
    let main = shared.checkout("main");
    let (a, b, edited) = (file("A.java", 1), file("B.java", 2), file("A.java", 3));
    store.reference_exactly(&main, &[a, b]).unwrap();
    assert!(!store.holds_all(&main, &[edited, b]).unwrap());
    store.write(|w| w.reference(&main, &[edited])).unwrap();
    assert!(store.holds_all(&main, &[edited, b]).unwrap());
    assert!(!store.holds_all(&main, &[a]).unwrap());
    assert_eq!(holders(&shared, &b), FxHashSet::from_iter([main.id()]));
    assert!(holders(&shared, &a).is_empty());
}

#[test]
fn a_checkout_holds_all_of_no_files_and_nothing_of_another_checkout() {
    let shared = Shared::new();
    let store = shared.store();
    let (main, linked) = (shared.checkout("main"), shared.checkout("linked"));
    let (a, b) = (file("A.java", 1), file("B.java", 2));
    store.reference_exactly(&main, &[a]).unwrap();
    assert!(store.holds_all(&main, &[]).unwrap());
    assert!(store.holds_all(&linked, &[]).unwrap());
    assert!(!store.holds_all(&linked, &[a]).unwrap());
    assert!(!store.holds_all(&main, &[a, b]).unwrap());
    // The same path with the same text in another source root.
    let elsewhere = FileReference {
        identity: path_identity(Some(("lib", "main")), "A.java"),
        ..a
    };
    assert!(!store.holds_all(&main, &[elsewhere]).unwrap());
}

/// A holder of a file is a checkout that has this text at this path. The same
/// text elsewhere, or another text there, isn't the file.
#[test]
fn the_holders_of_a_file_have_its_text_at_its_path() {
    let shared = Shared::new();
    let store = shared.store();
    let names = ["both", "text", "path", "gone"];
    let [both, text, path, gone] = names.map(|name| shared.checkout(name));
    let wanted = file("A.java", 1);
    store.reference_exactly(&both, &[wanted]).unwrap();
    store
        .reference_exactly(&text, &[file("B.java", 1)])
        .unwrap();
    store
        .reference_exactly(&path, &[file("A.java", 2)])
        .unwrap();
    store.reference_exactly(&gone, &[wanted]).unwrap();
    assert_eq!(
        holders(&shared, &wanted),
        FxHashSet::from_iter([both.id(), gone.id()])
    );
    store.reference_exactly(&gone, &[]).unwrap();
    assert_eq!(holders(&shared, &wanted), FxHashSet::from_iter([both.id()]));
}

/// The records of both directions, the time of the checkout and that of each
/// content that changed hands agree after every change.
#[test]
fn a_replacement_records_what_was_taken_up_and_given_up() {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    let (kept, old, new) = (file("A.java", 1), file("B.java", 2), file("B.java", 3));
    shared
        .store()
        .reference_exactly(&main, &[kept, old])
        .unwrap();
    shared.edit(|records| {
        for key in [touch_key(&kept), touch_key(&old)] {
            assert!(now_ms() - records.number(&key).unwrap() < 60_000);
            records.put("meta", &key, &5u64.to_le_bytes());
        }
    });
    let before = now_ms();
    shared
        .store()
        .reference_exactly(&main, &[kept, new])
        .unwrap();
    shared.edit(|records| {
        let seen = records.get("meta", &checkout_key(&main)).unwrap();
        let (time, root) = seen.split_first_chunk().unwrap();
        assert!(u64::from_le_bytes(*time) >= before);
        assert_eq!(root, main.root().as_os_str().as_encoded_bytes());

        let content = |file| records.get("meta", &reference_key(&main, file));
        assert_eq!(content(&kept).unwrap(), kept.content);
        assert_eq!(content(&new).unwrap(), new.content);
        assert_eq!(records.entries("meta", b"ref:").len(), 2);

        let held: Vec<_> = records.entries("meta", b"cref:");
        let mut expected = [holder_key(&main, &kept), holder_key(&main, &new)];
        expected.sort();
        assert_eq!(held, expected.map(|key| (key, Vec::new())));

        assert_eq!(records.number(&touch_key(&kept)), Some(5), "it stayed");
        assert!(
            records.number(&touch_key(&old)).unwrap() >= before,
            "given up"
        );
        assert!(
            records.number(&touch_key(&new)).unwrap() >= before,
            "taken up"
        );
    });
}

/// A content touched by a peer whose clock is ahead keeps the later time.
#[test]
fn a_touch_never_moves_a_time_back() {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    let a = file("A.java", 1);
    let ahead = now_ms() + 3_600_000;
    shared.edit(|records| records.put("meta", &touch_key(&a), &ahead.to_le_bytes()));
    shared.store().reference_exactly(&main, &[a]).unwrap();
    shared.edit(|records| assert_eq!(records.number(&touch_key(&a)), Some(ahead)));
}

/// How many writes `replace` makes.
fn writes(replace: impl FnOnce()) -> bool {
    let (_watch, wait) = events::observe("vlie_store::writer", "wait_ms");
    replace();
    wait.load(Ordering::Relaxed) != u64::MAX
}

/// A workspace loaded unchanged within the hour writes nothing. Its time is
/// written again when an hour passed, or when it lies ahead because the clock
/// was set back.
#[test]
fn an_unchanged_replacement_writes_only_to_keep_its_time_current() {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    let files = [file("A.java", 1), file("B.java", 2)];
    let load = |shared: &Shared, files: &[FileReference]| {
        writes(|| shared.store().reference_exactly(&main, files).unwrap())
    };
    assert!(load(&shared, &files));
    assert!(!load(&shared, &files));
    assert!(!load(&shared, &[files[1], files[0], files[1]]), "as a set");

    let minute = Duration::from_secs(60);
    shared.age(55 * minute);
    assert!(!load(&shared, &files));
    shared.age(5 * minute);
    assert!(load(&shared, &files));
    assert!(!load(&shared, &files));

    shared.edit(|records| {
        let mut ahead = records.get("meta", &checkout_key(&main)).unwrap();
        ahead[..8].copy_from_slice(&(now_ms() + 3_600_000).to_le_bytes());
        records.put("meta", &checkout_key(&main), &ahead);
    });
    assert!(load(&shared, &files));
    assert!(!load(&shared, &files));

    // Each kind of change alone is one.
    assert!(
        load(&shared, &[files[0], file("B.java", 3)]),
        "another text"
    );
    assert!(load(&shared, &[files[0]]), "a file less");
    assert!(load(&shared, &files), "a file more");
}

/// A checkout that holds no file is known to the store all the same.
#[test]
fn an_empty_checkout_is_recorded() {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    shared.store().reference_exactly(&main, &[]).unwrap();
    shared.edit(|records| {
        assert!(records.get("meta", &checkout_key(&main)).is_some());
        assert_eq!(records.entries("meta", b"ref:"), []);
    });
}

/// Taking a file up again restores a holder record that went missing, so the
/// two directions can't drift apart for good.
#[test]
fn a_missing_holder_record_is_written_again() {
    let mut shared = Shared::new();
    let main = shared.checkout("main");
    let a = file("A.java", 1);
    shared.store().reference_exactly(&main, &[a]).unwrap();
    shared.edit(|records| assert!(records.delete("meta", &holder_key(&main, &a))));
    assert!(holders(&shared, &a).is_empty());
    shared.store().write(|w| w.reference(&main, &[a])).unwrap();
    assert_eq!(holders(&shared, &a), FxHashSet::from_iter([main.id()]));
}

/// Two replacements of one checkout's files at once leave the set one of
/// them asked for, never the union of both.
#[test]
fn concurrent_replacements_leave_one_requested_set() {
    let shared = Shared::within(vlie_store::StoreOptions {
        writer_wait: crate::support::LONG,
        ..crate::support::small()
    });
    let store = shared.store();
    let main = shared.checkout("main");
    let [a, b, c] = [1, 2, 3].map(|n| file(&format!("{n}.java"), n));
    let start = Barrier::new(2);
    for round in 0..50 {
        store.reference_exactly(&main, &[a]).unwrap();
        std::thread::scope(|scope| {
            for wanted in [[a, b], [a, c]] {
                let (main, start) = (&main, &start);
                scope.spawn(move || {
                    start.wait();
                    store.reference_exactly(main, &wanted).unwrap();
                });
            }
        });
        let held = [a, b, c].map(|file| store.holds_all(&main, &[file]).unwrap());
        assert!(
            held == [true, true, false] || held == [true, false, true],
            "round {round}: {held:?}"
        );
    }
}

/// A record of the wrong length names no content or no checkout. Each use
/// that needs it fails and sets the store aside.
#[test]
fn malformed_reference_records_fail_as_corrupt() {
    let a = file("A.java", 1);
    let corrupt = |mut shared: Shared, damage: &dyn Fn(&mut raw::Records, &Checkout)| {
        let main = shared.checkout("main");
        shared.store().reference_exactly(&main, &[a]).unwrap();
        shared.edit(|records| damage(records, &main));
        (shared, main)
    };

    let (shared, main) = corrupt(Shared::new(), &|records, main| {
        records.put("meta", &reference_key(main, &a), b"short");
    });
    let store = shared.store();
    assert!(!store.holds_all(&main, &[a]).unwrap());
    for files in [&[a][..], &[]] {
        let refused = store.reference_exactly(&main, files);
        assert!(matches!(refused, Err(StoreError::Corrupt { .. })));
    }
    assert!(store.is_corrupt());

    for length in [47, 49] {
        let (shared, _) = corrupt(Shared::new(), &|records, main| {
            let mut key = holder_key(main, &a);
            key.resize(5 + length, 0);
            records.put("meta", &key, b"");
        });
        let refused = shared.store().write(|w| w.holders(&a));
        assert!(matches!(
            refused,
            Err(StoreError::Corrupt { table: "meta" })
        ));
        assert!(shared.store().is_corrupt(), "a key of {length} bytes");
    }
}

/// The store answers as a map from checkout and path to content would, after
/// any sequence of replacements and updates.
#[test]
fn random_changes_leave_the_references_of_a_map() {
    use std::collections::BTreeMap;

    let shared = Shared::new();
    let store = shared.store();
    let checkouts = ["a", "b", "c"].map(|name| shared.checkout(name));
    let mut expected: [BTreeMap<u8, u8>; 3] = Default::default();
    let mut random = Random(0x6223);
    let text = |path: u8, content: u8| file(&format!("{path}.java"), content);
    for step in 0..60 {
        let slot = random.below(3);
        let mut change = BTreeMap::new();
        for _ in 0..random.below(4) {
            let path = u8::try_from(random.below(4)).unwrap();
            change.insert(path, u8::try_from(random.below(3)).unwrap());
        }
        let files: Vec<_> = change.iter().map(|(p, c)| text(*p, *c)).collect();
        if random.below(2) == 0 {
            store.reference_exactly(&checkouts[slot], &files).unwrap();
            expected[slot].clear();
        } else {
            store
                .write(|w| w.reference(&checkouts[slot], &files))
                .unwrap();
        }
        expected[slot].extend(change);
        for path in 0..4 {
            for content in 0..3 {
                let file = text(path, content);
                let mut holding = FxHashSet::default();
                for (checkout, held) in checkouts.iter().zip(&expected) {
                    let holds = held.get(&path) == Some(&content);
                    assert_eq!(store.holds_all(checkout, &[file]).unwrap(), holds);
                    if holds {
                        holding.insert(checkout.id());
                    }
                }
                assert_eq!(holders(&shared, &file), holding, "step {step}");
            }
        }
    }
}
