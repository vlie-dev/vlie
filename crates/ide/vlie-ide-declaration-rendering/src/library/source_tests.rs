// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which file of a source archive a class's document shows, that a search
//! names the same one, and that a cancelled request stops looking for it.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_salsa::{JarEntry, TestDb};

use super::tests::{archive_db, class_file, jar_of};
use super::*;
use vlie_ide_text_search::text_search::text_search;
use vlie_ide_symbol_queries::SearchScope;
use vlie_ide_tests::library_jar::abstract_class;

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
    let found = text_search(db.db(), "Needle", 100, &SearchScope::WorkspaceAndDeps).unwrap();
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
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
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

/// How many entries of the archives of [`Unfit`] a lookup passes over.
const ENTRIES: usize = 200;

/// A class whose archive holds many others, and whose source archive holds
/// many files of its source file's name, none of which declares it.
struct Unfit {
    db: TestDb,
    entry: JarEntry,
    /// How often the database asked whether its request is cancelled.
    probes: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

impl Unfit {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let class = abstract_class("p/Box", "Missing.java", &[]);
        let files: Vec<(String, Vec<u8>)> = (0..ENTRIES)
            .map(|i| (format!("r/C{i}.class"), class_file(&format!("r/C{i}"), 52)))
            .collect();
        let mut classes: Vec<(&str, &[u8])> = vec![("p/Box.class", &class)];
        classes.extend(
            files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        );
        let entry = jar_of(dir.path().join("box.jar"), &classes);
        let names: Vec<String> = (0..ENTRIES).map(|i| format!("q{i}/Missing.java")).collect();
        let sources: Vec<(&str, &[u8])> = names
            .iter()
            .map(|name| (name.as_str(), b"package q;".as_slice()))
            .collect();
        jar_of(dir.path().join("box-sources.jar"), &sources);

        let probes = Arc::new(AtomicUsize::new(0));
        let counted = probes.clone();
        let mut db = TestDb::with_event_hook(move |event| {
            if matches!(event.kind, salsa::EventKind::WillCheckCancellation) {
                counted.fetch_add(1, Ordering::Relaxed);
            }
        });
        db.add_java("class User {}");
        db.seal_workspace();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry.clone()].into());
        db.db_mut().set_classpath(classpath);
        Self {
            db,
            entry,
            probes,
            _dir: dir,
        }
    }

    /// Checks that `run` asks at least `expected` times whether its request is
    /// cancelled, and stops when it is.
    #[track_caller]
    fn stops(&self, expected: usize, run: impl Fn(&dyn Db)) {
        let before = self.probes.load(Ordering::Relaxed);
        run(self.db.db());
        let probes = self.probes.load(Ordering::Relaxed) - before;
        assert!(probes >= expected, "{probes} probes of {expected}");
        salsa::Database::cancellation_token(self.db.db()).cancel();
        let run = std::panic::AssertUnwindSafe(|| run(self.db.db()));
        assert!(salsa::Cancelled::catch(run).is_err());
    }
}

/// The search for member classes asks at each class of an archive whether
/// the request is cancelled, also when none is one.
#[test]
fn a_cancelled_search_for_nested_classes_stops() {
    let unfit = Unfit::new();
    let db = unfit.db.db();
    let index = vlie_library_index::jar_class_index(db, unfit.entry.jar_id(db));
    unfit.stops(ENTRIES, |db| {
        assert!(nested_classes(db, 0, &index, "p.Box", Language::Java).is_empty());
    });
}

/// The search for a class's source file asks at each name of the archive and
/// then at each file of the name looked for.
#[test]
fn a_cancelled_search_for_a_source_file_stops() {
    let unfit = Unfit::new();
    let stub = class_stub(unfit.db.db(), 0, &"p/Box.class".into()).unwrap();
    unfit.stops(2 * ENTRIES, |db| {
        assert!(source_document(db, &unfit.entry, "p/Box.class", "p.Box", &stub).is_none());
    });
}

/// The text search asks at each file of a source archive.
#[test]
fn a_cancelled_text_search_in_library_sources_stops() {
    let unfit = Unfit::new();
    unfit.stops(ENTRIES, |db| {
        let found = text_search(db, "Missing", 1, &SearchScope::WorkspaceAndDeps).unwrap();
        assert!(found.library_matches.is_empty());
    });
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
