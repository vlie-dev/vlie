// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A library jar of one class, for the crate's unit and integration tests.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use vlie_salsa::JarEntry;

pub use vlie_test_mocks::{abstract_class, class_file, field_class};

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
    let digest = vlie_runtime::hash_archive(&path).expect("hash the jar");
    JarEntry::new(path, *digest.as_bytes())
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
    let hash = vlie_runtime::hash_archive(&path).expect("hash the jar");
    vlie_salsa::JarEntry::new(path, *hash.as_bytes())
}

/// A database whose classpath is `entry`.
pub fn archive_db(entry: vlie_salsa::JarEntry) -> vlie_salsa::TestDb {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db
}
