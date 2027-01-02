// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use tempfile::TempDir;
use vlie_library_index::disk_cache::open_library_store;
use vlie_library_index::{
    disk_cache::CACHE_FORMAT_VERSION, library_symbols::LibrarySymbolIndex,
    queries::INDEX_SCHEMA_VERSION, symbol_cache::*,
};
use vlie_store::{PublisherLease, Table};

/// REQ-3526: a stored symbol index of another layout would decode into
/// wrong data, so its layout is pinned: a change to an entry, a kind or
/// the index that leaves the schema version alone fails here.
#[test]
fn wire_snapshot() {
    use vlie_library_index::library_symbols::{LibrarySymbolEntry, LibrarySymbolKind as Kind};
    let kinds = [
        Kind::Class,
        Kind::Interface,
        Kind::Enum,
        Kind::Record,
        Kind::Annotation,
        Kind::Object,
        Kind::Method,
        Kind::Field,
        Kind::Property,
        Kind::EnumConstant,
    ];
    let index = LibrarySymbolIndex::from_parts(
        kinds
            .into_iter()
            .map(|kind| LibrarySymbolEntry {
                name: "Name".into(),
                container: "p.Outer".into(),
                kind,
            })
            .collect(),
        super::library_callable_table_contract::sample(),
    );
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&index).unwrap();
    assert_eq!(
        (
            LIBRARY_SYMBOL_SCHEMA_VERSION,
            xxhash_rust::xxh3::xxh3_64(&bytes)
        ),
        (3, 11_228_928_335_576_470_021)
    );
}

/// REQ-3526: a symbol index is under its own key, which follows each
/// layout version, the release and the source set, and which the class
/// index's key never equals.
#[test]
fn a_key_follows_every_layout_input() {
    let versions = [
        LIBRARY_SYMBOL_SCHEMA_VERSION,
        INDEX_SCHEMA_VERSION,
        CACHE_FORMAT_VERSION,
    ];
    let key = archive_symbols_key(&[1; 16], Some(8), None);
    assert_eq!(
        key,
        archive_value_key_of(&[1; 16], SYMBOLS, Some(8), None, versions)
    );
    for at in 0..versions.len() {
        let mut older = versions;
        older[at] -= 1;
        assert_ne!(
            key,
            archive_value_key_of(&[1; 16], SYMBOLS, Some(8), None, older)
        );
    }
    let others = [
        archive_symbols_key(&[1; 16], None, None),
        archive_symbols_key(&[1; 16], Some(9), None),
        archive_symbols_key(&[1; 16], Some(8), Some("commonMain")),
        archive_symbols_key(&[1; 16], None, Some("commonMain")),
        archive_symbols_key(&[2; 16], Some(8), None),
    ];
    for other in &others {
        assert_ne!(&key, other);
    }
    let references = archive_references_key(&[1; 16], Some(8), None);
    assert!(references.starts_with(&[1; 16]));
    assert_ne!(references, key);
    assert!(key.starts_with(&[1; 16]));
    assert_ne!(
        key,
        vlie_library_index::disk_cache::archive_index_key(&[1; 16], Some(8))
    );
}

/// REQ-3526: the layout of stored class references is pinned as the
/// symbol index's is.
#[test]
fn references_wire_snapshot() {
    let mut collector = vlie_class_file::class_references::Collector::default();
    // A constant pool of the one text entry `p/A` and a class it names.
    let pool = b"\0\0\0\0\0\0\0\0\0\x03\x01\0\x03p/A\x07\0\x01";
    collector.class_file(pool);
    let references = collector.finish();
    assert!(references.may_name(vlie_class_file::top_level_class_key("p/A")));
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&references).unwrap();
    assert_eq!(
        (
            CLASS_REFERENCES_SCHEMA_VERSION,
            xxhash_rust::xxh3::xxh3_64(&bytes)
        ),
        (1, 6_209_185_843_854_524_965)
    );
}

/// REQ-1322, REQ-7432: an archive's symbol index reaches the shared
/// cache, an empty one too, and is read back for its release and source
/// set alone.
#[test]
fn an_index_is_cached_by_archive_content() {
    use std::io::Write;

    let db = vlie_salsa::VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("lib.jar");
    // A class name no earlier run filed, so no entry in the shared cache
    // answers the first read.
    let name = tmp.path().file_name().unwrap().to_string_lossy();
    let name = name.trim_start_matches('.').replace(['-', '.'], "_");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    zip.start_file(
        format!("p/Sym{name}.class"),
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"class").unwrap();
    zip.finish().unwrap();
    let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
        .unwrap()
        .as_bytes();
    let _lease = vlie_library_index::open_stub_cache();
    assert!(read_archive_symbols(&hash, None, None).is_none());

    let entry = vlie_salsa::JarEntry::new(path, hash);
    let built = vlie_library_index::jar_symbol_index(&db, entry.jar_id(&db));
    assert_eq!(
        built
            .entries()
            .iter()
            .map(|e| e.qualified_name())
            .collect::<Vec<_>>(),
        [format!("p.Sym{name}")]
    );
    vlie_library_index::drain_stub_cache();
    assert_eq!(
        read_archive_symbols(&hash, None, None).as_ref(),
        Some(&*built)
    );
    assert!(read_archive_symbols(&hash, Some(8), None).is_none());
    assert!(read_archive_symbols(&hash, None, Some("commonMain")).is_none());
}

/// REQ-1322: replacing an archive retires its symbol indexes, at every
/// release and source set, with its other entries, and a write that
/// arrives after the retirement is dropped.
#[test]
fn retiring_an_archive_drops_its_symbol_indexes() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let lease = open_library_store(dir).unwrap();
    let store = lease.store();
    let entry = |hash| vlie_salsa::JarEntry::new(dir.join("a"), [hash; 16]);
    vlie_library_index::disk_cache::record_archives(dir, &[entry(1)]).unwrap();
    let value = ArchiveValue::Symbols(Arc::default());
    let variants = [(None, None), (Some(8), None), (None, Some("commonMain"))];
    let write = |hash: u8, publisher: Option<PublisherLease>| {
        let archives: Vec<_> = variants
            .iter()
            .map(|&(release, source_set)| ArchiveEntry {
                location: None,
                hash: [hash; 16],
                release,
                source_set,
                value: &value,
            })
            .collect();
        store
            .publish_with_leases(publisher.into_iter().collect(), |w| {
                put_archive_values(w, &archives)
            })
            .unwrap();
    };
    let present = |hash: u8| {
        variants.iter().all(|&(release, source_set)| {
            store
                .get::<LibrarySymbolIndex>(
                    Table::DeclIndex,
                    &archive_symbols_key(&[hash; 16], release, source_set),
                )
                .is_some()
        })
    };
    write(1, None);
    assert!(present(1));
    let delayed = lease.publisher().unwrap();
    vlie_library_index::disk_cache::record_archives(dir, &[entry(2)]).unwrap();
    assert!(!present(1));
    write(1, Some(delayed));
    assert!(!present(1));
    // No marker of its retirement is left.
    assert!(
        store
            .write(|w| w.archive_publishable(None, &[1; 16]))
            .unwrap()
    );
}
