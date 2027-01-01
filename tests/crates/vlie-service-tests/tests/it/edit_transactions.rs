// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_salsa::TestDb;

use rowan::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_ide_edit::transaction::*;

#[test]
fn split_utf8_offsets_refuse_the_whole_transaction() {
    let text = "class Ω {}";
    let mut db = TestDb::new();
    let (_, id) = db.add_java(text);
    for (start, end) in [(7u32, 7u32), (6, 7), (7, 8)] {
        let mut tx = RefactoringTransaction::new("rename");
        tx.edit(db.db(), id, TextRange::new(start.into(), end.into()), "A")
            .unwrap();
        assert_eq!(apply(text, &tx.file_edits[0].edits), text);
        assert_eq!(
            tx.validate(db.db()),
            Err(TransactionError::StaleContent(id))
        );
    }
}

#[test]
fn resource_operations_share_a_target_namespace() {
    let mut db = TestDb::new();
    let (_, id) = db.add_file_at("src/A.java", "class A {}", Language::Java);
    db.add_file_at("src/B.java", "class B {}", Language::Java);
    db.seal_workspace();
    for name in ["B.java", "../C.java", r"..\C.java", "C.kt", ""] {
        let mut tx = RefactoringTransaction::new("move");
        tx.move_file(id, name);
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "{name}"
        );
    }
    for (path, text) in [
        ("src/C.java", "class C {"),
        ("src/B.java", ""),
        ("../C.kt", ""),
    ] {
        let mut tx = RefactoringTransaction::new("create");
        tx.creates.push((path.into(), text.into()));
        assert!(
            matches!(
                tx.validate(db.db()),
                Err(TransactionError::InvalidTarget(_))
            ),
            "{path}"
        );
    }
    let mut tx = RefactoringTransaction::new("both");
    tx.creates.push(("src/C.java".into(), "class C {}".into()));
    assert!(tx.clone().validate(db.db()).is_ok());
    tx.move_file(id, "C.java");
    assert!(matches!(
        tx.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

/// An entry for a file that has one would be applied to the text the
/// first entry already changed.
#[test]
fn two_entries_of_one_file_are_refused() {
    let text = "class A { int a; }";
    let mut db = TestDb::new();
    let (_, id) = db.add_java(text);
    let mut tx = RefactoringTransaction::new("twice");
    tx.edit(db.db(), id, range(text, "a;"), "b;").unwrap();
    tx.file_edits.push(tx.file_edits[0].clone());
    assert!(matches!(
        tx.validate(db.db()),
        Err(TransactionError::InvalidTarget(_))
    ));
}

#[test]
fn admit_refuses_generated_java_and_kotlin_and_names_the_file() {
    let mut db = TestDb::new();
    let (_, java) = db.add_file_at(
        "target/generated-sources/annotations/G.java",
        "class G {}",
        Language::Java,
    );
    let (_, kotlin) = db.add_file_at(
        "build/generated/ksp/main/kotlin/K.kt",
        "class K",
        Language::Kotlin,
    );
    let (_, written) = db.add_file_at("src/W.java", "class W {}", Language::Java);
    db.seal_workspace();
    for (file, path) in [
        (java, "target/generated-sources/annotations/G.java"),
        (kotlin, "build/generated/ksp/main/kotlin/K.kt"),
    ] {
        let mut edit = RefactoringTransaction::new("edit");
        edit.insert(db.db(), file, TextSize::from(0), " ").unwrap();
        let mut delete = RefactoringTransaction::new("delete");
        delete.deletes.push(file);
        let mut moved = RefactoringTransaction::new("move");
        moved.move_file(file, "Other.kt");
        for tx in [edit, delete, moved] {
            let Err(AdmitError::NotWritten {
                path: named,
                origin,
            }) = admit(db.db(), &tx)
            else {
                panic!("{path} was admitted");
            };
            assert!(named.ends_with(path), "{named}");
            assert_eq!(origin, RefusedOrigin::Generated);
        }
    }
    let mut tx = RefactoringTransaction::new("edit");
    tx.insert(db.db(), written, TextSize::from(0), " ").unwrap();
    assert_eq!(admit(db.db(), &tx), Ok(()));
    tx.creates.push((
        "target/generated-sources/N.java".into(),
        "class N {}".into(),
    ));
    assert!(matches!(
        admit(db.db(), &tx),
        Err(AdmitError::NotWritten {
            origin: RefusedOrigin::Generated,
            ..
        })
    ));
}

#[test]
fn admit_judges_a_create_as_it_judges_an_existing_file() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/x/build/generated/proj/src/A.java",
        "class A {}",
        Language::Java,
    );
    db.seal_workspace();
    let modules =
        vlie_salsa::ModuleAssignments::builder(Default::default(), Default::default())
            .generated_roots(["src/generated".into()].into())
            .workspace_roots(["/x/build/generated/proj".into()].into())
            .new(db.db());
    db.db_mut().set_module_assignments(modules);
    let create = |path: &str| {
        let mut tx = RefactoringTransaction::new("create");
        tx.creates.push((path.into(), "class N {}".into()));
        admit(db.db(), &tx)
    };
    assert!(matches!(
        create("src/generated/N.java"),
        Err(AdmitError::NotWritten {
            origin: RefusedOrigin::Generated,
            ..
        })
    ));
    assert_eq!(create("/x/build/generated/proj/src/N.java"), Ok(()));
    assert!(create("/x/build/generated/proj/build/generated/N.java").is_err());
}

#[test]
fn admit_refuses_a_file_the_workspace_lacks() {
    let db = TestDb::new();
    let mut tx = RefactoringTransaction::new("delete");
    tx.deletes.push(FileId::new(99));
    assert_eq!(
        admit(db.db(), &tx),
        Err(AdmitError::MissingFile(FileId::new(99)))
    );
}

fn range(text: &str, needle: &str) -> TextRange {
    let start = text.find(needle).unwrap();
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

/// REQ-9919: a transaction whose edits are sound validates, sorted, and
/// applies to the text it was built on.
#[test]
fn a_sound_transaction_validates_and_applies() {
    let text = "class A { int a; int b; }";
    let mut db = TestDb::new();
    let (_, id) = db.add_java(text);
    let mut tx = RefactoringTransaction::new("rename");
    tx.edit(db.db(), id, range(text, "b;"), "y;").unwrap();
    tx.edit(db.db(), id, range(text, "a;"), "x;").unwrap();
    let tx = tx.validate(db.db()).unwrap();
    assert_eq!(
        apply(text, &tx.file_edits[0].edits),
        "class A { int x; int y; }"
    );
}

/// REQ-9919: overlapping edits are refused.
#[test]
fn overlapping_edits_are_refused() {
    let text = "class A { int value; }";
    let mut db = TestDb::new();
    let (_, id) = db.add_java(text);
    let mut tx = RefactoringTransaction::new("bad");
    tx.edit(db.db(), id, range(text, "int value"), "long value")
        .unwrap();
    tx.edit(db.db(), id, range(text, "value"), "count").unwrap();
    assert!(matches!(
        tx.validate(db.db()),
        Err(TransactionError::Overlap { .. })
    ));
}

/// REQ-9919: a file that changed since the edit was computed is refused.
#[test]
fn a_changed_file_is_refused() {
    let text = "class A { int a; }";
    let mut db = TestDb::new();
    let (source, id) = db.add_java(text);
    let mut tx = RefactoringTransaction::new("stale");
    tx.edit(db.db(), id, range(text, "a;"), "b;").unwrap();
    db.set_file_text(source, "class A { int a; int c; }");
    assert_eq!(
        tx.validate(db.db()),
        Err(TransactionError::StaleContent(id))
    );
}

/// REQ-9919: an edit that breaks the parse is refused, in Java and in
/// Kotlin.
#[test]
fn an_edit_that_breaks_the_syntax_is_refused() {
    let java = "class A { int a; }";
    let kotlin = "class A { val a = 1 }";
    let mut db = TestDb::new();
    let (_, java_id) = db.add_java(java);
    let (_, kotlin_id) = db.add_kotlin(kotlin);
    let mut tx = RefactoringTransaction::new("java");
    tx.edit(db.db(), java_id, range(java, "a;"), "a").unwrap();
    assert_eq!(
        tx.validate(db.db()),
        Err(TransactionError::BreaksSyntax(java_id))
    );
    let mut tx = RefactoringTransaction::new("kotlin");
    tx.edit(db.db(), kotlin_id, range(kotlin, "= 1"), "= (")
        .unwrap();
    assert_eq!(
        tx.validate(db.db()),
        Err(TransactionError::BreaksSyntax(kotlin_id))
    );
}

/// REQ-1438: a character the language doesn't have breaks the syntax,
/// though the parser reports nothing where the lexer did. One that the
/// file had before the edit refuses no other edit.
#[test]
fn an_edit_that_adds_a_lexical_error_is_refused() {
    let java = "class A { int a; int b\\c; }";
    let kotlin = "class A { val a = 1; val b = 2 \\ }";
    let mut db = TestDb::new();
    let (_, java_id) = db.add_java(java);
    let (_, kotlin_id) = db.add_kotlin(kotlin);
    for (id, text, name) in [(java_id, java, "a;"), (kotlin_id, kotlin, "a =")] {
        for (new, refused) in [("d", false), ("d\\e", true)] {
            let at = range(text, name).start();
            let mut tx = RefactoringTransaction::new("name");
            tx.edit(db.db(), id, TextRange::at(at, 1.into()), new)
                .unwrap();
            let checked = tx.validate(db.db()).map(|_| ());
            let expected = if refused {
                Err(TransactionError::BreaksSyntax(id))
            } else {
                Ok(())
            };
            assert_eq!(checked, expected, "{new} in {text}");
        }
    }
    for (path, text) in [
        ("B.java", "class B { int a\\b; }"),
        ("B.kt", "val a = 1 \\"),
    ] {
        let mut tx = RefactoringTransaction::new("create");
        tx.creates.push((path.to_owned(), text.to_owned()));
        assert_eq!(
            tx.validate(db.db()).map(|_| ()),
            Err(TransactionError::InvalidTarget(path.to_owned()))
        );
    }
}

/// REQ-9919: a transaction naming a file the workspace lacks is refused.
#[test]
fn a_missing_file_is_refused() {
    let db = TestDb::new();
    let mut tx = RefactoringTransaction::new("gone");
    assert_eq!(
        tx.edit(db.db(), FileId::new(77), TextRange::default(), "x"),
        Err(TransactionError::MissingFile(FileId::new(77)))
    );
}
