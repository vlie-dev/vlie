// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A library jar whose class file names none of its parameters, for tests of
//! where a library parameter's name comes from.

use std::io::Write as _;

use vlie_salsa::{SourceFile, TestDb};

/// A class file `p/Box` declaring the constructor `Box(String, int)` and the
/// methods `put(String, int)`, `take(Supplier, Object)` and
/// `take(String, Object)`, with no `MethodParameters` and no debug
/// information.
pub(crate) fn nameless_box_class(source_file: &str) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let pool = [
        utf8("p/Box"),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("put"),
        utf8("(Ljava/lang/String;I)V"),
        utf8("take"),
        utf8("(Ljava/util/function/Supplier;Ljava/lang/Object;)V"),
        utf8("take"),
        utf8("(Ljava/lang/String;Ljava/lang/Object;)V"),
        utf8("<init>"),
        utf8("SourceFile"),
        utf8(source_file),
    ];
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(0x0421u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 4]);
    for (flags, name, descriptor) in [
        (0x0401u16, 5u16, 6u16),
        (0x0401, 7, 8),
        (0x0401, 9, 10),
        (0x0401, 11, 6),
    ] {
        out.extend(flags.to_be_bytes());
        out.extend(name.to_be_bytes());
        out.extend(descriptor.to_be_bytes());
        out.extend([0, 0]);
    }
    out.extend([0, 1, 0, 12, 0, 0, 0, 2, 0, 13]);
    out
}

/// A jar in `dir` holding the package-private class `binary`, such as
/// `p/Hidden`, with no members.
pub(crate) fn package_private_class(dir: &std::path::Path, binary: &str) -> std::path::PathBuf {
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
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file(
        format!("{binary}.class"),
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(&class).unwrap();
    zip.finish().unwrap();
    jar
}

/// A database holding a Java file `text`, with the nameless jar on its
/// classpath beside a `-sources.jar` holding `source` when one is given. The
/// directory holds the jars and must outlive the database's use of them.
pub(crate) fn nameless_box(
    text: &str,
    source: Option<&str>,
) -> (TestDb, SourceFile, tempfile::TempDir) {
    nameless_box_in(text, source, vlie_common::Language::Java)
}

pub(crate) fn nameless_box_in(
    text: &str,
    source: Option<&str>,
    language: vlie_common::Language,
) -> (TestDb, SourceFile, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("box.jar");
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file("p/Box.class", options).unwrap();
    zip.write_all(&nameless_box_class("Box.java")).unwrap();
    zip.finish().unwrap();
    if let Some(source) = source {
        let sources = dir.path().join("box-sources.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(sources).unwrap());
        zip.start_file("p/Box.java", options).unwrap();
        zip.write_all(source.as_bytes()).unwrap();
        zip.finish().unwrap();
    }
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(jar, [37u8; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    (db, file, dir)
}

/// The source of `p.Box` that names every parameter of the nameless jar's
/// class, each `take` overload by its own types.
pub(crate) const BOX_SOURCE: &str = "package p;\n\
     public abstract class Box {\n\
         public Box(String label, int size) {}\n\
         public abstract void put(String key, int count);\n\
         public abstract void take(java.util.function.Supplier<String> supplier, Object other);\n\
         public abstract void take(String text, Object value);\n\
     }\n";
