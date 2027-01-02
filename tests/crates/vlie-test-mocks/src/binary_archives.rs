// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Binary archive substitutes and byte-level class fixtures.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::FxHashMap;
use vlie_core::ContentHash;
use vlie_salsa::{
    BinaryArchive, ClasspathInput, Db, JarEntry, LibraryBinaries, LibraryBinaryReader,
};

/// An immutable in-memory binary archive view. Entries absent from this
/// view are unreadable, with no filesystem fallback.
#[derive(Default)]
pub struct MemoryBinaryArchiveReader {
    archives: FxHashMap<PathBuf, Arc<[u8]>>,
    reads: Arc<AtomicU64>,
}

impl MemoryBinaryArchiveReader {
    /// Adds an already encoded archive and returns its scanned classpath entry.
    pub fn insert_archive(&mut self, path: PathBuf, bytes: &[u8]) -> JarEntry {
        let hash = ContentHash::of_archive_bytes(bytes);
        self.archives.insert(path.clone(), Arc::from(bytes));
        JarEntry::new(path, *hash.as_bytes())
    }

    /// Adds a ZIP archive of the supplied entry bytes.
    ///
    /// # Panics
    /// If a fixture entry cannot be encoded as ZIP.
    pub fn insert_zip(&mut self, path: PathBuf, entries: &[(&str, &[u8])]) -> JarEntry {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("start fixture archive entry");
            zip.write_all(bytes).expect("write fixture archive entry");
        }
        let bytes = zip.finish().expect("finish fixture archive").into_inner();
        self.insert_archive(path, &bytes)
    }

    /// Damage the first local ZIP header while keeping the central directory
    /// intact. Returns the scanned identity of the corrupt archive.
    ///
    /// # Panics
    /// If `path` is not a fixture ZIP starting with a local header.
    pub fn corrupt_first_local_header(&mut self, path: &Path) -> JarEntry {
        let bytes = Arc::make_mut(self.archives.get_mut(path).expect("fixture archive"));
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        bytes[0] = 0;
        JarEntry::new(
            path.to_path_buf(),
            *ContentHash::of_archive_bytes(bytes).as_bytes(),
        )
    }

    /// The number of archive reads, shared with the installed reader.
    pub fn read_counter(&self) -> Arc<AtomicU64> {
        self.reads.clone()
    }

    /// Installs this view and the listed entries in `db`, preserving the
    /// classpath's independent attached source reader.
    pub fn install(self, db: &mut dyn Db, entries: Vec<JarEntry>) {
        let sources = db.classpath().and_then(|cp| cp.library_sources(db).clone());
        let cp = ClasspathInput::builder(entries.into())
            .library_sources(sources)
            .library_binaries(Some(LibraryBinaries::new(Arc::new(self))))
            .durability(vlie_salsa::Durability::HIGH)
            .new(db);
        db.set_classpath(cp);
    }
}

impl LibraryBinaryReader for MemoryBinaryArchiveReader {
    fn read_archive(&self, path: &Path, _: [u8; 16]) -> BinaryArchive {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.archives
            .get(path)
            .cloned()
            .map_or(BinaryArchive::Unreadable, BinaryArchive::Bytes)
    }
}

/// The class file of the public abstract class `name`, a binary name, with
/// the public abstract `methods`, each a name and a descriptor, and with no
/// `MethodParameters` and no debug information but the `SourceFile` attribute
/// that names `source_file`.
pub fn abstract_class(name: &str, source_file: &str, methods: &[(&str, &str)]) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut pool = vec![
        utf8(name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("SourceFile"),
        utf8(source_file),
    ];
    for (method, descriptor) in methods {
        pool.push(utf8(method));
        pool.push(utf8(descriptor));
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(0x0421u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0]);
    out.extend((methods.len() as u16).to_be_bytes());
    // Each method's name and descriptor follow the class and source entries.
    for index in (7u16..).step_by(2).take(methods.len()) {
        out.extend(0x0401u16.to_be_bytes());
        out.extend(index.to_be_bytes());
        out.extend((index + 1).to_be_bytes());
        out.extend([0, 0]);
    }
    // The one class attribute, `SourceFile`, of two bytes: its name's index.
    out.extend([0, 1, 0, 5, 0, 0, 0, 2, 0, 6]);
    out
}

/// A class file `name`, `p/Gate`, of major version `major`, extending
/// `java/lang/Object`, with no members.
pub fn class_file(name: &str, major: u16) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    bytes.extend_from_slice(&major.to_be_bytes());
    bytes.extend_from_slice(&5u16.to_be_bytes());
    for (index, text) in [(2u16, name), (4, "java/lang/Object")] {
        bytes.push(7);
        bytes.extend_from_slice(&index.to_be_bytes());
        bytes.push(1);
        bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }
    // public super, this #1, super #3, and nothing else.
    for value in [0x21u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

/// A Java 8 class with explicit InnerClasses entries and optional
/// EnclosingMethod class. Each entry supplies the binary name, declaring
/// outer (if a member), and declared simple name (if named).
pub fn class_with_inner_classes(
    name: &str,
    entries: &[(&str, Option<&str>, Option<&str>)],
    enclosing: Option<&str>,
) -> Vec<u8> {
    let entries: Vec<_> = entries
        .iter()
        .map(|&(inner, outer, simple)| (inner, outer, simple, 0x0009))
        .collect();
    class_with_inner_class_flags(name, &entries, enclosing)
}

/// Like `class_with_inner_classes`, with explicit InnerClasses access flags.
pub fn class_with_inner_class_flags(
    name: &str,
    entries: &[(&str, Option<&str>, Option<&str>, u16)],
    enclosing: Option<&str>,
) -> Vec<u8> {
    let mut bytes = class_file(name, 52);
    let mut pool = Vec::new();
    let mut next = 5u16;
    fn utf8(pool: &mut Vec<u8>, next: &mut u16, text: &str) -> u16 {
        let slot = *next;
        *next += 1;
        pool.push(1);
        pool.extend((text.len() as u16).to_be_bytes());
        pool.extend(text.as_bytes());
        slot
    }
    fn class(pool: &mut Vec<u8>, next: &mut u16, name: &str) -> u16 {
        let text = utf8(pool, next, name);
        let slot = *next;
        *next += 1;
        pool.push(7);
        pool.extend(text.to_be_bytes());
        slot
    }
    let inner_attr = utf8(&mut pool, &mut next, "InnerClasses");
    let mut attribute = Vec::new();
    attribute.extend((entries.len() as u16).to_be_bytes());
    for (inner, outer, simple, flags) in entries {
        let inner = class(&mut pool, &mut next, inner);
        let outer = outer.map_or(0, |name| class(&mut pool, &mut next, name));
        let simple = simple.map_or(0, |name| utf8(&mut pool, &mut next, name));
        for value in [inner, outer, simple, *flags] {
            attribute.extend(value.to_be_bytes());
        }
    }
    let enclosing = enclosing.map(|name| {
        let attr = utf8(&mut pool, &mut next, "EnclosingMethod");
        let owner = class(&mut pool, &mut next, name);
        (attr, owner)
    });
    let flags = bytes.len() - 14;
    bytes.splice(flags..flags, pool);
    bytes[8..10].copy_from_slice(&next.to_be_bytes());
    bytes.truncate(bytes.len() - 2);
    bytes.extend((1 + u16::from(enclosing.is_some())).to_be_bytes());
    bytes.extend(inner_attr.to_be_bytes());
    bytes.extend((attribute.len() as u32).to_be_bytes());
    bytes.extend(attribute);
    if let Some((attr, owner)) = enclosing {
        bytes.extend(attr.to_be_bytes());
        bytes.extend(4u32.to_be_bytes());
        bytes.extend(owner.to_be_bytes());
        bytes.extend(0u16.to_be_bytes());
    }
    bytes
}

/// A minimal Java 8 class `name` with a public field `value` of the type
/// `descriptor` names.
///
/// # Panics
/// If a fixture name exceeds the class file UTF-8 length field.
pub fn field_class(name: &str, descriptor: &str) -> Vec<u8> {
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 7];
    for (i, text) in [
        (1, name),
        (3, "java/lang/Object"),
        (5, "value"),
        (6, descriptor),
    ] {
        bytes.push(1);
        bytes.extend_from_slice(
            &u16::try_from(text.len())
                .expect("class fixture name fits in u16")
                .to_be_bytes(),
        );
        bytes.extend_from_slice(text.as_bytes());
        if i < 5 {
            bytes.extend_from_slice(&[7, 0, i]);
        }
    }
    for word in [0x21_u16, 2, 4, 0, 1, 1, 5, 6, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}
