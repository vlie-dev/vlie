// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A library jar whose class file names none of its parameters, for tests of
//! where a library parameter's name comes from.

use std::io::Write as _;

use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

/// The constructor `Box(String, int)` and the methods `put(String, int)`,
/// `take(Supplier, Object)` and `take(String, Object)` of `p/Box`.
const BOX_METHODS: [(&str, &str); 4] = [
    ("put", "(Ljava/lang/String;I)V"),
    ("take", "(Ljava/util/function/Supplier;Ljava/lang/Object;)V"),
    ("take", "(Ljava/lang/String;Ljava/lang/Object;)V"),
    ("<init>", "(Ljava/lang/String;I)V"),
];

/// The class file of `p/Box` with the nameless constructor and methods,
/// whose `SourceFile` attribute names `source_file`.
pub fn nameless_box_class(source_file: &str) -> Vec<u8> {
    crate::library_jar::abstract_class("p/Box", source_file, &BOX_METHODS)
}

/// A jar in `dir` holding the package-private class `binary`, such as
/// `p/Hidden`, with no members.
///
/// # Panics
/// If the fixture archive cannot be created or written.
pub fn package_private_class(dir: &std::path::Path, binary: &str) -> std::path::PathBuf {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let pool = [
        utf8(binary),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
    ];
    let mut class = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    class.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        class.extend(entry);
    }
    // `ACC_SUPER` alone, then this class, its superclass and no interfaces,
    // fields, methods or attributes.
    class.extend([0, 0x20, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
    let jar = dir.join("hidden.jar");
    let mut zip =
        zip::ZipWriter::new(std::fs::File::create(&jar).expect("create hidden class jar"));
    zip.start_file(
        format!("{binary}.class"),
        zip::write::SimpleFileOptions::default(),
    )
    .expect("start hidden class entry");
    zip.write_all(&class).expect("write hidden class");
    zip.finish().expect("finish hidden class jar");
    jar
}

/// A database holding a Java file `text`, with the nameless jar on its
/// classpath beside a `-sources.jar` holding `source` when one is given. The
/// directory holds the jars and must outlive the database's use of them.
///
/// # Panics
/// If the fixture archives cannot be created or written.
pub fn nameless_box(text: &str, source: Option<&str>) -> (TestDb, SourceFile, tempfile::TempDir) {
    nameless_box_in(text, source, vlie_core::Language::Java)
}

/// A database with the nameless library and a source file of `language`.
///
/// # Panics
/// If the fixture archives cannot be created or written.
pub fn nameless_box_in(
    text: &str,
    source: Option<&str>,
    language: vlie_core::Language,
) -> (TestDb, SourceFile, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("create nameless library directory");
    let jar = crate::library_jar::library_jar(dir.path(), "p/Box", &BOX_METHODS);
    if let Some(source) = source {
        let sources = dir.path().join("library-sources.jar");
        let options = zip::write::SimpleFileOptions::default();
        let mut zip =
            zip::ZipWriter::new(std::fs::File::create(sources).expect("create source jar"));
        zip.start_file("p/Box.java", options)
            .expect("start Box source entry");
        zip.write_all(source.as_bytes()).expect("write Box source");
        zip.finish().expect("finish source jar");
    }
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(classpath);
    (db, file, dir)
}

/// The source of `p.Box` that names every parameter of the nameless jar's
/// class, each `take` overload by its own types.
pub const BOX_SOURCE: &str = "package p;\n\
     public abstract class Box {\n\
         public Box(String label, int size) {}\n\
         public abstract void put(String key, int count);\n\
         public abstract void take(java.util.function.Supplier<String> supplier, Object other);\n\
         public abstract void take(String text, Object value);\n\
     }\n";

/// A classpath of empty class entries named `entries`, for the ranking
/// of names that need no decoded stub, and the directory holding its jar.
///
/// # Panics
/// If the fixture archive cannot be created, written or hashed.
pub fn classpath_of(db: &mut TestDb, entries: &[&str]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("create classpath fixture directory");
    let jar = dir.path().join("lib.jar");
    let mut zip =
        zip::ZipWriter::new(std::fs::File::create(&jar).expect("create classpath fixture"));
    let options = zip::write::SimpleFileOptions::default();
    for entry in entries {
        zip.start_file(format!("{entry}.class"), options)
            .expect("add classpath fixture entry");
        zip.write_all(b"").expect("write classpath fixture entry");
    }
    zip.finish().expect("finish classpath fixture");
    let hash = *vlie_runtime::hash_classpath_entry_cached(&jar)
        .expect("hash classpath fixture")
        .as_bytes();
    let entry = vlie_salsa::JarEntry::new(jar, hash);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    // The jar is read when a query first asks for it, so the caller keeps
    // its directory for the test.
    dir
}
