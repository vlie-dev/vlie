// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of `vlie_ide_edit::imports::import_transaction`.

use vlie_core::{AliasImports, StaticImports};
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::imports::import_transaction;
use vlie_ide_edit::transaction::{TransactionError, apply};
use vlie_salsa::{SourceFile, TestDb};

fn java(text: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    (db, file)
}

fn kotlin(text: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    (db, file)
}

fn statics_first() -> ImportLayout {
    ImportLayout {
        static_imports: StaticImports::First,
        ..ImportLayout::default()
    }
}

fn aliases_last() -> ImportLayout {
    ImportLayout {
        alias_imports: AliasImports::Last,
        ..ImportLayout::default()
    }
}

/// REQ-3313: the add-import transaction completion and the add-import fix
/// send orders by the layout in the file's options.
#[test]
fn the_import_transaction_follows_the_layout_of_the_options() {
    let text = "import static a.A.a;\nclass X {}";
    let (db, file) = java(text);
    let options = FormatOptions::default().with_imports(statics_first());
    let tx = import_transaction(db.db(), file, "b.B", &options).unwrap();
    assert_eq!(
        apply(text, &tx.file_edits[0].edits),
        "import static a.A.a;\n\nimport b.B;\nclass X {}"
    );
    let tx = import_transaction(db.db(), file, "b.B", &FormatOptions::default()).unwrap();
    assert_eq!(
        apply(text, &tx.file_edits[0].edits),
        "import b.B;\n\nimport static a.A.a;\nclass X {}"
    );
    let text = "import c.C as Cc\n\nclass K";
    let (db, file) = kotlin(text);
    let options = FormatOptions::default().with_imports(aliases_last());
    let tx = import_transaction(db.db(), file, "d.D", &options).unwrap();
    assert_eq!(
        apply(text, &tx.file_edits[0].edits),
        "import d.D\n\nimport c.C as Cc\n\nclass K"
    );
}

/// An import whose path has a name the language can't write is refused, in
/// Kotlin one that backticks don't allow either.
#[test]
fn an_import_of_a_name_no_source_can_write_is_refused() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("class A {}\n");
    let (kotlin, _) = db.add_kotlin("class A\n");
    db.seal_workspace();
    let options = FormatOptions::default();
    let added = |file, path| {
        import_transaction(db.db(), file, path, &options).map(|tx| {
            let [edit] = &tx.file_edits[..] else {
                panic!("one edited file for {path}")
            };
            edit.edits[0].new_text.trim_end().to_owned()
        })
    };
    for path in [
        "p.:", "p.a:b", "p.[", "p.a\\b", "p.<", "p.a`b", "p..B", "p.",
    ] {
        for file in [java, kotlin] {
            assert!(
                matches!(added(file, path), Err(TransactionError::BreaksSyntax(_))),
                "{path}: {:?}",
                added(file, path)
            );
        }
    }
    for path in ["p.(", "p.a b"] {
        assert!(added(java, path).is_err(), "{path}");
        let name = &path[2..];
        assert_eq!(added(kotlin, path).unwrap(), format!("import p.`{name}`"));
    }
}
