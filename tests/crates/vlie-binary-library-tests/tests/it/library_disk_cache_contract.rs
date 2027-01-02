// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;
use vlie_binary_archives::JarClassIndex;
use vlie_binary_declarations::ClassStub;
use vlie_library_index::{disk_cache::*, queries::INDEX_SCHEMA_VERSION};
use vlie_store::Table;

fn write_class_stub_to_cache(
    jar_hash: [u8; 16],
    fqn: &str,
    stub: &ClassStub,
    cache_dir: &Path,
) -> Result<(), CacheError> {
    write_class_stubs_to_cache(&[(jar_hash, fqn, stub)], cache_dir)
}

/// REQ-3526: a layout change to either value requires a new shared
/// cache format and a matching fingerprint.
#[test]
fn wire_snapshot() {
    use vlie_binary_declarations::class_stub::{KotlinClassInfo, MemberKind, MemberStub, TypeRef};
    let mut stub = ClassStub::new("pkg.LongClassName".into());
    stub.superclass = Some(TypeRef::Single("java.lang.Object".into()));
    stub.interfaces
        .push(TypeRef::Single("java.lang.Runnable".into()));
    stub.members.push(MemberStub {
        name: "run".into(),
        kind: MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        ..Default::default()
    });
    stub.ambiguous_kotlin_function_members.push(0);
    stub.kotlin_info = Some(KotlinClassInfo {
        module_name: Some("fixture".into()),
        is_data: true,
        ..Default::default()
    });
    stub.read_notes.major = 65;
    stub.annotation_targets = Some(vec!["TYPE".into()]);
    let mut index = JarClassIndex::default();
    index.insert(stub.fqn.to_string(), "pkg/LongClassName.class".into());
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&(stub, index)).unwrap();
    assert_eq!(
        (
            CACHE_FORMAT_VERSION,
            DECL_INDEX_FORMAT_VERSION,
            xxhash_rust::xxh3::xxh3_64(&bytes)
        ),
        (94, 59, 7_160_608_510_108_094_130)
    );
}

#[test]
fn an_archive_index_locates_the_complete_annotated_stub() {
    let bytes = include_bytes!("../fixtures/nullability/Contested.class");
    let stub = vlie_class_file::parse_class_from_bytes(bytes).unwrap();
    let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
    let dir = default_cache_dir(None);
    let path = "Contested.class";
    let mut index = JarClassIndex::default();
    index.insert(stub.fqn.to_string(), path.into());
    let lease = open_library_store(&dir).unwrap();
    let entry = ArchiveIndexEntry {
        location: None,
        hash,
        release: Some(17),
        index: &index,
    };
    write_archive_indexes_with_leases(&[entry], vec![lease.publisher().unwrap()]).unwrap();
    write_class_stub_to_cache(hash, path, &stub, &dir).unwrap();

    let stored = read_archive_index(&hash, Some(17)).unwrap();
    let entry = stored.class_path_for("Contested").unwrap();
    assert_eq!(
        read_class_stub_from_cache(hash, entry, &dir).unwrap(),
        Some(stub)
    );
}

#[test]
fn unreadable_class_stubs_round_trip() {
    use vlie_binary_declarations::class_stub::UnreadableClass;

    let tmp = TempDir::new().unwrap();
    let _lease = open_library_store(tmp.path()).unwrap();
    let jar_hash = [1; 16];
    for (fqn, path, unreadable) in [
        (
            "pkg.Broken",
            "pkg/Broken.class",
            UnreadableClass::ParseFailed("class file too small".into()),
        ),
        (
            "pkg.Rejected",
            "pkg/Rejected.class",
            UnreadableClass::Rejected("default method found in version 51.0 classfile".into()),
        ),
    ] {
        let mut stub = ClassStub::new(fqn.into());
        stub.unreadable = Some(unreadable);
        write_class_stub_to_cache(jar_hash, path, &stub, tmp.path()).unwrap();
        assert_eq!(
            read_class_stub_from_cache(jar_hash, path, tmp.path()).unwrap(),
            Some(stub)
        );
    }
}

/// REQ-3526: an index stored by a build with another index schema or
/// stub format is under another key, so it is never read back.
#[test]
fn an_archive_index_key_follows_both_layout_versions() {
    let key = archive_index_key(&[1; 16], Some(8));
    for (schema, format) in [
        (INDEX_SCHEMA_VERSION - 1, CACHE_FORMAT_VERSION),
        (INDEX_SCHEMA_VERSION, CACHE_FORMAT_VERSION - 1),
    ] {
        assert_ne!(key, archive_index_key_of(&[1; 16], Some(8), schema, format));
    }
    assert!(key.starts_with(&[1; 16]));
}

#[test]
fn identical_archives_share_a_persisted_release_index() {
    use std::io::Write;

    let db = vlie_salsa::VlieDatabase::new();
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let original = tmp.path().join("original.jar");
    // The class name is new on every run, so is the content hash, and no
    // entry an earlier run left in the shared cache can answer the read.
    let name = tmp.path().file_name().unwrap().to_string_lossy();
    let name = name.trim_start_matches('.');
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&original).unwrap());
    zip.start_file(
        format!("p/{name}.class"),
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"class").unwrap();
    zip.finish().unwrap();
    let copy = tmp.path().join("copy.jar");
    std::fs::copy(&original, &copy).unwrap();
    let hash = *vlie_runtime::hash_classpath_entry_cached(&original)
        .unwrap()
        .as_bytes();
    let read = |path| {
        let entry = vlie_salsa::JarEntry::at_release(path, hash, 17);
        vlie_library_index::jar_class_index(&db, entry.jar_id(&db))
    };
    let index = read(original);
    assert!(!index.is_empty());
    assert!(std::sync::Arc::ptr_eq(&index, &read(copy)));
    vlie_library_index::drain_stub_cache();
    assert!(read_archive_index(&hash, Some(17)).unwrap() == *index);
}

#[test]
fn replacing_an_archive_preserves_other_paths_and_evicts_all_releases() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let lease = open_library_store(dir).unwrap();
    let store = lease.store();
    let entry = |name: &str, hash| vlie_salsa::JarEntry::new(dir.join(name), [hash; 16]);
    record_archives(dir, &[entry("a", 1), entry("copy", 1), entry("other", 2)]).unwrap();
    for hash in [[1; 16], [2; 16]] {
        write_class_stub_to_cache(hash, "A", &ClassStub::new("A".into()), dir).unwrap();
        for release in [None, Some(8), Some(17)] {
            store
                .write(|w| {
                    w.put(
                        Table::DeclIndex,
                        &archive_index_key(&hash, release),
                        &JarClassIndex::default(),
                    )?;
                    w.put(
                        Table::DeclIndex,
                        &vlie_library_index::symbol_cache::archive_symbols_key(
                            &hash, release, None,
                        ),
                        &vlie_library_index::library_symbols::LibrarySymbolIndex::default(),
                    )
                })
                .unwrap();
        }
    }
    let present = |hash| {
        let stub = read_class_stub_from_cache(hash, "A", dir)
            .unwrap()
            .is_some();
        for release in [None, Some(8), Some(17)] {
            assert_eq!(
                store
                    .get::<JarClassIndex>(Table::DeclIndex, &archive_index_key(&hash, release))
                    .is_some(),
                stub
            );
            assert_eq!(
                store
                    .get::<vlie_library_index::library_symbols::LibrarySymbolIndex>(
                        Table::DeclIndex,
                        &vlie_library_index::symbol_cache::archive_symbols_key(
                            &hash, release, None
                        ),
                    )
                    .is_some(),
                stub
            );
        }
        stub
    };
    record_archives(dir, &[entry("a", 3)]).unwrap();
    assert!(present([1; 16]));
    // No marker of a retirement refuses the content.
    let publishable = || {
        store
            .write(|w| w.archive_publishable(None, &[1; 16]))
            .unwrap()
    };
    assert!(publishable());
    // A publisher started before the last path changed holds a publisher lease.
    let delayed = lease.publisher().unwrap();
    record_archives(dir, &[entry("copy", 3)]).unwrap();
    assert!(!present([1; 16]));
    assert!(!publishable());
    // The delayed batch arrives after eviction and is rejected, pruning its marker.
    let stale = ClassStub::new("A".into());
    write_class_stubs_with_leases(
        &[StubEntry {
            location: None,
            hash: [1; 16],
            fqn: "A",
            stub: &stale,
        }],
        vec![delayed],
    )
    .unwrap();
    assert!(!present([1; 16]));
    assert!(publishable());
    assert!(present([2; 16]));
    invalidate_stale_cache(dir, &[[3; 16]]).unwrap();
    assert!(!present([2; 16]));
    // A checkout can bring back exactly the same bytes.
    record_archives(dir, &[entry("a", 1)]).unwrap();
    write_class_stub_to_cache([1; 16], "A", &ClassStub::new("A".into()), dir).unwrap();
    assert!(
        read_class_stub_from_cache([1; 16], "A", dir)
            .unwrap()
            .is_some()
    );
}

#[test]
fn write_and_read_class_stub() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path();
    let _lease = open_library_store(cache_dir).unwrap();
    let jar_hash = [1u8; 16];

    let mut stub = ClassStub::new(SmolStr::from("java.lang.String"));
    stub.members
        .push(vlie_binary_declarations::class_stub::MemberStub {
            name: "jvmMember".into(),
            ..Default::default()
        });
    stub.members
        .push(vlie_binary_declarations::class_stub::MemberStub {
            name: "kotlinMember".into(),
            kotlin_only: true,
            ..Default::default()
        });
    write_class_stub_to_cache(jar_hash, "java.lang.String", &stub, cache_dir).unwrap();

    let found = read_class_stub_from_cache(jar_hash, "java.lang.String", cache_dir)
        .unwrap()
        .unwrap();
    assert_eq!(found.fqn, "java.lang.String");
    assert_eq!(found.members, stub.members);
}

#[test]
fn read_missing_returns_none() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path();
    let jar_hash = [1u8; 16];

    let result = read_class_stub_from_cache(jar_hash, "java.lang.Object", cache_dir).unwrap();
    assert!(result.is_none());
}

/// REQ-3114: a cold read, of a cache directory this process hasn't
/// opened, neither opens nor writes its store, whichever table it
/// reads, so a query reading the cache stays pure; once the store is
/// opened outside every query, the same reads serve what it holds.
#[test]
fn a_cold_read_never_opens_the_store() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().join("cold");
    std::fs::create_dir_all(&cache_dir).unwrap();

    assert!(
        read_class_stub_from_cache([3; 16], "p.Cold", &cache_dir)
            .unwrap()
            .is_none()
    );
    assert!(read_jdk_module_descriptors(7, &cache_dir).is_none());
    assert!(opened_library_store(&cache_dir).is_none());
    assert_eq!(
        std::fs::read_dir(&cache_dir).unwrap().count(),
        0,
        "a cold read must not create the store's files"
    );

    let stub = ClassStub::new(SmolStr::from("p.Cold"));
    let lease = open_library_store(&cache_dir).unwrap();
    write_class_stub_to_cache([3; 16], "p.Cold", &stub, &cache_dir).unwrap();
    write_jdk_module_descriptors(7, &[], &cache_dir).unwrap();
    assert!(opened_library_store(&cache_dir).is_some());
    assert!(
        read_class_stub_from_cache([3; 16], "p.Cold", &cache_dir)
            .unwrap()
            .is_some()
    );
    assert_eq!(read_jdk_module_descriptors(7, &cache_dir), Some(Vec::new()));
    let descriptor = vlie_binary_archives::module_descriptor_from_class_bytes(include_bytes!(
        "../fixtures/modules/api/module-info.class"
    ))
    .unwrap();
    write_jdk_module_descriptors(7, std::slice::from_ref(&descriptor), &cache_dir).unwrap();
    assert_eq!(
        read_jdk_module_descriptors(7, &cache_dir),
        Some(vec![descriptor])
    );
    drop(lease);
    assert!(opened_library_store(&cache_dir).is_none());
}

#[test]
fn a_read_does_not_create_the_cache_directory() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().join("absent");

    let result = read_class_stub_from_cache([1; 16], "A", &cache_dir).unwrap();
    assert!(result.is_none());
    assert!(!cache_dir.exists());
}

/// REQ-1155: an archive whose hash is no longer on the classpath loses
/// its entries, and the others keep theirs.
#[test]
fn invalidate_stale_cache_removes_old() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path();
    let _lease = open_library_store(cache_dir).unwrap();
    let (kept, dropped) = ([1u8; 16], [2u8; 16]);

    write_class_stub_to_cache(kept, "A", &ClassStub::new(SmolStr::from("A")), cache_dir).unwrap();
    write_class_stub_to_cache(dropped, "B", &ClassStub::new(SmolStr::from("B")), cache_dir)
        .unwrap();

    invalidate_stale_cache(cache_dir, &[[4; 16], kept, kept]).unwrap();

    assert!(
        read_class_stub_from_cache(kept, "A", cache_dir)
            .unwrap()
            .is_some()
    );
    assert!(
        read_class_stub_from_cache(dropped, "B", cache_dir)
            .unwrap()
            .is_none()
    );
}

#[test]
fn clear_cache_drops_every_stub() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path();
    write_class_stub_to_cache([3; 16], "A", &ClassStub::new(SmolStr::from("A")), cache_dir)
        .unwrap();

    clear_cache(cache_dir).unwrap();
    assert!(vlie_store::inspect(cache_dir).unwrap().missing);
    let _lease = open_library_store(cache_dir).unwrap();

    assert!(
        read_class_stub_from_cache([3; 16], "A", cache_dir)
            .unwrap()
            .is_none()
    );
}

#[test]
fn library_maintenance_wrappers_preserve_reads_on_failure() {
    let dir = default_cache_dir(None);
    let hash = [19; 16];
    let lease = open_library_store(&dir).unwrap();
    write_class_stub_to_cache(
        hash,
        "Maintenance",
        &ClassStub::new(SmolStr::from("Maintenance")),
        &dir,
    )
    .unwrap();
    let status = library_cache_status().unwrap();
    assert_eq!(status.tables["stubs"].entries, 1);
    let alias = dir.join("..").join(dir.file_name().unwrap());
    assert!(matches!(
        clear_cache(&alias),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        clear_library_cache(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        compact_library_cache(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(
        read_class_stub_from_cache(hash, "Maintenance", &dir)
            .unwrap()
            .is_some()
    );
    let format_dir = library_cache_status().unwrap().path;
    let writer = std::fs::File::options()
        .read(true)
        .write(true)
        .open(format_dir.join("writer.lock"))
        .unwrap();
    writer.try_lock().unwrap();
    assert!(matches!(
        library_cache_status(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        clear_library_cache(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        compact_library_cache(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(
        read_class_stub_from_cache(hash, "Maintenance", &dir)
            .unwrap()
            .is_some()
    );
    writer.unlock().unwrap();
    let peer_lease = std::fs::File::open(format_dir.join("recovery.lock")).unwrap();
    peer_lease.try_lock_shared().unwrap();
    drop(lease);
    assert!(matches!(
        compact_library_cache(),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    assert!(matches!(
        clear_cache(&alias),
        Err(vlie_store::StoreError::ReadOnly { .. })
    ));
    peer_lease.unlock().unwrap();
    assert!(!compact_library_cache().unwrap().missing);
    assert!(library_cache_status().unwrap().last_compaction.is_some());
    let lease = open_library_store(&dir).unwrap();
    assert!(
        read_class_stub_from_cache(hash, "Maintenance", &dir)
            .unwrap()
            .is_some()
    );
    drop(lease);
    clear_library_cache().unwrap();
    assert!(library_cache_status().unwrap().missing);
    assert!(
        read_class_stub_from_cache(hash, "Maintenance", &dir)
            .unwrap()
            .is_none()
    );
    write_class_stub_to_cache(
        hash,
        "Maintenance",
        &ClassStub::new(SmolStr::from("Maintenance")),
        &dir,
    )
    .unwrap();
    clear_cache(&alias).unwrap();
    assert!(library_cache_status().unwrap().missing);
}

/// Concurrent writes of one entry must survive: the entry reads back as the
/// stub that was written, never as a mix of two writers' bytes.
#[test]
fn concurrent_writes_of_one_entry_stay_readable() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path().to_path_buf();
    let _lease = open_library_store(&cache_dir).unwrap();
    let jar_hash = [7u8; 16];

    std::thread::scope(|s| {
        for _ in 0..8 {
            let dir = cache_dir.clone();
            s.spawn(move || {
                let stub = ClassStub::new(SmolStr::from("java.lang.String"));
                write_class_stub_to_cache(jar_hash, "java.lang.String", &stub, &dir).unwrap();
            });
        }
    });

    let found = read_class_stub_from_cache(jar_hash, "java.lang.String", &cache_dir)
        .unwrap()
        .expect("the entry must exist and deserialize");
    assert_eq!(found.fqn, "java.lang.String");
}

#[test]
fn library_cache_lease_retires_when_dropped_and_reopens_cleanly() {
    let tmp = TempDir::new().unwrap();
    let cache_dir = tmp.path();
    let lease = open_library_store(cache_dir).unwrap();
    let weak = Arc::downgrade(lease.store());
    let stub = ClassStub::new(SmolStr::from("p.Leased"));
    write_class_stub_to_cache([9; 16], "p.Leased", &stub, cache_dir).unwrap();

    let reader = opened_library_store(cache_dir).expect("live reader lease");
    drop(lease);
    assert!(weak.upgrade().is_some(), "reader lease keeps store alive");
    assert_eq!(
        read_class_stub_from_cache([9; 16], "p.Leased", cache_dir).unwrap(),
        Some(stub.clone())
    );

    drop(reader);
    assert!(
        weak.upgrade().is_none(),
        "idle store retires once last lease drops"
    );
    assert!(opened_library_store(cache_dir).is_none());
    assert!(!vlie_store::compact(cache_dir).unwrap().missing);

    let reopened = open_library_store(cache_dir).unwrap();
    assert_eq!(
        read_class_stub_from_cache([9; 16], "p.Leased", cache_dir).unwrap(),
        Some(stub)
    );
    drop(reopened);
}
