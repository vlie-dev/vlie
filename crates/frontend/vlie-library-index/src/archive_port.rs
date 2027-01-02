// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Adapter routing archive-backed queries through [`vlie_salsa::ClassArchiveReader`]
//! when a database has a reader installed and the reader owns the archive path.

use std::path::Path;
use std::sync::Arc;

use vlie_binary_archives::jar::JarClassIndex;
use vlie_binary_declarations::class_stub::ClassStub;
use vlie_class_file::class_references::ClassReferences;
use vlie_salsa::{ArchiveLookup, Db, JarId};

use crate::library_callables::CallablesBuilder;
use crate::library_symbols::{LibrarySymbolIndex, library_class_name};
use crate::queries::{IndexState, has_kotlin_metadata, parse_stub_from_bytes};

/// Resolves a class stub through the installed [`vlie_salsa::ClassArchiveReader`].
///
/// Returns `None` when no reader is installed or the reader does not manage
/// `jar`, letting callers fall back to disk adapters. Returns `Some(stub)`
/// when the reader owns `jar` (including `Some(None)` on absent entries or
/// stale content hashes so disk adapters are never consulted).
pub(crate) fn lookup_stub<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    path_str: &str,
) -> Option<Option<Arc<ClassStub>>> {
    let reader = db.class_archive_reader()?;
    let jar_path = jar.path(db);
    let archive = Path::new(jar_path.as_str());
    match reader.read_class_bytes(archive, jar.hash(db), path_str) {
        ArchiveLookup::Found(bytes) => Some(parse_stub_from_bytes(archive, path_str, &bytes)),
        ArchiveLookup::Missing { .. } => Some(None),
        ArchiveLookup::Unhandled => None,
    }
}

/// Builds a [`JarClassIndex`] and its [`IndexState`] through the installed
/// [`vlie_salsa::ClassArchiveReader`].
///
/// Returns `None` when no reader is installed or the reader does not manage
/// `jar`.
pub(crate) fn class_index_view<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
) -> Option<(Arc<JarClassIndex>, IndexState)> {
    let reader = db.class_archive_reader()?;
    let jar_path = jar.path(db);
    let archive = Path::new(jar_path.as_str());
    let hash = jar.hash(db);
    match reader.class_entries(archive, hash, jar.release(db)) {
        ArchiveLookup::Found(entries) => {
            let mut index = JarClassIndex::default();
            for (fqn, entry_path) in entries {
                index.insert(fqn.to_string(), entry_path.to_string());
            }
            let index = match jar.source_set(db) {
                Some(source_set) => Arc::new(index.source_set(source_set)),
                None => Arc::new(index),
            };
            let state = if hash == [0; 16] {
                IndexState::Unhashed
            } else {
                IndexState::Current
            };
            Some((index, state))
        }
        ArchiveLookup::Missing { replaced: true } => Some((Arc::default(), IndexState::Replaced)),
        ArchiveLookup::Missing { replaced: false } => {
            Some((Arc::default(), IndexState::Unreadable))
        }
        ArchiveLookup::Unhandled => None,
    }
}

/// Checks whether a port-managed archive has any class carrying Kotlin
/// metadata without touching disk or persistent caches.
pub(crate) fn has_kotlin_classes<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    classes: &JarClassIndex,
) -> Option<bool> {
    let reader = db.class_archive_reader()?;
    let jar_path = jar.path(db);
    let archive = Path::new(jar_path.as_str());
    let hash = jar.hash(db);
    match reader.class_entries(archive, hash, jar.release(db)) {
        ArchiveLookup::Unhandled => return None,
        ArchiveLookup::Missing { .. } => return Some(true),
        ArchiveLookup::Found(_) => {}
    }
    let mut complete = true;
    for (binary, entry) in classes.iter() {
        db.unwind_if_revision_cancelled();
        if library_class_name(binary).is_none() {
            continue;
        }
        match reader.read_class_bytes(archive, hash, entry.path()) {
            ArchiveLookup::Found(bytes) if has_kotlin_metadata(&bytes) => return Some(true),
            ArchiveLookup::Found(_) => {}
            ArchiveLookup::Missing { replaced: true } => return Some(true),
            ArchiveLookup::Missing { replaced: false } | ArchiveLookup::Unhandled => {
                complete = false;
            }
        }
    }
    Some(!complete)
}

/// Builds a [`LibrarySymbolIndex`] for a port-managed archive without touching
/// disk or persistent caches.
pub(crate) fn symbol_index<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    classes: &JarClassIndex,
) -> Option<Arc<LibrarySymbolIndex>> {
    let reader = db.class_archive_reader()?;
    let jar_path = jar.path(db);
    let archive = Path::new(jar_path.as_str());
    let hash = jar.hash(db);
    match reader.class_entries(archive, hash, jar.release(db)) {
        ArchiveLookup::Unhandled => return None,
        ArchiveLookup::Missing { .. } => return Some(Arc::new(LibrarySymbolIndex::default())),
        ArchiveLookup::Found(_) => {}
    }
    let mut entries = Vec::new();
    let mut callables = CallablesBuilder::default();
    let facades = classes.module_facades();
    for (binary, entry) in classes.iter() {
        db.unwind_if_revision_cancelled();
        let Some(name) = library_class_name(binary) else {
            continue;
        };
        let builtin = entry
            .path()
            .strip_prefix(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX);
        let decoded;
        let stub = match builtin {
            Some(fqn) => classes.builtin_stub(fqn),
            None => {
                decoded = match reader.read_class_bytes(archive, hash, entry.path()) {
                    ArchiveLookup::Found(bytes) => {
                        parse_stub_from_bytes(archive, entry.path(), &bytes)
                    }
                    ArchiveLookup::Missing { .. } | ArchiveLookup::Unhandled => None,
                };
                decoded.as_deref()
            }
        };
        let stub = stub.filter(|stub| !stub.parse_failed());
        crate::library_symbols::class_entries(&name, stub, &mut entries);
        if let Some(stub) = stub
            && (builtin.is_some()
                || facades
                    .as_ref()
                    .is_none_or(|named| named.contains(binary.as_str())))
        {
            callables.add(binary, stub);
        }
    }
    Some(Arc::new(LibrarySymbolIndex::from_parts(
        entries,
        callables.finish(),
    )))
}

/// Collects [`ClassReferences`] for a port-managed archive without touching
/// disk or persistent caches.
pub(crate) fn class_references<'db>(
    db: &'db dyn Db,
    jar: JarId<'db>,
    classes: &JarClassIndex,
) -> Option<Arc<ClassReferences>> {
    let reader = db.class_archive_reader()?;
    let jar_path = jar.path(db);
    let archive = Path::new(jar_path.as_str());
    let hash = jar.hash(db);
    let mut collector = vlie_class_file::class_references::Collector::default();
    match reader.class_entries(archive, hash, jar.release(db)) {
        ArchiveLookup::Unhandled => return None,
        ArchiveLookup::Missing { replaced } => {
            if replaced {
                collector.open();
            }
            return Some(Arc::new(collector.finish()));
        }
        ArchiveLookup::Found(_) => {}
    }
    for (binary, entry) in classes.iter() {
        db.unwind_if_revision_cancelled();
        collector.declare(binary);
        if entry
            .path()
            .starts_with(vlie_binary_archives::jar::BUILTINS_SENTINEL_PREFIX)
        {
            if !binary.starts_with("kotlin.") {
                collector.open();
            }
            continue;
        }
        match reader.read_class_bytes(archive, hash, entry.path()) {
            ArchiveLookup::Found(bytes) => collector.class_file(&bytes),
            ArchiveLookup::Missing { replaced: true } => collector.open(),
            ArchiveLookup::Missing { replaced: false } | ArchiveLookup::Unhandled => {}
        }
    }
    Some(Arc::new(collector.finish()))
}
