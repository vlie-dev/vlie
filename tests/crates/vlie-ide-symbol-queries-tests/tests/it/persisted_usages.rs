// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use salsa::Setter as _;
use vlie_core::ContentHash;
use vlie_ide_symbol_queries::references::ReferenceKind;
use vlie_ide_symbol_queries::usages::{
    FileUsages, HeldUsages, Stamp, StoredUsages, Usage, UsageIndex, archived, file_usages,
};
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::{Persisted, PersistedReader, SourceFile};
use vlie_store::{Table, path_key};
use vlie_test_mocks::{MemoryPersistedReader, TestDb};

fn usage_list(stamp: Stamp, name: &str) -> FileUsages {
    FileUsages {
        stamp,
        usages: Box::from([Usage {
            key: name.into(),
            range: TextRange::up_to(1.into()),
            kind: ReferenceKind::Read,
            receiver: None,
            expected: None,
        }]),
    }
}

fn held(list: FileUsages, checkouts: Vec<[u8; 16]>) -> HeldUsages {
    HeldUsages { list, checkouts }
}

fn attach(
    db: &mut TestDb,
    file: SourceFile,
    bytes: Option<Vec<u8>>,
    mask: u16,
    hash: ContentHash,
) -> Arc<MemoryPersistedReader> {
    let reader = Arc::new(MemoryPersistedReader::new());
    if let Some(bytes) = bytes {
        let path = file.path(db.db());
        let key = path_key(
            &reader.identity(path, None),
            file.content_hash(db.db()).as_bytes(),
        );
        reader.insert(Table::Usage.name(), key.to_vec(), bytes);
    }
    file.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash: hash,
        tables_mask: mask,
        reader: reader.clone(),
    }));
    reader
}

#[test]
fn usage_archive_reads_the_matching_stamp_and_current_checkout_claim() {
    let (mut db, file) = TestDb::single_java("class A {}");
    db.seal_workspace();
    let cold = file_usages(db.db(), file);
    let hash = file.content_hash(db.db());
    let matching = usage_list(cold.stamp, "matching");
    let stale = match cold.stamp {
        Stamp::Closure(n) => Stamp::Closure(n.wrapping_add(1)),
        Stamp::Workspace(n) => Stamp::Workspace(n.wrapping_add(1)),
    };
    let claim = [2; 16];
    let stored = StoredUsages {
        lists: vec![
            held(usage_list(stale, "old"), vec![[1; 16]]),
            held(matching.clone(), vec![claim]),
        ],
    };
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&stored).unwrap();
    let reader = attach(
        &mut db,
        file,
        Some(bytes.to_vec()),
        Table::Usage.bit(),
        hash,
    );
    assert_eq!(
        archived(db.db(), file, |list| list.usages[0].key.as_str().to_owned()),
        Some("matching".to_owned())
    );
    assert_eq!(*file_usages(db.db(), file), matching);
    assert!(UsageIndex::is_current(db.db(), file, &claim));
    assert!(!UsageIndex::is_current(db.db(), file, &[1; 16]));
    file.set_path(db.db_mut()).to("Moved.java".into());
    assert!(archived(db.db(), file, |_| ()).is_none());
    assert!(!reader.is_corrupt());
}

#[test]
fn missing_stale_and_corrupt_usage_archives_fall_back_to_source() {
    let text = "class A { int f() { return 1; } }";
    for scenario in 0..5 {
        let (mut db, file) = TestDb::single_java(text);
        db.seal_workspace();
        let cold = file_usages(db.db(), file);
        let hash = file.content_hash(db.db());
        let stale = match cold.stamp {
            Stamp::Closure(n) => Stamp::Closure(n.wrapping_add(1)),
            Stamp::Workspace(n) => Stamp::Workspace(n.wrapping_add(1)),
        };
        let list = usage_list(if scenario == 0 { stale } else { cold.stamp }, "stored");
        let stored = StoredUsages {
            lists: vec![held(list, vec![[1; 16]])],
        };
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&stored).unwrap();
        let bytes = match scenario {
            1 => None,
            4 => Some(vec![0]),
            _ => Some(bytes.to_vec()),
        };
        let mask = if scenario == 2 {
            Table::ItemTree.bit()
        } else {
            Table::Usage.bit()
        };
        let hash = if scenario == 3 {
            ContentHash::of("old text")
        } else {
            hash
        };
        let reader = attach(&mut db, file, bytes, mask, hash);
        assert!(archived(db.db(), file, |_| ()).is_none(), "{scenario}");
        assert_eq!(*file_usages(db.db(), file), *cold, "{scenario}");
        assert_eq!(reader.is_corrupt(), scenario == 4);
        assert!(!UsageIndex::is_current(db.db(), file, &[1; 16]));
    }
}

#[test]
fn checkout_claims_share_identical_stamps_and_retire_unheld_lists() {
    let first = [1; 16];
    let second = [2; 16];
    let third = [3; 16];
    let shared = usage_list(Stamp::Closure(1), "shared");
    let previous = usage_list(Stamp::Closure(2), "previous");
    let stored = StoredUsages {
        lists: vec![
            held(shared.clone(), vec![second, third]),
            held(previous, vec![first]),
        ],
    };
    let current = StoredUsages {
        lists: vec![held(shared.clone(), vec![])],
    };
    let merged = UsageIndex::merge(
        Some(stored),
        current,
        &first,
        &FxHashSet::from_iter([first, second]),
    );
    assert_eq!(
        merged.lists,
        vec![held(shared.clone(), vec![second, first])]
    );
    let left = UsageIndex::retire(merged, &FxHashSet::from_iter([first])).unwrap();
    assert_eq!(left.lists, vec![held(shared.clone(), vec![first])]);
    assert!(UsageIndex::retire(left, &FxHashSet::default()).is_none());
    let inserted = UsageIndex::merge(
        None,
        StoredUsages {
            lists: vec![held(shared.clone(), vec![])],
        },
        &third,
        &FxHashSet::default(),
    );
    assert_eq!(inserted.lists, vec![held(shared, vec![third])]);
}

#[test]
fn replacing_binary_archive_content_invalidates_confirmed_and_persisted_reference_keys() {
    use rowan::TextSize;
    use std::path::PathBuf;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::symbol::SymbolId;
    use vlie_ide_symbol_queries::{find_references, symbol_at};
    use vlie_test_mocks::{MemoryBinaryArchiveReader, field_class};

    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let java =
        "package q; import lib.Api; class Reader { long read(Api api) { return api.value; } }";
    let kotlin = "package q\nimport lib.Api\nfun read(api: Api) = api.value";
    let (java_file, java_id) = fixture.add_java(java);
    let (kt_file, kt_id) = fixture.add_kotlin(kotlin);
    fixture.seal_workspace();
    let install = |fixture: &mut TestDb, descriptor: &str| {
        let bytes = field_class("lib/Api", descriptor);
        let mut reader = MemoryBinaryArchiveReader::default();
        let entry = reader.insert_zip(
            PathBuf::from("memory-lib.jar"),
            &[("lib/Api.class", &bytes)],
        );
        reader.install(fixture.db_mut(), vec![entry.clone()]);
        entry
    };
    let offset = TextSize::of(&java[..java.find("value").unwrap()]);
    let original_entry = install(&mut fixture, "I");
    let db = fixture.db();
    let original = symbol_at(db, java_file, offset).unwrap();
    let old_id = SymbolId::of_in(db, symbol_view(db, java_file), &original).unwrap();
    let old_key = old_id.index_key();
    assert_eq!(old_key, "lib/Api#value:I");
    assert_eq!(
        find_references(db, &original, false)
            .iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [java_id, kt_id]
    );
    let old_list = file_usages(db, java_file);
    let old_kotlin = file_usages(db, kt_file);
    assert_eq!(old_list.of(&old_key).count(), 1);
    assert_eq!(old_kotlin.of(&old_key).count(), 1);
    let claim = [4; 16];
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&StoredUsages {
        lists: vec![held((*old_list).clone(), vec![claim])],
    })
    .unwrap();
    let hash = java_file.content_hash(db);
    let reader = attach(
        &mut fixture,
        java_file,
        Some(bytes.to_vec()),
        Table::Usage.bit(),
        hash,
    );
    assert!(archived(fixture.db(), java_file, |_| ()).is_some());
    assert!(UsageIndex::is_current(fixture.db(), java_file, &claim));

    install(&mut fixture, "J");
    let db = fixture.db();
    assert!(old_id.resolve(db).is_none());
    assert!(archived(db, java_file, |_| ()).is_none());
    assert!(!UsageIndex::is_current(db, java_file, &claim));
    let new_symbol = symbol_at(db, java_file, offset).unwrap();
    let new_id = SymbolId::of_in(db, symbol_view(db, java_file), &new_symbol).unwrap();
    assert_ne!(new_id.archive, old_id.archive);
    let new_key = new_id.index_key();
    assert_eq!(new_key, "lib/Api#value:J");
    for (file, old_stamp) in [(java_file, old_list.stamp), (kt_file, old_kotlin.stamp)] {
        let updated = file_usages(db, file);
        assert_ne!(updated.stamp, old_stamp);
        assert_eq!(updated.of(&old_key).count(), 0);
        assert_eq!(updated.of(&new_key).count(), 1);
    }
    assert_eq!(
        find_references(db, &new_symbol, false)
            .iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [java_id, kt_id]
    );
    assert!(!reader.is_corrupt());
    MemoryBinaryArchiveReader::default().install(fixture.db_mut(), Vec::new());
    assert!(new_id.resolve(fixture.db()).is_none());
    assert_eq!(file_usages(fixture.db(), java_file).of(&new_key).count(), 0);
    install(&mut fixture, "I");
    assert!(old_id.resolve(fixture.db()).is_some());
    assert!(archived(fixture.db(), java_file, |_| ()).is_some());
    assert_eq!(file_usages(fixture.db(), java_file).of(&old_key).count(), 1);
    // The local header can change without altering the central directory
    // or the scanned digest. Stored usages and resolved references must
    // still follow the actual host bytes.
    let mut damaged = MemoryBinaryArchiveReader::default();
    let intact = damaged.insert_zip(
        original_entry.path.clone(),
        &[("lib/Api.class", &field_class("lib/Api", "I"))],
    );
    assert_eq!(intact.hash, original_entry.hash);
    let corrupt = damaged.corrupt_first_local_header(&original_entry.path);
    assert_eq!(corrupt.hash, original_entry.hash);
    damaged.install(fixture.db_mut(), vec![original_entry.clone()]);
    let db = fixture.db();
    assert!(old_id.resolve(db).is_none());
    assert!(archived(db, java_file, |_| ()).is_none());
    assert!(!UsageIndex::is_current(db, java_file, &claim));
    for (file, old_stamp) in [(java_file, old_list.stamp), (kt_file, old_kotlin.stamp)] {
        let updated = file_usages(db, file);
        assert_ne!(updated.stamp, old_stamp);
        assert_eq!(updated.of(&old_key).count(), 0);
    }
    install(&mut fixture, "I");
    assert!(old_id.resolve(fixture.db()).is_some());
    assert!(UsageIndex::is_current(fixture.db(), java_file, &claim));
    // Keep the scanned identity constant while the host replaces its view.
    let mut replacement = MemoryBinaryArchiveReader::default();
    let actual = replacement.insert_zip(
        original_entry.path.clone(),
        &[("lib/Api.class", &field_class("lib/Api", "J"))],
    );
    assert_ne!(actual.hash, original_entry.hash);
    replacement.install(fixture.db_mut(), vec![original_entry.clone()]);
    let db = fixture.db();
    assert!(old_id.resolve(db).is_none());
    assert!(archived(db, java_file, |_| ()).is_none());
    let replacement_symbol = symbol_at(db, java_file, offset).unwrap();
    let replacement_id =
        SymbolId::of_in(db, symbol_view(db, java_file), &replacement_symbol).unwrap();
    assert_eq!(replacement_id.archive, old_id.archive);
    assert_eq!(replacement_id.index_key(), new_key);
    assert_eq!(find_references(db, &replacement_symbol, false).len(), 2);
    let stamp = file_usages(db, java_file).stamp;
    assert_ne!(stamp, old_list.stamp);
    assert_eq!(file_usages(db, java_file).of(&new_key).count(), 1);
    MemoryBinaryArchiveReader::default().install(fixture.db_mut(), vec![original_entry]);
    assert_ne!(file_usages(fixture.db(), java_file).stamp, stamp);
    assert_eq!(file_usages(fixture.db(), java_file).of(&new_key).count(), 0);
    assert!(replacement_id.resolve(fixture.db()).is_none());
}

#[test]
fn usage_counts_read_fresh_archived_contexts_even_when_cold_resolution_is_denied() {
    use vlie_ide_symbol_queries::usages::usage_counts_for;

    let mut fixture = TestDb::new();
    let (archived_file, _) = fixture.add_java("class A {}");
    let (cold_file, _) = fixture.add_java("class Reader { A use; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let stamp = file_usages(db, archived_file).stamp;
    let hash = archived_file.content_hash(db);
    let usage = |key: &str, kind| Usage {
        key: key.into(),
        range: TextRange::up_to(1.into()),
        kind,
        receiver: Some("Receiver".into()),
        expected: Some("Expected".into()),
    };
    let list = FileUsages {
        stamp,
        usages: Box::new([
            usage("symbol", ReferenceKind::Read),
            usage("symbol", ReferenceKind::Write),
            usage("operator", ReferenceKind::Operator),
        ]),
    };
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&StoredUsages {
        lists: vec![held(list, vec![[1; 16]])],
    })
    .unwrap();
    attach(
        &mut fixture,
        archived_file,
        Some(bytes.to_vec()),
        Table::Usage.bit(),
        hash,
    );
    let db = fixture.db();
    let consulted = std::cell::RefCell::new(Vec::new());
    let counts = usage_counts_for(db, |file| {
        consulted.borrow_mut().push(file);
        false
    });
    assert!(consulted.borrow().as_slice() == [cold_file]);
    assert_eq!(counts.overall.get("symbol"), Some(&2));
    assert!(!counts.overall.contains_key("operator"));
    assert_eq!(
        counts
            .by_receiver
            .get(&("Receiver".into(), "symbol".into())),
        Some(&2)
    );
    assert_eq!(
        counts
            .by_expected
            .get(&("Expected".into(), "symbol".into())),
        Some(&2)
    );
    assert!(
        usage_counts_for(db, |file| file == cold_file)
            .overall
            .contains_key("A")
    );
}

#[test]
fn simultaneous_cold_reference_confirmation_returns_the_same_exact_ranges() {
    use rowan::TextSize;
    use std::sync::Barrier;
    use vlie_ide_symbol_queries::{find_references, symbol_at};

    let mut fixture = TestDb::new();
    let source = "package p; public class Api { public int value; }";
    let (decl, decl_id) = fixture.add_java(source);
    let java = "package q; import p.Api; class Reader { int read(Api api) { return api.value; } }";
    let kotlin = "package q\nimport p.Api\nfun read(api: Api) = api.value";
    let (_, java_id) = fixture.add_java(java);
    let (_, kotlin_id) = fixture.add_kotlin(kotlin);
    fixture.add_java("class Unrelated { int value; int read() { return value; } }");
    fixture.seal_workspace();
    let at = |text: &str| TextSize::of(&text[..text.find("value").unwrap()]);
    let gate = Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let handles = (0..2)
            .map(|_| {
                let db = fixture.db().clone();
                let gate = &gate;
                scope.spawn(move || {
                    let symbol = symbol_at(&db, decl, at(source)).unwrap();
                    gate.wait();
                    find_references(&db, &symbol, true)
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    let expected = [
        (decl_id, at(source)),
        (java_id, at(java)),
        (kotlin_id, at(kotlin)),
    ];
    for result in results {
        assert_eq!(
            result
                .iter()
                .map(|reference| (reference.file, reference.range.start()))
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            result
                .iter()
                .all(|reference| reference.range.len() == TextSize::of("value"))
        );
    }
}
