// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where each import of a Kotlin file stands, index for index with the item
//! tree's imports whatever the source looks like.

use std::sync::Arc;

use parking_lot::Mutex;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use vlie_core::Language;
use vlie_item_tree::queries::{import_spans, item_tree};
use vlie_item_tree::{ImportItem, LazyImportSpans, Name, extract_import_spans};
use vlie_salsa::{SourceFile, TestDb};

use super::{MODES, parse, tree};

/// A database with the Kotlin file `text`, and the count of its
/// `import_spans` runs.
fn database(text: &str) -> (TestDb, SourceFile, Arc<Mutex<usize>>) {
    let runs = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&runs);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("import_spans(")
        {
            *seen.lock() += 1;
        }
    });
    let (file, _) = db.add_kotlin(text);
    (db, file, runs)
}

/// The path `import` writes, with `*` for all names and its alias.
fn path(import: &ImportItem) -> String {
    let dotted = |path: &[Name]| {
        let names: Vec<_> = path.iter().map(Name::as_str).collect();
        names.join(".")
    };
    match import {
        ImportItem::Named { path, alias: None } => dotted(path),
        ImportItem::Named {
            path,
            alias: Some(alias),
        } => format!("{} as {alias}", dotted(path)),
        ImportItem::Star { path } => format!("{}.*", dotted(path)),
        other => panic!("Kotlin source writes no {other:?}"),
    }
}

/// Each import of `text` with the source its span covers.
fn imports(text: &str) -> Vec<(String, String)> {
    let tree = tree(text);
    let [full, diet] = MODES.map(|mode| extract_import_spans(&parse(text, mode), Language::Kotlin));
    assert_eq!(full, diet, "the parse modes disagree for {text:?}");
    assert_eq!(tree.imports.len(), full.len(), "{text:?}");
    tree.imports
        .iter()
        .zip(&full)
        .map(|(import, span)| {
            assert_eq!(span.selected_at, span.span.start(), "{text:?}");
            assert!(span.selectors.is_empty(), "{text:?}");
            (path(import), text[span.span].trim().to_owned())
        })
        .collect()
}

#[test]
fn each_import_covers_its_whole_directive() {
    let text = "/* é😀 */ package p\n\nimport a.B // why\nimport a.b.* ; import c.D as `E F`\n\
                \timport /* x */ z\nclass C";
    let found = imports(text);
    let paths: Vec<_> = found.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, ["a.B", "a.b.*", "c.D as E F", "z"]);
    for (source, start, end) in [
        (&found[0].1, "import a", "B"),
        (&found[1].1, "import a", "*"),
        (&found[2].1, "import c", "`E F`"),
        (&found[3].1, "import /*", "z"),
    ] {
        assert!(source.contains(start) && source.contains(end), "{source}");
        assert_eq!(source.matches("import").count(), 1, "{source}");
    }
}

#[test]
fn an_import_without_a_path_is_in_neither_list() {
    for (text, kept) in [
        ("import\nimport a.B\nclass C", &["a.B"][..]),
        ("import a.B\nimport\nimport c.D\nclass C", &["a.B", "c.D"]),
        ("import .\nimport a.B", &["a.B"]),
        ("import *\nimport a.B", &["a.B"]),
        // An unfinished path keeps the names it has.
        ("import a.\nimport b.C", &["a", "b.C"]),
        ("import a.b.\nclass C", &["a.b"]),
        ("import a.B as\nimport c.D", &["a.B", "c.D"]),
    ] {
        let found: Vec<_> = imports(text).into_iter().map(|(path, _)| path).collect();
        assert_eq!(found, kept, "{text:?}");
    }
}

#[test]
fn another_language_reads_no_kotlin_import() {
    let root = parse("import a.B", vlie_parse_queries::ParseMode::Full);
    assert_eq!(extract_import_spans(&root, Language::KotlinScript).len(), 1);
    for language in [Language::Java, Language::Scala, Language::Unknown] {
        assert!(extract_import_spans(&root, language).is_empty());
    }
}

#[test]
fn a_reader_after_an_edit_sees_where_the_imports_moved() {
    let (mut db, file, runs) = database("import a.B\nimport c.*\nclass C");
    let before = LazyImportSpans::new(db.db(), file).get(1).clone();
    let imports = item_tree(db.db(), file).imports.clone();
    assert_eq!(*runs.lock(), 1);

    let moved = "// a new line\nimport a.B\nimport c.*\nclass C";
    db.set_file_text(file, moved);
    let spans = LazyImportSpans::new(db.db(), file);
    assert_eq!(
        item_tree(db.db(), file).imports,
        imports,
        "the same imports"
    );
    assert_eq!(*runs.lock(), 1, "no reader has asked for a span");
    let after = spans.get(1);
    assert_eq!(*runs.lock(), 2);
    assert_eq!(after.span.len(), before.span.len());
    assert_eq!(
        usize::from(after.span.start() - before.span.start()),
        "// a new line\n".len()
    );
}

#[test]
fn readers_of_one_revision_share_one_read() {
    let (db, file, runs) = database("import a.B\nimport c.*");
    let all = import_spans(db.db(), file);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let snapshot = db.db().clone();
            let all = &all;
            scope.spawn(move || {
                let spans = LazyImportSpans::new(&snapshot, file);
                for (index, span) in all.iter().enumerate() {
                    assert_eq!(spans.get(index), span);
                }
                assert!(Arc::ptr_eq(all, &import_spans(&snapshot, file)));
            });
        }
    });
    assert_eq!(*runs.lock(), 1);
}

#[test]
fn a_cancelled_read_leaves_the_next_one_whole() {
    let (db, file, runs) = database("import a.B\nimport c.*");
    let spans = LazyImportSpans::new(db.db(), file);
    salsa::Database::cancellation_token(db.db()).cancel();
    let cancelled = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| spans.get(0).clone()));
    assert!(matches!(cancelled, Err(salsa::Cancelled::Local)));
    assert_eq!(*runs.lock(), 0);
    let text = "import a.B\nimport c.*";
    assert_eq!(text[spans.get(0).span].trim(), "import a.B");
    assert_eq!(*runs.lock(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever the directives are missing, each import keeps its own span.
    #[test]
    fn any_directives_pair_with_their_spans(
        pieces in vec(
            vec(
                select(vec![
                    "a", "b.C", ".", "*", ".*", "as", "as D", "`x y`", "1", "in", "/* é */",
                ]),
                0..4,
            ),
            0..6,
        ),
        separator in select(vec!["\n", ";", "\n\n// c\n", " ;\n"]),
    ) {
        let directives: Vec<_> = pieces
            .iter()
            .map(|pieces| format!("import {}", pieces.join(" ")))
            .collect();
        let text = format!("package p\n{}\nclass C", directives.join(separator));
        for (path, source) in imports(&text) {
            prop_assert_eq!(source.matches("import").count(), 1, "{}: {}", text, source);
            let first = path.split(['.', ' ']).next().unwrap_or_default().to_owned();
            prop_assert!(source.contains(&first), "{}: {} in {}", text, path, source);
        }
    }
}
