// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library source search and documentation contracts.

use std::path::Path;

use vlie_hir_queries::DefKind;
use vlie_ide_declaration_rendering::library::{
    library_document, library_document_at, library_documentation,
};
use vlie_ide_symbol_queries::SearchScope;
use vlie_ide_symbol_queries::archive::{class_stub, type_in_archive};
use vlie_ide_tests::library_jar::{abstract_class, archive_db, class_file, jar_of};
use vlie_ide_text_search::text_search::text_search;
use vlie_salsa::{JarEntry, TestDb};

/// A database whose classpath is `entries`.
fn classpath_db(entries: Vec<JarEntry>) -> TestDb {
    let mut db = TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), entries.into());
    db.db_mut().set_classpath(classpath);
    db
}

/// The word after each `Needle` of the archives' sources, sorted, with the
/// binary name of the document the match names. Every match must be a
/// `Needle` of the document its path opens.
fn needles(db: &TestDb) -> Vec<(String, String)> {
    let found = text_search(
        db.db(),
        "Needle",
        100,
        &SearchScope::WorkspaceAndDeps,
        &vlie_ide_declaration_rendering::library::ZipLibrarySourceReader,
    )
    .unwrap();
    let mut out: Vec<(String, String)> = found
        .library_matches
        .iter()
        .map(|hit| {
            let document = library_document_at(db.db(), &hit.document)
                .unwrap_or_else(|| panic!("{} opens nothing", hit.document));
            assert_eq!(document.path(), hit.document);
            assert_eq!(&document.text[hit.range], "Needle", "{}", hit.document);
            let rest = &document.text[usize::from(hit.range.end())..];
            let word = rest.split_whitespace().next().unwrap_or_default();
            (word.to_owned(), document.binary_name.clone())
        })
        .collect();
    out.sort();
    out
}

/// `(word, binary name)` pairs as [`needles`] gives them.
fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|&(word, name)| (word.to_owned(), name.to_owned()))
        .collect()
}

/// A match in a file named after a class it doesn't declare isn't given that
/// class's document, which shows another file. It has the document of a class
/// the file declares, and none when the classpath has no such class.
#[test]
fn a_search_names_the_document_that_shows_the_matched_file() {
    let boxed = abstract_class("p/Box", "Boxes.java", &[]);
    let other = abstract_class("p/Other", "Box.java", &[]);
    let sources: &[(&str, &[u8])] = &[
        (
            "p/Box.java",
            b"package p; /* Needle other */ abstract class Other {}",
        ),
        (
            "p/Boxes.java",
            b"package p; /* a longer start, Needle box */ abstract class Box {}",
        ),
    ];
    for (with_other, expected) in [
        (false, pairs(&[("box", "p/Box")])),
        (true, pairs(&[("box", "p/Box"), ("other", "p/Other")])),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut classes: Vec<(&str, &[u8])> = vec![("p/Box.class", &boxed)];
        if with_other {
            classes.push(("p/Other.class", &other));
        }
        let entry = jar_of(dir.path().join("box.jar"), &classes);
        jar_of(dir.path().join("box-sources.jar"), sources);
        assert_eq!(needles(&archive_db(entry)), expected);
    }
}

/// A file named after none of its classes has the document of the first one
/// that the archive holds. A file in the default package and one below a
/// directory that is no package have theirs, and a file whose declared
/// package isn't that of the class has none.
#[test]
fn a_search_finds_the_document_of_a_file_named_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let two = abstract_class("p/Two", "Many.java", &[]);
    let three = abstract_class("p/Three", "Many.java", &[]);
    let bare = abstract_class("Bare", "Bare.java", &[]);
    let deep = abstract_class("p/Deep", "Deep.java", &[]);
    let moved = abstract_class("p/Moved", "Moved.java", &[]);
    let entry = jar_of(
        dir.path().join("many.jar"),
        &[
            ("p/Two.class", &two),
            ("p/Three.class", &three),
            ("Bare.class", &bare),
            ("p/Deep.class", &deep),
            ("p/Moved.class", &moved),
        ],
    );
    jar_of(
        dir.path().join("many-sources.jar"),
        &[
            (
                "p/Many.java",
                b"package p; class One {} abstract class Two {}\n\
                  /* Needle many */ abstract class Three {}",
            ),
            ("Bare.java", b"/* Needle bare */ abstract class Bare {}"),
            (
                "jvmMain/p/Deep.java",
                b"package p; /* Needle deep */ abstract class Deep {}",
            ),
            (
                "p/Moved.java",
                b"package q; /* Needle moved */ abstract class Moved {}",
            ),
            ("p/notes.txt", b"Needle notes"),
        ],
    );
    assert_eq!(
        needles(&archive_db(entry)),
        pairs(&[("bare", "Bare"), ("deep", "p/Deep"), ("many", "p/Two")])
    );
}

/// The file of another release isn't what the class's document shows, so a
/// match in it names no document.
#[test]
fn a_search_skips_a_file_that_no_document_shows() {
    let dir = tempfile::tempdir().unwrap();
    let class = abstract_class("p/Box", "Box.java", &[]);
    let entry = jar_of(dir.path().join("box.jar"), &[("p/Box.class", &class)]);
    jar_of(
        dir.path().join("box-sources.jar"),
        &[
            (
                "META-INF/versions/9/p/Box.java",
                b"package p; /* Needle nine */ abstract class Box {}",
            ),
            (
                "p/Box.java",
                b"package p; /* the base file, Needle base */ abstract class Box {}",
            ),
        ],
    );
    assert_eq!(needles(&archive_db(entry)), pairs(&[("base", "p/Box")]));
}

/// A document path names an archive by its content and opens the first of
/// two copies, so the other sources of the second give no match. An archive
/// that differs has a document of its own.
#[test]
fn a_search_reads_the_sources_of_the_first_of_two_copies() {
    let dir = tempfile::tempdir().unwrap();
    let class = abstract_class("p/Box", "Box.java", &[]);
    let extra = class_file("p/Extra", 52);
    let same: &[(&str, &[u8])] = &[("p/Box.class", &class)];
    let changed: &[(&str, &[u8])] = &[("p/Box.class", &class), ("p/Extra.class", &extra)];
    let entries = [("first", same), ("copy", same), ("other", changed)].map(|(name, classes)| {
        let text = format!("package p; /* from {name}: Needle {name} */ abstract class Box {{}}");
        let sources = dir.path().join(format!("{name}-sources.jar"));
        jar_of(sources, &[("p/Box.java", text.as_bytes())]);
        jar_of(dir.path().join(format!("{name}.jar")), classes)
    });
    assert_eq!(entries[0].hash, entries[1].hash);
    assert_eq!(
        needles(&classpath_db(entries.into())),
        pairs(&[("first", "p/Box"), ("other", "p/Box")])
    );
}

/// A Kotlin file has the document of its facade, of a class it declares, or
/// of its part of a multi-file facade.
#[test]
fn a_search_finds_the_document_of_a_kotlin_file() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let names = ["Callables.kt", "Parts.kt", "MoreParts.kt"];
    let texts = names.map(|name| {
        let text = std::fs::read_to_string(fixtures.join("kotlin-callables").join(name)).unwrap();
        format!("{text}\n// Needle {name}\n")
    });
    let paths = names.map(|name| format!("commonMain/{name}"));
    let entries: Vec<(&str, &[u8])> = paths
        .iter()
        .zip(&texts)
        .map(|(path, text)| (path.as_str(), text.as_bytes()))
        .collect();
    let sources = jar_of(dir.path().join("all-sources.jar"), &entries);
    let jar = fixtures.join("kotlin-callables.jar");
    let hash = vlie_runtime::hash_archive(&jar).unwrap();
    let mut entry = JarEntry::new(jar, *hash.as_bytes());
    entry.sources = Some(sources.path);
    let found = needles(&archive_db(entry));
    let words: Vec<&str> = found.iter().map(|(word, _)| word.as_str()).collect();
    assert_eq!(
        words,
        ["Callables.kt", "MoreParts.kt", "Parts.kt"],
        "{found:?}"
    );
}

/// A hover shows the documentation of the file that the class's document
/// shows, whatever file the class file names and however many declare the
/// class: the file named after the class before the one the class file names,
/// and the first of several in other directories.
#[test]
fn documentation_is_that_of_the_document() {
    let class = vlie_ide_tests::test_jar::nameless_box_class("Boxes.java");
    let source = |doc: &str| {
        format!(
            "package p;\n/** {doc} */\npublic abstract class Box {{\n  \
             /** Puts {doc} */\n  public abstract void put(String key, int count);\n}}\n"
        )
    };
    let (own, first, second) = (source("Own."), source("First."), source("Second."));
    let other = "package p; /** Other. */ class Other {}";
    for (files, expected) in [
        (
            vec![("p/Box.java", &*own), ("p/Boxes.java", &*first)],
            "Own.",
        ),
        (
            vec![("p/Box.java", other), ("p/Boxes.java", &*first)],
            "First.",
        ),
        (
            vec![("b/Boxes.java", &*second), ("a/Boxes.java", &*first)],
            "First.",
        ),
        (
            vec![("a/Boxes.java", other), ("b/Boxes.java", &*second)],
            "Second.",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let entry = jar_of(dir.path().join("box.jar"), &[("p/Box.class", &class)]);
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(name, text)| (*name, text.as_bytes()))
            .collect();
        jar_of(dir.path().join("box-sources.jar"), &files);
        let db = archive_db(entry);
        let document = library_document(db.db(), 0, "p.Box").unwrap();
        assert!(document.text.contains(expected), "{}", document.text);
        let owner = type_in_archive(db.db(), 0, "p", &["Box".into()]).unwrap();
        let stub = class_stub(db.db(), 0, &"p/Box.class".into()).unwrap();
        let put = stub.members.iter().position(|m| m.name == "put").unwrap();
        let view = vlie_declaration_index::ClassViewKey::POOL;
        for (symbol, doc) in [
            (DefKind::Type(owner), expected.to_owned()),
            (
                DefKind::Function(vlie_hir_queries::MemberId::new(owner, put as u32)),
                format!("Puts {expected}"),
            ),
        ] {
            let found = library_documentation(db.db(), view, &symbol);
            assert_eq!(found.as_deref(), Some(&*doc), "{}", document.text);
        }
    }
}
