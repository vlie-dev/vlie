// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Values of one process: what a write stores, and what a read makes of it.

use rkyv::Deserialize;
use vlie_store::{Store, StoreError, Table, content_key};

use crate::support::{Random, format_dir, payload, raw, small, store};

#[test]
fn a_value_round_trips_through_one_write() {
    let (_dir, store) = store();
    let key = content_key(&[7; 16], 1);
    store
        .write(|w| w.put(Table::ItemTree, &key, &vec![1u32, 2, 3]))
        .unwrap();
    assert_eq!(
        store.get::<Vec<u32>>(Table::ItemTree, &key),
        Some(vec![1, 2, 3])
    );
    assert_eq!(store.get::<Vec<u32>>(Table::Stubs, &key), None);
}

/// A key's length decides where LMDB puts the value, so a record with a
/// pointer and wide fields decodes from any address.
#[test]
fn a_record_decodes_behind_keys_of_every_length() {
    #[derive(Debug, PartialEq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
    struct Record {
        name: String,
        count: u64,
    }
    let (_dir, store) = store();
    let record = Record {
        name: "a long name stored out of line".into(),
        count: 8,
    };
    for length in 1..=17 {
        let key = vec![b'k'; length];
        store
            .write(|w| w.put(Table::DeclIndex, &key, &record))
            .unwrap();
        assert_eq!(
            store.get::<Record>(Table::DeclIndex, &key).as_ref(),
            Some(&record),
            "a key of {length} bytes"
        );
    }
}

/// The store answers every read as a map from table, version and key to the
/// last committed value would, whatever the order of the writes, removals and
/// failed transactions, and the same after it is opened again.
#[test]
fn random_writes_leave_the_store_equal_to_a_map() {
    use std::collections::BTreeMap;

    let dir = tempfile::tempdir().unwrap();
    let mut random = Random(0x0175);
    let mut expected: BTreeMap<(usize, Vec<u8>), Vec<u8>> = BTreeMap::new();
    let tables = [Table::Stubs, Table::Usage, Table::BodyCost];
    let keys: Vec<Vec<u8>> = (0u8..24).map(|n| vec![n % 5; usize::from(n) + 1]).collect();
    for round in 0..3 {
        let store = small().open(dir.path()).unwrap();
        for step in 0u8..40 {
            let fails = random.below(6) == 0;
            // Decided up front, because a write that grows the map runs again.
            let changes: Vec<_> = (0..=random.below(4))
                .map(|_| {
                    let entry = (random.below(tables.len()), &keys[random.below(keys.len())]);
                    // Some values take overflow pages, and some are empty.
                    let length = [0, 3, 40, 5_000][random.below(4)];
                    (entry, (random.below(4) > 0).then(|| vec![step; length]))
                })
                .collect();
            let written = store.write(|w| {
                for ((slot, key), value) in &changes {
                    match value {
                        Some(value) => w.put_raw(tables[*slot], key, value)?,
                        None => w.retain(tables[*slot], |kept| kept != key.as_slice())?,
                    }
                }
                if fails {
                    return Err(StoreError::Encoding("the caller gave up".into()));
                }
                Ok(())
            });
            assert_eq!(written.is_err(), fails);
            let length = || {
                std::fs::metadata(format_dir(dir.path()).join("data.mdb"))
                    .unwrap()
                    .len()
            };
            let covered = length();
            for ((slot, key), value) in changes {
                if fails {
                    break;
                }
                match value {
                    Some(value) => expected.insert((slot, key.clone()), value),
                    None => expected.remove(&(slot, key.clone())),
                };
            }
            let slot = random.below(tables.len());
            let found = store.get_each_with(tables[slot], &keys, <[u8]>::to_vec);
            for (key, value) in keys.iter().zip(found) {
                assert!(
                    value.as_ref() == expected.get(&(slot, key.clone())),
                    "round {round}, step {step}, {:?} {key:?}",
                    tables[slot]
                );
            }
            assert!(!store.is_corrupt(), "round {round}, step {step}");
            // The write left no page of its commit for the read to cover.
            assert_eq!(length(), covered, "round {round}, step {step}");
        }
    }
}

#[test]
fn one_read_answers_every_key_in_order() {
    let (_dir, store) = store();
    store
        .write(|w| {
            w.put_raw(Table::BodyCost, b"one", b"1")?;
            w.put_raw(Table::BodyCost, b"two", b"22")
        })
        .unwrap();
    let keys = [&b"two"[..], b"absent", b"one", b"two"];
    let lengths = store.get_each_with(Table::BodyCost, &keys, <[u8]>::len);
    assert_eq!(lengths, [Some(2), None, Some(1), Some(2)]);
    let none: [&[u8]; 0] = [];
    assert!(
        store
            .get_each_with(Table::BodyCost, &none, <[u8]>::len)
            .is_empty()
    );
}

/// Each mask names the tables that hold the key in this process's version of
/// them, whatever the values are.
#[test]
fn a_presence_mask_names_the_tables_that_hold_the_key() {
    let (_dir, store) = store();
    store.use_table_version(Table::Stubs, 1).unwrap();
    store.write(|w| w.put_raw(Table::Stubs, b"b", b"")).unwrap();
    store.use_table_version(Table::Stubs, 2).unwrap();
    store
        .write(|w| {
            w.put_raw(Table::Stubs, b"a", b"")?;
            w.put_raw(Table::Usage, b"a", b"1")?;
            w.put_raw(Table::Usage, b"b", b"1")?;
            w.put_raw(Table::BodyCost, b"b", b"1")
        })
        .unwrap();
    let keys = [b"a".to_vec(), b"b".to_vec(), b"absent".to_vec()];
    let masks = store.present_masks(&keys, &[Table::Stubs, Table::Usage]);
    assert_eq!(
        masks,
        [
            Table::Stubs.bit() | Table::Usage.bit(),
            Table::Usage.bit(),
            0
        ],
        "another version and an unasked table don't count"
    );
    assert!(store.present_masks(&[], &[Table::Stubs]).is_empty());
    assert_eq!(store.present_masks(&keys, &[]), [0, 0, 0]);
}

#[test]
fn a_structural_check_decides_whether_a_value_is_used() {
    let (_dir, store) = store();
    store
        .write(|w| w.put_raw(Table::DeclIndex, b"index", b"good"))
        .unwrap();
    assert!(store.get_checked(Table::DeclIndex, b"index", |bytes| bytes == b"good"));
    assert!(!store.get_checked(Table::DeclIndex, b"absent", |_| panic!("nothing to check")));
    assert!(!store.is_corrupt(), "a miss is no failure");

    assert!(!store.get_checked(Table::DeclIndex, b"index", |_| false));
    assert!(store.is_corrupt());
    assert!(!store.get_checked(Table::DeclIndex, b"index", |_| true));
}

#[test]
fn invalid_archive_with_valid_checksum_quarantines_store() {
    let (_dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"bad", &[2]))
        .unwrap();
    assert_eq!(store.get::<bool>(Table::Stubs, b"bad"), None);
    assert!(store.is_corrupt());
}

#[test]
fn a_semantic_decoding_failure_sets_the_store_aside() {
    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct Invalid(u8);

    impl<D: rkyv::rancor::Fallible + ?Sized> Deserialize<Invalid, D> for ArchivedInvalid
    where
        D::Error: rkyv::rancor::Source,
    {
        fn deserialize(&self, _: &mut D) -> Result<Invalid, D::Error> {
            rkyv::rancor::fail!(std::io::Error::other("invalid semantic value"));
        }
    }

    let (_dir, store) = store();
    store
        .write(|w| w.put(Table::DeclIndex, b"invalid", &Invalid(7)))
        .unwrap();
    assert!(store.get::<Invalid>(Table::DeclIndex, b"invalid").is_none());
    assert!(store.is_corrupt());
}

/// What a store on disk holds under the key `bad`, beside a valid value.
fn store_with(table: Table, bad: &[u8]) -> (tempfile::TempDir, std::sync::Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    raw::edit(dir.path(), |records| {
        records.put(
            table.name(),
            &raw::versioned(0, b"good"),
            &raw::framed(&[5]),
        );
        records.put(table.name(), &raw::versioned(0, b"bad"), bad);
    });
    let store = small().open(dir.path()).unwrap();
    (dir, store)
}

/// A value that fails its checksum is a miss and marks the store corrupt, and
/// every later read in the process misses.
#[test]
fn a_value_failing_its_checksum_marks_the_store_corrupt() {
    let mut flipped = raw::framed(b"payload");
    flipped[10] ^= 1;
    let mut cut = raw::framed(b"payload");
    cut.pop();
    let damaged = [
        b"0123456789".to_vec(),
        // Shorter than a checksum, which leaves no payload to check.
        b"0123456".to_vec(),
        Vec::new(),
        flipped,
        cut,
    ];
    for bad in &damaged {
        let (dir, store) = store_with(Table::Stubs, bad);
        assert_eq!(store.get::<u8>(Table::Stubs, b"good"), Some(5));
        assert_eq!(store.get::<u8>(Table::Stubs, b"bad"), None, "{bad:?}");
        assert!(store.is_corrupt());
        assert!(format_dir(dir.path()).join("corrupt").exists());

        assert_eq!(store.get::<u8>(Table::Stubs, b"good"), None);
        assert_eq!(payload(&store, Table::Stubs, b"good"), None);
        assert_eq!(
            store.present_masks(&[b"good".to_vec()], &[Table::Stubs]),
            [0]
        );
        assert!(matches!(
            store.write(|w| w.put_raw(Table::Stubs, b"new", b"1")),
            Err(StoreError::Corrupt { .. })
        ));
    }
}

/// One damaged value turns the whole answer of a read of many keys into
/// misses, so a caller never mixes values of a store it can't trust.
#[test]
fn a_damaged_value_empties_the_answer_for_every_key() {
    let (_dir, store) = store_with(Table::Usage, b"0123456789");
    let found = store.get_each_with(Table::Usage, &[&b"good"[..], b"bad", b"good"], <[u8]>::len);
    assert_eq!(found, [None, None, None]);
    assert!(store.is_corrupt());
}

/// An update that finds an invalid value reports it and marks the store
/// corrupt, and writes nothing over it.
#[test]
fn an_update_of_a_corrupt_value_quarantines_the_store() {
    let (dir, store) = store_with(Table::Usage, b"0123456789");
    let updated = store.write(|w| {
        w.update_raw(Table::Usage, b"bad", |_| {
            panic!("a corrupt value reached the caller")
        })
    });
    assert!(matches!(
        updated,
        Err(StoreError::Corrupt { table: "usage" })
    ));
    assert!(store.is_corrupt());
    assert!(format_dir(dir.path()).join("corrupt").exists());
    drop(store);
    let kept = raw::edit(dir.path(), |records| {
        records.get("usage", &raw::versioned(0, b"bad"))
    });
    assert_eq!(kept.as_deref(), Some(&b"0123456789"[..]));
}

/// An update whose caller fails keeps the stored value, and one that finds a
/// value replaces it with what the caller makes of it.
#[test]
fn a_failed_update_keeps_the_stored_value() {
    let (_dir, store) = store();
    let append = |fail: bool| {
        store.write(|w| {
            w.update_raw(Table::Usage, b"k", |stored| {
                if fail {
                    return Err(StoreError::Encoding("no value".into()));
                }
                Ok([stored.unwrap_or_default(), b"+"].concat())
            })
        })
    };
    let stored = || payload(&store, Table::Usage, b"k");
    append(false).unwrap();
    assert!(matches!(append(true), Err(StoreError::Encoding(_))));
    assert_eq!(stored(), Some(b"+".to_vec()));
    assert!(!store.is_corrupt());
    append(false).unwrap();
    assert_eq!(stored(), Some(b"++".to_vec()));
}

/// A value that can't be encoded fails the write, and nothing the transaction
/// wrote before it stays.
#[test]
fn a_value_that_cannot_be_encoded_writes_nothing() {
    struct Refuses;
    impl rkyv::with::ArchiveWith<u8> for Refuses {
        type Archived = u8;
        type Resolver = ();
        fn resolve_with(_: &u8, (): (), _: rkyv::Place<u8>) {
            unreachable!("nothing serialized the value");
        }
    }
    impl<S: rkyv::rancor::Fallible + ?Sized> rkyv::with::SerializeWith<u8, S> for Refuses
    where
        S::Error: rkyv::rancor::Source,
    {
        fn serialize_with(_: &u8, _: &mut S) -> Result<(), S::Error> {
            rkyv::rancor::fail!(std::io::Error::other("no wire form"));
        }
    }
    #[derive(rkyv::Archive, rkyv::Serialize)]
    struct Value(#[rkyv(with = Refuses)] u8);

    let (_dir, store) = store();
    let written = store.write(|w| {
        w.put(Table::Stubs, b"before", &1u8)?;
        w.put(Table::Stubs, b"refused", &Value(1))
    });
    assert!(
        matches!(&written, Err(StoreError::Encoding(reason)) if reason.contains("no wire form")),
        "{written:?}"
    );
    assert_eq!(store.get::<u8>(Table::Stubs, b"before"), None);
    assert!(!store.is_corrupt());
}

/// LMDB takes keys of up to 511 bytes, the version's four included. A longer
/// one is refused in a write and a miss in a read, and the store stays usable.
#[test]
fn a_key_that_is_too_long_fails_alone() {
    let (_dir, store) = store();
    let (longest, longer) = (vec![b'k'; 507], vec![b'k'; 508]);
    store
        .write(|w| w.put_raw(Table::Stubs, &longest, b"1"))
        .unwrap();
    assert!(matches!(
        store.write(|w| w.put_raw(Table::Stubs, &longer, b"1")),
        Err(StoreError::Lmdb(_))
    ));
    let error = store
        .write(|w| {
            w.put_raw(Table::Stubs, b"", b"1")
                .and_then(|()| w.put_raw(Table::Stubs, &longer, b"1"))
        })
        .unwrap_err();
    assert!(error.to_string().starts_with("store error: "), "{error}");

    assert_eq!(payload(&store, Table::Stubs, &longest), Some(b"1".to_vec()));
    assert_eq!(payload(&store, Table::Stubs, &longer), None);
    let masks = store.present_masks(&[longest, longer], &[Table::Stubs]);
    assert_eq!(masks, [Table::Stubs.bit(), 0]);
    assert_eq!(payload(&store, Table::Stubs, b""), None);
    assert!(!store.is_corrupt());
}

/// A caller that unwinds out of a read or a write leaves the store usable, and
/// its transaction writes nothing.
#[test]
fn a_panicking_caller_leaves_no_transaction_behind() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let (_dir, store) = store();
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"1"))
        .unwrap();
    let read = catch_unwind(AssertUnwindSafe(|| {
        store.get_each_with(Table::Stubs, &[b"k"], |_| -> usize { panic!("in a read") })
    }));
    assert!(read.is_err());
    let write = catch_unwind(AssertUnwindSafe(|| {
        store.write(|w| -> Result<(), StoreError> {
            w.put_raw(Table::Stubs, b"k", b"2")?;
            panic!("in a write")
        })
    }));
    assert!(write.is_err());
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"1".to_vec()));
    store
        .write(|w| w.put_raw(Table::Stubs, b"k", b"3"))
        .unwrap();
    assert_eq!(payload(&store, Table::Stubs, b"k"), Some(b"3".to_vec()));
    assert!(!store.is_corrupt() && !store.is_read_only());
}

#[test]
fn releasing_idle_pages_keeps_the_committed_value_readable() {
    let (_dir, store) = store();
    store.write(|w| w.put(Table::Stubs, b"key", &9u32)).unwrap();
    store.release_pages();
    assert_eq!(store.get::<u32>(Table::Stubs, b"key"), Some(9));
}
