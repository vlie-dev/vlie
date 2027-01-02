// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the shared library cache keeps of an archive's classes beside its
//! class index, each as one value of the `decl_index` table: the archive's
//! [`LibrarySymbolIndex`] (SPC-0270, REQ-1322, REQ-7432) and its
//! [`vlie_class_file::class_references::ClassReferences`]. The key holds the
//! archive's content, target release and source set. The content hash leads
//! it, so retiring an archive deletes
//! these values with its stubs and class indexes.

use std::sync::Arc;

use vlie_store::{PublisherLease, Table, Writer};

use crate::disk_cache::{
    CACHE_FORMAT_VERSION, CacheError, default_cache_dir, opened_library_store,
};
use crate::library_symbols::LibrarySymbolIndex;
use crate::queries::INDEX_SCHEMA_VERSION;
use vlie_class_file::class_references::ClassReferences;

/// The layout of the archive symbol indexes in `decl_index`. It is part of
/// each index's key, so it changes only with the declarations an index
/// holds or the way it stores them.
// 1: types, and members with their kinds.
// 2: the top-level Kotlin declarations by name and by receiver.
// 3: a mapped JVM class is a receiver under its Kotlin name.
// 4: decoded metadata identifies facades, and source members keep dollars.
// 5: class ownership and literal dollar spellings follow declared members.
pub const LIBRARY_SYMBOL_SCHEMA_VERSION: u32 = 5;

/// The layout of the archives' class references in `decl_index`, and the
/// names they take in, as [`LIBRARY_SYMBOL_SCHEMA_VERSION`] is the symbol
/// indexes'.
// 1: every class name of the constant pools.
pub const CLASS_REFERENCES_SCHEMA_VERSION: u32 = 1;

/// The marker that follows the content hash in a symbol index's key.
pub const SYMBOLS: &[u8; 8] = b"symbols\0";
/// The marker that follows it in the key of an archive's class references.
const REFERENCES: &[u8; 8] = b"classref";
/// The marker and schema of the Kotlin class-presence fact.
const KOTLIN_PRESENCE: &[u8; 8] = b"kotlin\0\0";
// 2: include classes whose written name contains dollar-digit segments.
const KOTLIN_PRESENCE_SCHEMA_VERSION: u32 = 2;

/// One value read out of an archive's classes.
pub enum ArchiveValue {
    Symbols(Arc<LibrarySymbolIndex>),
    References(Arc<ClassReferences>),
    KotlinClasses(bool),
}

/// One archive's value to store: the archive's optional location identity,
/// content hash, target release and source set, and the value built from it.
pub struct ArchiveEntry<'a> {
    pub location: Option<[u8; 16]>,
    pub hash: [u8; 16],
    pub release: Option<u16>,
    pub source_set: Option<&'a str>,
    pub value: &'a ArchiveValue,
}

/// The cached symbol index of the archive with this content, target release
/// and source set, once its FST and the runs it names check out.
pub fn read_archive_symbols(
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
pub fn read_archive_references(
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
pub fn write_archive_values_with_leases(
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

pub fn put_archive_values(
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
            ArchiveValue::KotlinClasses(found) => w.put(
                Table::DeclIndex,
                &kotlin_classes_key(hash, release, source_set),
                found,
            )?,
        }
    }
    Ok(())
}

/// Whether the archive's class view has a class with Kotlin metadata, as
/// an earlier search of that view found.
pub fn read_kotlin_classes(
    hash: &[u8; 16],
    release: Option<u16>,
    source_set: Option<&str>,
) -> Option<bool> {
    opened_library_store(&default_cache_dir(None))?.store().get(
        Table::DeclIndex,
        &kotlin_classes_key(hash, release, source_set),
    )
}

fn kotlin_classes_key(hash: &[u8; 16], release: Option<u16>, source_set: Option<&str>) -> Vec<u8> {
    archive_value_key_of(
        hash,
        KOTLIN_PRESENCE,
        release,
        source_set,
        [
            KOTLIN_PRESENCE_SCHEMA_VERSION,
            INDEX_SCHEMA_VERSION,
            CACHE_FORMAT_VERSION,
        ],
    )
}

pub fn archive_symbols_key(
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

pub fn archive_references_key(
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
pub fn archive_value_key_of(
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
