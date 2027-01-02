// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A library jar of one class, for the crate's unit and integration tests.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use vlie_salsa::JarEntry;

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

/// A jar in `dir` that holds the class [`abstract_class`] makes, from the
/// source file its simple name gives, under its own content's digest,
/// which the process-wide archive indexes are keyed by.
///
/// # Panics
/// If the fixture archive cannot be created, written, or hashed.
pub fn library_jar(dir: &Path, name: &str, methods: &[(&str, &str)]) -> JarEntry {
    let path = dir.join("library.jar");
    let simple = name.rsplit_once('/').map_or(name, |(_, simple)| simple);
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create the jar"));
    zip.start_file(format!("{name}.class"), options)
        .expect("start the class entry");
    zip.write_all(&abstract_class(name, &format!("{simple}.java"), methods))
        .expect("write the class");
    zip.finish().expect("finish the jar");
    let digest = vlie_runtime::hash_classpath_entry_cached(&path).expect("hash the jar");
    JarEntry::new(path, *digest.as_bytes())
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

/// An archive at `path` with `entries`, and its classpath entry under its
/// own content's digest.
///
/// # Panics
/// If the fixture archive cannot be created, written, or hashed.
pub fn jar_of(path: PathBuf, entries: &[(&str, &[u8])]) -> vlie_salsa::JarEntry {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("create the jar"));
    for (name, bytes) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("start the archive entry");
        zip.write_all(bytes).expect("write the archive entry");
    }
    zip.finish().expect("finish the jar");
    let hash = vlie_runtime::hash_classpath_entry_cached(&path).expect("hash the jar");
    vlie_salsa::JarEntry::new(path, *hash.as_bytes())
}

/// A database whose classpath is `entry`.
pub fn archive_db(entry: vlie_salsa::JarEntry) -> vlie_test_mocks::TestDb {
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db
}
