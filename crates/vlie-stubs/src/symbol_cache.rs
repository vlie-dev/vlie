// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the shared library cache keeps of an archive's classes beside its
//! class index, each as one value of the `decl_index` table: the archive's
//! [`LibrarySymbolIndex`] (SPC-0270, REQ-1322, REQ-7432) and its
//! [`ClassReferences`]. The key holds the archive's content, target release
//! and source set. The content hash leads it, so retiring an archive deletes
//! these values with its stubs and class indexes.

use std::sync::Arc;

use vlie_store::{PublisherLease, Table, Writer};

use crate::class_references::ClassReferences;
use crate::disk_cache::{
    CACHE_FORMAT_VERSION, CacheError, default_cache_dir, opened_library_store,
};
use crate::library_symbols::LibrarySymbolIndex;
use crate::queries::INDEX_SCHEMA_VERSION;

/// The layout of the archive symbol indexes in `decl_index`. It is part of
/// each index's key, so it changes only with the declarations an index
/// holds or the way it stores them.
// 1: types, and members with their kinds.
// 2: the top-level Kotlin declarations by name and by receiver.
// 3: a mapped JVM class is a receiver under its Kotlin name.
pub(crate) const LIBRARY_SYMBOL_SCHEMA_VERSION: u32 = 3;

/// The layout of the archives' class references in `decl_index`, and the
/// names they take in, as [`LIBRARY_SYMBOL_SCHEMA_VERSION`] is the symbol
/// indexes'.
// 1: every class name of the constant pools.
pub(crate) const CLASS_REFERENCES_SCHEMA_VERSION: u32 = 1;

/// The marker that follows the content hash in a symbol index's key.
const SYMBOLS: &[u8; 8] = b"symbols\0";
/// The marker that follows it in the key of an archive's class references.
const REFERENCES: &[u8; 8] = b"classref";

/// One value read out of an archive's classes.
pub(crate) enum ArchiveValue {
    Symbols(Arc<LibrarySymbolIndex>),
    References(Arc<ClassReferences>),
}

/// One archive's value to store: the archive's optional location identity,
/// content hash, target release and source set, and the value built from it.
pub(crate) struct ArchiveEntry<'a> {
    pub(crate) location: Option<[u8; 16]>,
    pub(crate) hash: [u8; 16],
    pub(crate) release: Option<u16>,
    pub(crate) source_set: Option<&'a str>,
    pub(crate) value: &'a ArchiveValue,
}

/// The cached symbol index of the archive with this content, target release
/// and source set, once its FST and the runs it names check out.
pub(crate) fn read_archive_symbols(
    hash: &[u8; 16],
    release: Option<u16>,
    source_set: Option<&str>,
) -> Option<LibrarySymbolIndex> {
    let reader = opened_library_store(&default_cache_dir(None))?;
    let index: LibrarySymbolIndex = reader.store().get(
        Table::DeclIndex,
        &archive_symbols_key(hash, release, source_set),
    )?;
    index.verified()
}

/// The cached class references of the archive with this content, target
/// release and source set.
pub(crate) fn read_archive_references(
    hash: &[u8; 16],
    release: Option<u16>,
    source_set: Option<&str>,
) -> Option<ClassReferences> {
    opened_library_store(&default_cache_dir(None))?.store().get(
        Table::DeclIndex,
        &archive_references_key(hash, release, source_set),
    )
}

/// Write every one of `archives` under mandatory `publishers` (all belonging to
/// one open library store) in one transaction (REQ-3114), pruning any
/// retirement markers no remaining publisher lease can still need. A value of
/// content a classpath scan retired is skipped.
pub(crate) fn write_archive_values_with_leases(
    archives: &[ArchiveEntry<'_>],
    publishers: Vec<PublisherLease>,
) -> Result<(), CacheError> {
    let Some(first) = publishers.first() else {
        return Ok(());
    };
    let store = Arc::clone(first.store());
    store.publish_with_leases(publishers, |w| put_archive_values(w, archives))?;
    Ok(())
}

fn put_archive_values(
    w: &mut Writer<'_, '_>,
    archives: &[ArchiveEntry<'_>],
) -> Result<(), vlie_store::StoreError> {
    for archive in archives {
        if !w.archive_publishable(archive.location.as_ref(), &archive.hash)? {
            continue;
        }
        let (hash, release, source_set) = (&archive.hash, archive.release, archive.source_set);
        match archive.value {
            ArchiveValue::Symbols(index) => w.put(
                Table::DeclIndex,
                &archive_symbols_key(hash, release, source_set),
                &**index,
            )?,
            ArchiveValue::References(references) => w.put(
                Table::DeclIndex,
                &archive_references_key(hash, release, source_set),
                &**references,
            )?,
        }
    }
    Ok(())
}

/// Whether the archive with this content has a class with Kotlin metadata,
/// as an earlier search of its class files found.
pub(crate) fn read_kotlin_classes(hash: &[u8; 16]) -> Option<bool> {
    opened_library_store(&default_cache_dir(None))?
        .store()
        .get(Table::DeclIndex, &kotlin_classes_key(hash))
}

/// One Kotlin-class presence answer queued for persistence under its archive
/// hash and optional classpath location identity.
pub(crate) struct KotlinClassesEntry {
    pub(crate) location: Option<[u8; 16]>,
    pub(crate) hash: [u8; 16],
    pub(crate) found: bool,
}

/// Write the answer of each search of an archive's class files for Kotlin
/// metadata under mandatory `publishers` (all belonging to one open library
/// store) in one transaction, pruning any retirement markers no remaining
/// publisher lease can still need. One about content a classpath scan retired
/// is skipped.
pub(crate) fn write_kotlin_classes_with_leases(
    answers: &[KotlinClassesEntry],
    publishers: Vec<PublisherLease>,
) -> Result<(), CacheError> {
    let Some(first) = publishers.first() else {
        return Ok(());
    };
    let store = Arc::clone(first.store());
    store.publish_with_leases(publishers, |w| {
        for entry in answers {
            if w.archive_publishable(entry.location.as_ref(), &entry.hash)? {
                w.put(
                    Table::DeclIndex,
                    &kotlin_classes_key(&entry.hash),
                    &entry.found,
                )?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

/// The key of an archive's answer in `decl_index`. The content hash leads, so
/// retiring the archive deletes it, and the marker is in no other key.
fn kotlin_classes_key(hash: &[u8; 16]) -> Vec<u8> {
    [&hash[..], b"kotlin classes\0"].concat()
}

pub(crate) fn archive_symbols_key(
    hash: &[u8; 16],
    release: Option<u16>,
    source_set: Option<&str>,
) -> Vec<u8> {
    archive_value_key_of(
        hash,
        SYMBOLS,
        release,
        source_set,
        [
            LIBRARY_SYMBOL_SCHEMA_VERSION,
            INDEX_SCHEMA_VERSION,
            CACHE_FORMAT_VERSION,
        ],
    )
}

fn archive_references_key(
    hash: &[u8; 16],
    release: Option<u16>,
    source_set: Option<&str>,
) -> Vec<u8> {
    archive_value_key_of(
        hash,
        REFERENCES,
        release,
        source_set,
        [
            CLASS_REFERENCES_SCHEMA_VERSION,
            INDEX_SCHEMA_VERSION,
            CACHE_FORMAT_VERSION,
        ],
    )
}

/// The key of an archive's value for the `versions` of its own schema, the
/// class index schema and the stub format. The content hash leads, as in the
/// class index's key, so retiring an archive deletes both by prefix. The
/// value's marker follows, which no class index key holds at its length,
/// then the versions, so a value of another build's layout is never read
/// back, then the release and the source set, each behind a presence byte so
/// none runs into another.
fn archive_value_key_of(
    hash: &[u8; 16],
    marker: &[u8; 8],
    release: Option<u16>,
    source_set: Option<&str>,
    versions: [u32; 3],
) -> Vec<u8> {
    let mut key = hash.to_vec();
    key.extend_from_slice(marker);
    for version in versions {
        key.extend_from_slice(&version.to_be_bytes());
    }
    match release {
        Some(release) => {
            key.push(1);
            key.extend_from_slice(&release.to_be_bytes());
        }
        None => key.push(0),
    }
    if let Some(source_set) = source_set {
        key.push(1);
        key.extend_from_slice(source_set.as_bytes());
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_cache::open_library_store;
    use tempfile::TempDir;

    /// REQ-3526: a stored symbol index of another layout would decode into
    /// wrong data, so its layout is pinned: a change to an entry, a kind or
    /// the index that leaves the schema version alone fails here.
    #[test]
    fn wire_snapshot() {
        use crate::library_symbols::{LibrarySymbolEntry, LibrarySymbolKind as Kind};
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
            crate::library_callables::sample(),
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
        assert_ne!(key, crate::disk_cache::archive_index_key(&[1; 16], Some(8)));
    }

    /// REQ-3526: the layout of stored class references is pinned as the
    /// symbol index's is.
    #[test]
    fn references_wire_snapshot() {
        let mut collector = crate::class_references::Collector::default();
        // A constant pool of the one text entry `p/A` and a class it names.
        let pool = b"\0\0\0\0\0\0\0\0\0\x03\x01\0\x03p/A\x07\0\x01";
        collector.class_file(pool);
        let references = collector.finish();
        assert!(references.may_name(crate::top_level_class_key("p/A")));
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
        let hash = *vlie_common::ContentHash::of_archive(&path)
            .unwrap()
            .as_bytes();
        let _lease = crate::open_stub_cache();
        assert!(read_archive_symbols(&hash, None, None).is_none());

        let entry = vlie_salsa::JarEntry::new(path, hash);
        let built = crate::jar_symbol_index(&db, entry.jar_id(&db));
        assert_eq!(
            built
                .entries()
                .iter()
                .map(|e| e.qualified_name())
                .collect::<Vec<_>>(),
            [format!("p.Sym{name}")]
        );
        crate::drain_stub_cache();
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
        crate::disk_cache::record_archives(dir, &[entry(1)]).unwrap();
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
        crate::disk_cache::record_archives(dir, &[entry(2)]).unwrap();
        assert!(!present(1));
        write(1, Some(delayed));
        assert!(!present(1));
        assert!(!store.write(|w| w.archive_retired(&[1; 16])).unwrap());
    }
}
