// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the import block.

use vlie_core::{AliasImports, StaticImports};
use vlie_test_mocks::TestDb;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::imports::*;
use vlie_ide_edit::transaction::TransactionError;
use vlie_salsa::SourceFile;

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

#[test]
fn conflicting_imports_use_the_exposed_name() {
    for (db, file) in [
        java("import a.Helper; import b.*; import static c.C.Other; class Local {}"),
        kotlin("import a.Type as Helper\nimport b.*\nclass Local"),
    ] {
        let block = ImportBlock::of(db.db(), file);
        let conflict = block.conflicting("Helper", "b.Helper").unwrap();
        assert_eq!(conflict, &block.imports()[0]);
        assert!(block.conflicting("Helper", &conflict.path).is_none());
        assert!(block.conflicting("Other", "b.Other").is_none());
        assert!(block.conflicting("Type", "b.Type").is_none());
        assert!(declares_top_level(db.db(), file, "Local"));
        assert!(!declares_top_level(db.db(), file, "Helper"));
    }
}

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let (range, insert) = edit.unwrap();
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

#[test]
fn the_block_reads_each_imports_group_path_and_alias() {
    let text = "package p;\nimport module java.base;\nimport java.util.*;\nimport static java.lang.Math.max;\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let read: Vec<(ImportGroup, &str)> = block
        .imports()
        .iter()
        .map(|i| (i.group, i.path.as_str()))
        .collect();
    assert_eq!(
        read,
        [
            (ImportGroup::Module, "java.base"),
            (ImportGroup::Type, "java.util.*"),
            (ImportGroup::Static, "java.lang.Math.max"),
        ]
    );
    let (db, file) = kotlin("package k\nimport a.b.C as D\nclass K");
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(block.imports()[0].path, "a.b.C");
    assert_eq!(block.imports()[0].alias.as_deref(), Some("D"));
}

/// REQ-9934: the first import of a file with no package declaration
/// goes after its header comment and, in Kotlin, its `@file:`
/// annotations, which must come first.
#[test]
fn the_first_import_of_a_default_package_file_follows_its_header() {
    let text = "/* Licensed. */\n\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(
        applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default())
        ),
        "/* Licensed. */\n\nimport b.B;\n\nclass A {}"
    );
    let text = "@file:JvmName(\"Utils\")\n\nfun f() = 1";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(
        applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default())
        ),
        "@file:JvmName(\"Utils\")\n\nimport b.B\n\nfun f() = 1"
    );
}

/// REQ-9934: a Java import goes among the type imports in path order,
/// before the statics.
#[test]
fn a_java_import_goes_to_its_place_before_the_statics() {
    let text = "package p;\n\nimport a.First;\nimport c.Third;\n\nimport static z.Z.z;\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.Second".into()], ImportLayout::default()),
    );
    assert_eq!(
        after,
        "package p;\n\nimport a.First;\nimport b.Second;\nimport c.Third;\n\nimport static z.Z.z;\nclass A {}"
    );
    let after = applied(
        text,
        block.edit(text, &[], &["d.Fourth".into()], ImportLayout::default()),
    );
    assert!(
        after.contains("import c.Third;\nimport d.Fourth;\n\nimport static"),
        "{after}"
    );
}

#[test]
fn a_type_import_before_only_statics_gets_its_own_group() {
    let text = "package p;\n\nimport static z.Z.z;\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
    );
    assert_eq!(
        after,
        "package p;\n\nimport b.B;\n\nimport static z.Z.z;\nclass A {}"
    );
}

#[test]
fn a_file_without_imports_gets_one_after_its_package() {
    let text = "package p;\n\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
    );
    assert_eq!(after, "package p;\n\nimport b.B;\n\nclass A {}");
    let text = "class A {}";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(
        applied(
            text,
            block.edit(text, &[], &["b.B".into()], ImportLayout::default())
        ),
        "import b.B\n\nclass A {}"
    );
}

/// ADR-0465: removing and adding in one edit keeps the untouched lines,
/// and two adds at one place come in order.
#[test]
fn one_edit_removes_and_adds_without_overlap() {
    let text = "import a.A;\nimport c.C;\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(
            text,
            &[0],
            &["d.E".into(), "d.D".into(), "b.B".into()],
            ImportLayout::default(),
        ),
    );
    assert_eq!(
        after,
        "import b.B;\nimport c.C;\nimport d.D;\nimport d.E;\nclass X {}"
    );
}

/// REQ-9931: organize drops the unused and the duplicate and orders the
/// rest into groups, and an organized block has nothing to do.
#[test]
fn organize_orders_and_groups_a_java_block() {
    let text = "package p;\nimport static z.Z.z;\nimport java.util.Map;\nimport java.util.List;\nimport java.util.Map;\nimport b.Unused;\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let unused = block.at(TextRange::at(
        TextSize::from(text.find("import b.Unused").unwrap() as u32),
        TextSize::from(1),
    ));
    let after = applied(
        text,
        block.organize(text, &[unused.unwrap()], ImportLayout::default()),
    );
    assert_eq!(
        after,
        "package p;\nimport java.util.List;\nimport java.util.Map;\n\nimport static z.Z.z;\nclass A {}"
    );
    let (db, file) = java(&after);
    assert_eq!(
        ImportBlock::of(db.db(), file).organize(&after, &[], ImportLayout::default()),
        None
    );
}

/// REQ-1351: an added Kotlin import goes to its place in the sorted block.
#[test]
fn adding_an_unaliased_import_preserves_kotlin_layout() {
    let text = "import p.Type as Alias\n\nclass K\n";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    let out = applied(
        text,
        block.edit(text, &[], &["p.Type".into()], ImportLayout::default()),
    );
    assert_eq!(out, "import p.Type\nimport p.Type as Alias\n\nclass K\n");
    assert_eq!(
        added(
            "package k\nimport a.First\nimport c.Third\nclass K",
            Language::Kotlin,
            "b.Second"
        ),
        "package k\nimport a.First\nimport b.Second\nimport c.Third\nclass K"
    );
}

#[test]
fn organize_orders_a_kotlin_block() {
    let text = "package k\nimport c.C\nimport a.A as Z\nimport c.C\nclass K";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(text, block.organize(text, &[], ImportLayout::default()));
    assert_eq!(after, "package k\nimport a.A as Z\nimport c.C\nclass K");
    let (db, file) = kotlin(&after);
    assert_eq!(
        ImportBlock::of(db.db(), file).organize(&after, &[], ImportLayout::default()),
        None
    );
}

#[test]
fn a_comment_inside_the_block_stops_organize() {
    let text = "import c.C;\n// keeps A for the plugin\nimport a.A;\nclass X {}";
    let (db, file) = java(text);
    assert_eq!(
        ImportBlock::of(db.db(), file).organize(text, &[], ImportLayout::default()),
        None
    );
}

fn statics_first() -> ImportLayout {
    ImportLayout::new(StaticImports::First, AliasImports::Sorted)
}

fn aliases_last() -> ImportLayout {
    ImportLayout::new(StaticImports::Last, AliasImports::Last)
}

/// REQ-3313: `static_imports = "first"` puts the static group before the
/// type group, organize is idempotent, and the header comment stays.
#[test]
fn organize_follows_the_static_import_placement() {
    let text = "// Header.\npackage p;\nimport java.util.Map;\nimport static z.Z.z;\nimport java.util.List;\nimport static a.A.a;\nclass A {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(text, block.organize(text, &[], statics_first()));
    assert_eq!(
        after,
        "// Header.\npackage p;\nimport static a.A.a;\nimport static z.Z.z;\n\nimport java.util.List;\nimport java.util.Map;\nclass A {}"
    );
    let (db, file) = java(&after);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(block.organize(&after, &[], statics_first()), None);
    // The default placement reorders the same block.
    assert!(
        block
            .organize(&after, &[], ImportLayout::default())
            .is_some()
    );
}

#[test]
fn a_java_import_joins_its_group_under_either_static_placement() {
    let text = "import static a.A.a;\n\nimport java.util.List;\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["java.util.Map".into()], statics_first()),
    );
    assert_eq!(
        after,
        "import static a.A.a;\n\nimport java.util.List;\nimport java.util.Map;\nclass X {}"
    );
    // A type import added before any type group starts its own, after the statics.
    let text = "import static a.A.a;\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], statics_first()),
    );
    assert_eq!(after, "import static a.A.a;\n\nimport b.B;\nclass X {}");
    // Under the default, the same add lands before the statics.
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
    );
    assert_eq!(after, "import b.B;\n\nimport static a.A.a;\nclass X {}");
}

/// REQ-3313: `alias_imports = "last"` moves Kotlin aliases to a trailing
/// section, organize is idempotent, and an added import joins its section.
#[test]
fn kotlin_aliases_form_a_trailing_section_when_configured() {
    let text = "package k\nimport c.C\nimport a.A as Z\nimport b.B\nclass K";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(text, block.organize(text, &[], aliases_last()));
    assert_eq!(
        after,
        "package k\nimport b.B\nimport c.C\n\nimport a.A as Z\nclass K"
    );
    let (db, file) = kotlin(&after);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(block.organize(&after, &[], aliases_last()), None);
    let added = applied(
        &after,
        block.edit(&after, &[], &["z.Z".into()], aliases_last()),
    );
    assert_eq!(
        added,
        "package k\nimport b.B\nimport c.C\nimport z.Z\n\nimport a.A as Z\nclass K"
    );
    // The default order has no sections, so the block is reordered by path.
    assert!(
        block
            .organize(&after, &[], ImportLayout::default())
            .is_some()
    );
}

/// A comment between imports stops organize under every layout, so the
/// user's text is never moved.
#[test]
fn a_comment_inside_the_block_stops_organize_under_every_layout() {
    let text = "import b.B;\n// keeps A for the plugin\nimport static a.A.a;\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(block.organize(text, &[], statics_first()), None);
    let text = "import b.B\n// keeps the alias\nimport a.A as Z\nclass X";
    let (db, file) = kotlin(text);
    let block = ImportBlock::of(db.db(), file);
    assert_eq!(block.organize(text, &[], aliases_last()), None);
}

/// REQ-3313: an import added after one that ends its line with a comment
/// goes past the comment, so the comment stays with its import, under both
/// static placements.
#[test]
fn an_added_import_keeps_a_trailing_comment_with_its_import() {
    let text = "import static a.A.a; // keep\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], statics_first()),
    );
    assert_eq!(
        after,
        "import static a.A.a; // keep\n\nimport b.B;\nclass X {}"
    );
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
    );
    assert_eq!(
        after,
        "import b.B;\n\nimport static a.A.a; // keep\nclass X {}"
    );
    let text = "import a.A; /* keep */\nclass X {}";
    let (db, file) = java(text);
    let block = ImportBlock::of(db.db(), file);
    let after = applied(
        text,
        block.edit(text, &[], &["b.B".into()], ImportLayout::default()),
    );
    assert_eq!(after, "import a.A; /* keep */\nimport b.B;\nclass X {}");
}

/// REQ-3313: the add-import transaction completion and the add-import fix
/// send orders by the layout in the file's options.
#[test]
fn the_import_transaction_follows_the_layout_of_the_options() {
    let text = "import static a.A.a;\nclass X {}";
    let (db, file) = java(text);
    let options = vlie_ide_edit::formatting::FormatOptions::default().with_imports(statics_first());
    let tx = import_transaction(db.db(), file, "b.B", &options).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
        "import static a.A.a;\n\nimport b.B;\nclass X {}"
    );
    let tx = import_transaction(
        db.db(),
        file,
        "b.B",
        &vlie_ide_edit::formatting::FormatOptions::default(),
    )
    .unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
        "import b.B;\n\nimport static a.A.a;\nclass X {}"
    );
    let text = "import c.C as Cc\n\nclass K";
    let (db, file) = kotlin(text);
    let options = vlie_ide_edit::formatting::FormatOptions::default().with_imports(aliases_last());
    let tx = import_transaction(db.db(), file, "d.D", &options).unwrap();
    assert_eq!(
        vlie_ide_edit::transaction::apply(text, &tx.file_edits[0].edits),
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

/// Adds `path` to the block of `text` under the default layout.
fn added(text: &str, language: Language, path: &str) -> String {
    let block = ImportBlock::from_text("A", text, language);
    applied(
        text,
        block.edit(text, &[], &[path.into()], ImportLayout::default()),
    )
}

/// REQ-9931: a comment that ends the last import's line belongs to that
/// import, so ordering the block would hand it to another one.
#[test]
fn a_comment_after_the_last_import_stops_organize() {
    for (text, language) in [
        (
            "import b.B;\nimport a.A; // keep A\nclass X {}",
            Language::Java,
        ),
        (
            "import b.B\nimport a.A /* keep */ // A\nclass X",
            Language::Kotlin,
        ),
        (
            "import b.B;\nimport a.A; /* keep A\n on two lines */\nclass X {}",
            Language::Java,
        ),
    ] {
        let block = ImportBlock::from_text("A", text, language);
        for remove in [&[][..], &[1]] {
            assert_eq!(
                block.organize(text, remove, ImportLayout::default()),
                None,
                "{text}"
            );
        }
    }
}

/// REQ-9931: Kotlin still reads an import below a declaration, so organizing
/// must not take the lines between two imports for the block's own.
#[test]
fn code_between_imports_stops_organize() {
    let text = "import b.B\nclass X\nimport a.A\n";
    let block = ImportBlock::from_text("A.kt", text, Language::Kotlin);
    assert_eq!(block.imports().len(), 2);
    assert_eq!(block.organize(text, &[], ImportLayout::default()), None);
    let after = applied(
        text,
        block.edit_repathing(
            text,
            &[],
            &[],
            &[(0, "c.B".into())],
            ImportLayout::default(),
        ),
    );
    assert_eq!(after, "class X\nimport a.A\nimport c.B\n");
}

/// REQ-9934: a comment that ends a line stays on it when an import is added
/// below, whether a package declaration or an import comes before it.
#[test]
fn an_added_import_goes_below_a_line_that_ends_in_comments() {
    assert_eq!(
        added("package p; // keep\nclass A {}", Language::Java, "b.B"),
        "package p; // keep\n\nimport b.B;\nclass A {}"
    );
    assert_eq!(
        added("package p /* keep */\nclass A", Language::Kotlin, "b.B"),
        "package p /* keep */\n\nimport b.B\nclass A"
    );
    assert_eq!(
        added(
            "import a.A; /* one */ // two\nclass X {}",
            Language::Java,
            "b.B"
        ),
        "import a.A; /* one */ // two\nimport b.B;\nclass X {}"
    );
    assert_eq!(
        added(
            "import a.A; /* one\n two */\nclass X {}",
            Language::Java,
            "b.B"
        ),
        "import a.A; /* one\n two */\nimport b.B;\nclass X {}"
    );
}

/// REQ-1442: an import that moves to a new path takes the comment that ends
/// its line along, instead of leaving it to the import below.
#[test]
fn a_repathed_import_takes_its_comment_along() {
    let repathed = |text: &str, language, index: usize, path: &str| {
        let block = ImportBlock::from_text("A", text, language);
        applied(
            text,
            block.edit_repathing(
                text,
                &[],
                &[],
                &[(index, path.into())],
                ImportLayout::default(),
            ),
        )
    };
    assert_eq!(
        repathed(
            "import a.A; // why\nimport b.B;\nclass X {}",
            Language::Java,
            0,
            "c.A"
        ),
        "import b.B;\nimport c.A; // why\nclass X {}"
    );
    assert_eq!(
        repathed("import a.A // why\nclass X", Language::Kotlin, 0, "c.A"),
        "import c.A // why\nclass X"
    );
    // The comment must not swallow code that shares the line of the import
    // it now follows.
    assert_eq!(
        repathed(
            "import a.A; // why\nimport b.B; class X {}",
            Language::Java,
            0,
            "c.A"
        ),
        "import b.B;\nimport c.A; // why\n class X {}"
    );
    // The file imports the new path already, so the comment stays behind.
    assert_eq!(
        repathed(
            "import a.A; // why\nimport c.A;\nclass X {}",
            Language::Java,
            0,
            "c.A"
        ),
        " // why\nimport c.A;\nclass X {}"
    );
}

/// REQ-9930: Kotlin reads a keyword in a Java package name only in
/// backticks, so an import spells it with them and compares without them.
#[test]
fn a_kotlin_import_quotes_the_names_that_need_backticks() {
    assert_eq!(
        added("class X", Language::Kotlin, "a.in.B"),
        "import a.`in`.B\n\nclass X"
    );
    assert_eq!(
        added("class X", Language::Kotlin, "a.in.*"),
        "import a.`in`.*\n\nclass X"
    );
    assert_eq!(
        added("class X {}", Language::Java, "a.in.B"),
        "import a.in.B;\n\nclass X {}"
    );
    let text = "import a.`in`.`B`\nimport c.`is`.*\nclass X";
    let block = ImportBlock::from_text("A.kt", text, Language::Kotlin);
    assert!(block.imports_type("a.in.B"));
    assert!(block.imports_type("c.is.D"));
    assert!(block.conflicting("B", "a.in.B").is_none());
    assert!(block.conflicting("B", "b.B").is_some());
}

/// REQ-9931: a block in order is organized whatever ends its lines, and an
/// edit ends the lines it writes as the file does.
#[test]
fn an_import_edit_keeps_the_files_line_endings() {
    let text = "import a.A;\r\nimport c.C;\r\n\r\nimport static s.S.s;\r\nclass X {}\r\n";
    let block = ImportBlock::from_text("X.java", text, Language::Java);
    assert_eq!(block.organize(text, &[], ImportLayout::default()), None);
    assert_eq!(
        added(text, Language::Java, "b.B"),
        text.replace("import c.C;", "import b.B;\r\nimport c.C;")
    );
    let text = "import b.B\r\nimport a.A\r\nclass X\r\n";
    let block = ImportBlock::from_text("X.kt", text, Language::Kotlin);
    assert_eq!(
        applied(text, block.organize(text, &[], ImportLayout::default())),
        "import a.A\r\nimport b.B\r\nclass X\r\n"
    );
    let (range, inserted) = block
        .edit(text, &[], &["c.C".into()], ImportLayout::default())
        .unwrap();
    let (range, normalized) = vlie_ide_edit::formatting::normalize_generated_edit(
        text,
        range,
        inserted,
        Language::Kotlin,
        &vlie_ide_edit::formatting::FormatOptions::default(),
    );
    assert_eq!(
        applied(text, Some((range, normalized))),
        "import b.B\r\nimport a.A\r\nimport c.C\r\nclass X\r\n"
    );
}
