// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use std::sync::Arc;
use std::time::Duration;
use vlie_store::{
    Checkout, CheckoutId, FileReference, Store, StoreError, Table, content_key, path_identity,
    path_key,
};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

struct Fixture {
    _cache: tempfile::TempDir,
    roots: tempfile::TempDir,
    store: Arc<Store>,
}

impl Fixture {
    fn new() -> Self {
        let cache = tempfile::tempdir().unwrap();
        let store = Store::shared(cache.path()).unwrap();
        Self {
            _cache: cache,
            roots: tempfile::tempdir().unwrap(),
            store,
        }
    }

    fn checkout(&self, name: &str) -> Checkout {
        let root = self.roots.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        Checkout::new(&root)
    }

    /// Store an entry of `file` in a content table and a path table.
    fn put(&self, file: FileReference) {
        self.store
            .write(|w| {
                w.put(Table::ItemTree, &content_key(&file.content, 1), &1u8)?;
                w.put(
                    Table::Symbols,
                    &path_key(&file.identity, &file.content),
                    &1u8,
                )
            })
            .unwrap();
    }

    /// Whether the content entry and the path entry of `file` are stored.
    fn holds(&self, file: FileReference) -> [bool; 2] {
        [
            self.store
                .get::<u8>(Table::ItemTree, &content_key(&file.content, 1))
                .is_some(),
            self.store
                .get::<u8>(Table::Symbols, &path_key(&file.identity, &file.content))
                .is_some(),
        ]
    }
}

fn file(path: &str, content: u8) -> FileReference {
    FileReference {
        identity: path_identity(None, path),
        content: [content; 16],
    }
}

/// Retire synthetic claims by their complete checkout identities.
pub(super) fn retire_checkout_claims(
    stored: &[u8],
    holders: &FxHashSet<CheckoutId>,
) -> Result<Option<Vec<u8>>, StoreError> {
    let (claims, remainder) = stored.as_chunks::<16>();
    if !remainder.is_empty() {
        return Err(StoreError::Corrupt {
            table: Table::Usage.name(),
        });
    }
    let left: Vec<u8> = claims
        .iter()
        .filter(|claim| holders.contains(*claim))
        .flatten()
        .copied()
        .collect();
    Ok((!left.is_empty()).then_some(left))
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
        retire_checkout_claims(claims.as_flattened(), &holders).unwrap(),
        Some(kept.to_vec())
    );
}

/// A renamed file keeps its content entry, which the new path shares, and
/// loses the entry of the old path.
#[test]
fn a_rename_gives_up_only_the_path_entry() {
    let fixture = Fixture::new();
    let main = fixture.checkout("main");
    let (before, after) = (file("A.java", 1), file("B.java", 1));
    fixture.put(before);
    fixture.put(after);
    fixture.store.reference_exactly(&main, &[before]).unwrap();
    fixture.store.reference_exactly(&main, &[after]).unwrap();
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(fixture.holds(before), [true, false]);
    assert_eq!(fixture.holds(after), [true, true]);
}

/// An entry a killed run wrote without a reference counts from the first
/// pass that finds it, so no pass removes an entry of unknown age.
#[test]
fn an_entry_without_a_time_survives_the_pass_that_finds_it() {
    let fixture = Fixture::new();
    let orphan = file("A.java", 1);
    fixture.put(orphan);
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 0);
    assert_eq!(fixture.holds(orphan), [true, true]);
    assert_eq!(fixture.store.reclaim(Duration::ZERO).unwrap(), 2);
}

/// REQ-6223: a value that stays because one checkout holds its file loses
/// the parts of the checkouts that gave the content up, once that is longer
/// ago than the limit.
#[test]
fn reclaim_retires_the_claims_of_checkouts_that_gave_a_content_up() {
    let fixture = Fixture::new();
    let (main, linked) = (fixture.checkout("main"), fixture.checkout("linked"));
    let (old, new) = (file("A.java", 1), file("A.java", 2));
    let claims = [main.id(), linked.id()];
    assert_ne!(claims[0], claims[1]);
    let store = &fixture.store;
    store.retire_claims_with(Table::Usage, retire_checkout_claims);
    let key = path_key(&old.identity, &old.content);
    store
        .write(|w| w.put_raw(Table::Usage, &key, claims.as_flattened()))
        .unwrap();
    let stored = || store.get_with(Table::Usage, &key, <[u8]>::to_vec);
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
    assert_eq!(store.reclaim(Duration::ZERO).unwrap(), 1);
    assert_eq!(stored(), None);
}
