// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Import spans read only when a check reports at an import.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_item_tree::LazyImportSpans;
use vlie_item_tree::queries::{import_spans, item_tree};
use vlie_salsa::{SourceFile, TestDb};

const TEXT: &str = "import a.B;\nimport c.*;\nclass C {}";

/// A database with one file, and the count of its `import_spans` runs.
fn database() -> (TestDb, SourceFile, Arc<Mutex<usize>>) {
    let runs = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&runs);
    let mut db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind
            && format!("{database_key:?}").starts_with("import_spans(")
        {
            *seen.lock() += 1;
        }
    });
    let (file, _) = db.add_java(TEXT);
    (db, file, runs)
}

#[test]
fn a_reader_reads_no_span_until_one_is_asked_for() {
    let (db, file, runs) = database();
    let spans = LazyImportSpans::new(db.db(), file);
    assert_eq!(item_tree(db.db(), file).imports.len(), 2);
    assert_eq!(*runs.lock(), 0, "a check that reports nothing");
    assert_eq!(&TEXT[spans.get(0).span], "import a.B;");
    assert_eq!(*runs.lock(), 1);
}

#[test]
fn a_reader_reads_the_spans_once() {
    let (db, file, runs) = database();
    let spans = LazyImportSpans::new(db.db(), file);
    let second = spans.get(1);
    assert_eq!(TEXT[second.span].trim_start(), "import c.*;");
    assert!(
        std::ptr::eq(second, spans.get(1)),
        "one reader keeps what it read"
    );
    let all = import_spans(db.db(), file);
    assert_eq!((spans.get(0), second), (&all[0], &all[1]));
    assert_eq!(*runs.lock(), 1);
}

#[test]
#[should_panic(expected = "import spans pair index for index")]
fn an_index_past_the_imports_is_a_defect() {
    let (db, file, _) = database();
    LazyImportSpans::new(db.db(), file).get(2);
}
