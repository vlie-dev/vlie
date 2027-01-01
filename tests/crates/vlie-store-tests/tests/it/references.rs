// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the references checkouts record.

use rustc_hash::FxHashSet;
use vlie_store::{Checkout, FileReference, Store, path_identity};

fn store() -> (tempfile::TempDir, std::sync::Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::shared(dir.path()).unwrap();
    (dir, store)
}

fn file(path: &str, content: u8) -> FileReference {
    FileReference {
        identity: path_identity(None, path),
        content: [content; 16],
    }
}

/// An update of one file leaves what the checkout holds of the others.
#[test]
fn updating_some_files_keeps_the_references_of_the_rest() {
    let (dir, store) = store();
    let main = Checkout::new(dir.path());
    let (a, b, edited) = (file("A.java", 1), file("B.java", 2), file("A.java", 3));
    store.reference_exactly(&main, &[a, b]).unwrap();
    assert!(!store.holds_all(&main, &[edited, b]).unwrap());
    store.write(|w| w.reference(&main, &[edited])).unwrap();
    assert!(store.holds_all(&main, &[edited, b]).unwrap());
    assert!(!store.holds_all(&main, &[a]).unwrap());
    let holders = store.write(|w| w.holders(&b)).unwrap();
    assert_eq!(holders, FxHashSet::from_iter([main.id()]));
    assert!(store.write(|w| w.holders(&a)).unwrap().is_empty());
}

/// Two replacements of one checkout's files at once leave the set one of
/// them asked for, never the union of both.
#[test]
fn concurrent_replacements_leave_one_requested_set() {
    let (dir, store) = store();
    let main = Checkout::new(dir.path());
    let [a, b, c] = [1, 2, 3].map(|n| file(&format!("{n}.java"), n));
    let start = std::sync::Barrier::new(2);
    for round in 0..50 {
        store.reference_exactly(&main, &[a]).unwrap();
        std::thread::scope(|scope| {
            for wanted in [[a, b], [a, c]] {
                let (store, main, start) = (&store, &main, &start);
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
