// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Value format versions of one table, side by side in one store.

use vlie_store::{STORE_FORMAT_VERSION, Store, StoreError, Table, inspect};

use crate::support::{Shared, format_dir, payload, raw, small, store};

#[test]
fn versions_of_a_table_keep_their_own_entries() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| {
            w.put(Table::Stubs, b"k", &1u8)?;
            w.put(Table::ItemTree, b"k", &2u8)
        })
        .unwrap();

    store.use_table_version(Table::Stubs, 2).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
    store.write(|w| w.put(Table::Stubs, b"k", &3u8)).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(3));

    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(1));
    assert_eq!(store.get::<u8>(Table::ItemTree, b"k"), Some(2));
}

/// Builds of two value formats take turns in one store. Each reads its own
/// entries after the other wrote, and the advisory format record of another
/// build clears nothing.
#[test]
fn builds_that_take_turns_keep_each_others_entries() {
    let dir = tempfile::tempdir().unwrap();
    let turn = |version: u32, round: u32| {
        let store = small().open(dir.path()).unwrap();
        store.use_table_version(Table::Stubs, version).unwrap();
        let written = |round: u32| (version, round);
        let before = round.checked_sub(1).map(written);
        assert_eq!(store.get(Table::Stubs, b"k"), before);
        store
            .write(|w| w.put(Table::Stubs, b"k", &written(round)))
            .unwrap();
    };
    for round in 0..4 {
        turn(1, round);
        turn(2, round);
        raw::edit(dir.path(), |records| {
            let format = records.get("meta", b"format").unwrap();
            assert_eq!(format, STORE_FORMAT_VERSION.to_le_bytes());
            match round {
                0 => records.put("meta", b"format", &(STORE_FORMAT_VERSION ^ 1).to_le_bytes()),
                1 => assert!(records.delete("meta", b"format")),
                _ => records.put("meta", b"format", b"?"),
            }
        });
    }
}

/// The cost table is a table of its own: its raw values come back under
/// the version declared for it, and no other table sees them.
#[test]
fn body_costs_round_trip_in_their_own_table_and_version() {
    let (_dir, store) = store();
    store.use_table_version(Table::BodyCost, 3).unwrap();
    store
        .write(|w| w.put_raw(Table::BodyCost, b"body", &42u64.to_le_bytes()))
        .unwrap();
    let read = |table| payload(&store, table, b"body");
    assert_eq!(read(Table::BodyCost), Some(42u64.to_le_bytes().to_vec()));
    assert_eq!(read(Table::Usage), None);
    store.use_table_version(Table::BodyCost, 4).unwrap();
    assert_eq!(read(Table::BodyCost), None, "another version is invisible");
}

/// A store keeps the four versions of a table declared most recently and
/// removes the entries of the older ones, by the order of the declarations
/// and not by the version numbers.
#[test]
fn a_table_keeps_its_four_latest_versions() {
    let (dir, store) = store();
    let declared = [7u32, 1, 9, 3, 5, 1, 2];
    for version in declared {
        store.use_table_version(Table::Stubs, version).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"k", &version))
            .unwrap();
    }
    let status = inspect(dir.path()).unwrap();
    let kept: Vec<u32> = status.tables["stubs"].versions.keys().copied().collect();
    assert_eq!(kept, [1, 2, 3, 5]);
    for version in kept {
        assert_eq!(status.tables["stubs"].versions[&version].entries, 1);
        store.use_table_version(Table::Stubs, version).unwrap();
        assert_eq!(store.get::<u32>(Table::Stubs, b"k"), Some(version));
    }
    store.use_table_version(Table::Stubs, 7).unwrap();
    assert_eq!(store.get::<u32>(Table::Stubs, b"k"), None);
}

/// A clock set back gives the running build's declaration an earlier time than
/// those of the builds before it. The version it declares is in use, so it
/// stays, and the one declared first goes.
#[test]
fn a_version_declared_after_the_clock_went_back_is_the_latest() {
    let dir = tempfile::tempdir().unwrap();
    let ahead = (crate::support::now_ms() + 3_600_000) * 1_000_000;
    raw::edit(dir.path(), |records| {
        for version in 1..=4u32 {
            let at = ahead + u64::from(version);
            records.put("meta", &raw::used_key("stubs", version), &at.to_le_bytes());
            let key = raw::versioned(version, b"k");
            records.put("stubs", &key, &raw::framed(b"old"));
        }
        let key = raw::versioned(5, b"k");
        records.put("stubs", &key, &raw::framed(b"mine"));
    });
    let store = small().open(dir.path()).unwrap();
    store.use_table_version(Table::Stubs, 5).unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"mine".to_vec()));
    let status = inspect(dir.path()).unwrap();
    let kept: Vec<u32> = status.tables["stubs"].versions.keys().copied().collect();
    assert_eq!(kept, [2, 3, 4, 5]);
}

/// A declaration that can't be recorded because a peer holds the write lock
/// still holds in this process, and removes nothing.
#[test]
fn a_declaration_holds_while_a_peer_writes() {
    let (dir, store) = store();
    store.write(|w| w.put(Table::Stubs, b"k", &1u8)).unwrap();
    let writer = crate::support::peer::hold(&format_dir(dir.path()), "writer.lock");
    store.use_table_version(Table::Stubs, 9).unwrap();
    assert!(store.is_read_only());
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), None);
    drop(writer);
    store.write(|w| w.put(Table::Stubs, b"k", &2u8)).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, b"k"), Some(2));
    drop(store);
    let keys = raw::edit(dir.path(), |records| {
        assert_eq!(records.entries("meta", b"used:"), []);
        records.entries("stubs", b"")
    });
    let keys: Vec<_> = keys.into_iter().map(|(key, _)| key).collect();
    assert_eq!(keys, [raw::versioned(0, b"k"), raw::versioned(9, b"k")]);
}

/// A removal reaches this process's version alone, and a key that continues
/// past the version or the prefix's last byte stays apart.
#[test]
fn a_removal_keeps_adjacent_keys_and_other_versions() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, u32::MAX).unwrap();
    store
        .write(|w| {
            for key in 0u8..20 {
                w.put(Table::Stubs, &[0xff, key], &key)?;
            }
            w.put(Table::Stubs, &[0xfe, 0xff], &21u8)
        })
        .unwrap();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store
        .write(|w| w.put(Table::Stubs, &[0xff, 1], &99u8))
        .unwrap();
    store.use_table_version(Table::Stubs, u32::MAX).unwrap();
    store
        .write(|w| w.retain(Table::Stubs, |key| key[1].is_multiple_of(3)))
        .unwrap();
    for key in 0u8..20 {
        assert_eq!(
            store.get::<u8>(Table::Stubs, &[0xff, key]),
            key.is_multiple_of(3).then_some(key)
        );
    }
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xfe, 0xff]), Some(21));
    store
        .write(|w| w.retain(Table::Stubs, |key| key[0] != 0xff))
        .unwrap();
    for key in 0u8..20 {
        assert_eq!(store.get::<u8>(Table::Stubs, &[0xff, key]), None);
    }
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xfe, 0xff]), Some(21));
    store.write(|w| w.retain(Table::Stubs, |_| false)).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xfe, 0xff]), None);
    store.use_table_version(Table::Stubs, 1).unwrap();
    assert_eq!(store.get::<u8>(Table::Stubs, &[0xff, 1]), Some(99));
}

/// Four declared versions of the stub table, and one damaged record of a
/// declaration.
fn damaged_declaration(key: &[u8], value: &[u8]) -> (Shared, [Vec<u8>; 4]) {
    let mut shared = Shared::new();
    for version in 1..=4u32 {
        let store = shared.store();
        store.use_table_version(Table::Stubs, version).unwrap();
        store
            .write(|w| w.put(Table::Stubs, b"entry", &version))
            .unwrap();
    }
    shared.edit(|records| records.put("meta", key, value));
    (shared, [1, 2, 3, 4].map(|v| raw::versioned(v, b"entry")))
}

/// A malformed record of a declaration names no version to remove: an empty
/// one would name the whole table. It is corruption, and nothing goes.
#[test]
fn a_malformed_declaration_sets_the_store_aside_before_anything_is_removed() {
    let of = |suffix: &[u8]| [b"used:stubs:", suffix].concat();
    let damaged: [(Vec<u8>, &[u8]); 6] = [
        (of(b""), &[0; 8]),
        (of(&[0; 3]), &[0; 8]),
        (of(&[0; 5]), &[0; 8]),
        (of(&1u32.to_be_bytes()), b""),
        (of(&1u32.to_be_bytes()), &[0; 7]),
        (of(&1u32.to_be_bytes()), &[0; 9]),
    ];
    for (key, value) in damaged {
        let (shared, entries) = damaged_declaration(&key, value);
        let declared = shared.store().use_table_version(Table::Stubs, 5);
        assert!(
            matches!(declared, Err(StoreError::Corrupt { table: "meta" })),
            "{key:?} {value:?}: {declared:?}"
        );
        assert!(shared.store().is_corrupt());
        let dir = shared.dir().to_path_buf();
        let status = inspect(&dir).unwrap();
        assert!(status.corrupt);
        assert!(
            status.tables.is_empty()
                && status.writer_version.is_none()
                && status.last_compaction.is_none(),
            "a partial count of a store that can't be trusted"
        );
        let mut shared = shared;
        shared.close();
        raw::edit(&dir, |records| {
            for entry in &entries {
                assert!(records.get("stubs", entry).is_some(), "{entry:?} went");
            }
        });
    }
}

/// Inspection finds a malformed declaration by itself, in a live store and in
/// a closed one.
#[test]
fn inspection_reports_a_malformed_declaration_as_corrupt() {
    for (suffix, value) in [(&b""[..], &[0u8; 8][..]), (&[0, 0, 0, 1], &[0; 7])] {
        let key = [b"used:stubs:", suffix].concat();
        let (mut shared, _) = damaged_declaration(&key, value);
        let dir = shared.dir().to_path_buf();
        let live = inspect(&dir).unwrap();
        assert!(live.corrupt && live.tables.is_empty(), "{key:?}");
        assert!(live.writer_version.is_none() && live.last_compaction.is_none());
        assert!(shared.store().is_corrupt());

        shared.close();
        std::fs::remove_file(crate::support::format_dir(&dir).join("corrupt")).unwrap();
        let closed = inspect(&dir).unwrap();
        assert!(closed.corrupt && closed.tables.is_empty(), "{key:?}");
    }
}

/// A process of an older build that couldn't run the removal leaves more than
/// four declared versions, which compaction of the live store makes up for.
#[test]
fn online_compaction_removes_obsolete_versions_and_keeps_the_latest() {
    let mut shared = Shared::new();
    shared.edit(|records| {
        for version in 1..=5u32 {
            let at = u64::from(version).to_le_bytes();
            records.put("meta", &raw::used_key("stubs", version), &at);
            let entry = raw::framed(&[u8::try_from(version).unwrap()]);
            records.put("stubs", &raw::versioned(version, b"k"), &entry);
        }
    });
    shared.store().compact().unwrap();
    shared.edit(|records| {
        let versions = |entries: Vec<(Vec<u8>, Vec<u8>)>| -> Vec<u8> {
            entries.iter().map(|(key, _)| key[key.len() - 1]).collect()
        };
        assert_eq!(
            versions(records.entries("meta", b"used:stubs:")),
            [2, 3, 4, 5]
        );
        let entries: Vec<_> = (1..=5)
            .filter(|version| {
                records
                    .get("stubs", &raw::versioned(*version, b"k"))
                    .is_some()
            })
            .collect();
        assert_eq!(entries, [2, 3, 4, 5]);
    });
    assert!(Store::compact_open_stores().is_empty());
}
