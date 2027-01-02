// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Batch file-move, cross-language Java/Kotlin move, and per-file `ImportLayout`
//! contract tests for `vlie_ide_rename::file_moves`.

use std::sync::atomic::{AtomicUsize, Ordering};

use smol_str::SmolStr;
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_ide_edit::{
    formatting::ImportLayout,
    transaction::{RefactoringTransaction, apply},
};
use vlie_ide_rename::{
    file_moves::{FileMove, PackageName, moved_files},
    rename::RenameError,
};
use vlie_salsa::{SourceFile, TestDb};

fn applied(db: &TestDb, tx: &RefactoringTransaction, files: &[SourceFile]) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let id = file.file_id(db.db());
            let text = file.content(db.db());
            match tx.file_edits.iter().find(|e| e.file == id) {
                Some(edit) => apply(text, &edit.edits),
                None => text.to_string(),
            }
        })
        .collect()
}

fn run_batch(
    files: &[(&str, Language, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
    layout: ImportLayout,
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|&(path, lang, text)| db.add_file_at(path, text, lang).0)
        .collect();
    db.seal_workspace();
    let planned: Vec<FileMove> = moves
        .iter()
        .map(|&(idx, pkg, stem)| FileMove {
            file: sources[idx],
            package: pkg.map(|p| PackageName::for_source(db.db(), sources[idx], p).unwrap()),
            stem: stem.map(SmolStr::from),
        })
        .collect();
    let tx = moved_files(db.db(), &planned, &|_| layout)?;
    Ok(applied(&db, &tx, &sources))
}

#[test]
fn three_way_cyclic_package_rotation_preserves_references_without_conflicts() {
    let out = run_batch(
        &[
            (
                "src/a/Node.java",
                Language::Java,
                "package a;\n\nimport b.Node;\n\npublic class Node {}\n",
            ),
            (
                "src/b/Node.java",
                Language::Java,
                "package b;\n\npublic class Node {}\n",
            ),
            (
                "src/c/Node.java",
                Language::Java,
                "package c;\n\npublic class Node {}\n",
            ),
            (
                "src/u/User.java",
                Language::Java,
                "package u;\n\nimport a.Node;\n\nclass User { Node n; }\n",
            ),
        ],
        &[
            (0, Some("b"), None),
            (1, Some("c"), None),
            (2, Some("a"), None),
        ],
        ImportLayout::default(),
    )
    .unwrap();

    assert!(out[0].starts_with("package b;\n"));
    assert!(out[1].starts_with("package c;\n"));
    assert!(out[2].starts_with("package a;\n"));
    assert_eq!(
        out[3],
        "package u;\n\nimport b.Node;\n\nclass User { Node n; }\n"
    );
}

#[test]
fn batch_moving_two_mutually_referencing_files_together_adds_no_redundant_imports() {
    let out = run_batch(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A { B b; }\n",
            ),
            (
                "src/p/B.java",
                Language::Java,
                "package p;\n\npublic class B { A a; }\n",
            ),
            (
                "src/p/C.java",
                Language::Java,
                "package p;\n\npublic class C { A a; B b; }\n",
            ),
        ],
        &[(0, Some("q"), None), (1, Some("q"), None)],
        ImportLayout::default(),
    )
    .unwrap();

    // `A` and `B` move together into `q`, so neither needs to import the other.
    assert_eq!(out[0], "package q;\n\npublic class A { B b; }\n");
    assert_eq!(out[1], "package q;\n\npublic class B { A a; }\n");
    // `C` stays in `p` and gains imports for both `q.A` and `q.B`.
    assert_eq!(
        out[2],
        "package p;\n\nimport q.A;\nimport q.B;\n\npublic class C { A a; B b; }\n"
    );
}

#[test]
fn batch_moving_mutually_referencing_files_with_simultaneous_stem_renames() {
    let out = run_batch(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A { B b; }\n",
            ),
            (
                "src/p/B.java",
                Language::Java,
                "package p;\n\npublic class B { A a; }\n",
            ),
            (
                "src/q/User.java",
                Language::Java,
                "package q;\n\nimport p.A;\nimport p.B;\n\nclass User { A a; B b; }\n",
            ),
        ],
        &[(0, Some("r"), Some("Alpha")), (1, Some("s"), Some("Beta"))],
        ImportLayout::default(),
    )
    .unwrap();

    assert_eq!(
        out[0],
        "package r;\n\nimport s.Beta;\n\npublic class Alpha { Beta b; }\n"
    );
    assert_eq!(
        out[1],
        "package s;\n\nimport r.Alpha;\n\npublic class Beta { Alpha a; }\n"
    );
    assert_eq!(
        out[2],
        "package q;\n\nimport r.Alpha;\nimport s.Beta;\n\nclass User { Alpha a; Beta b; }\n"
    );
}

#[test]
fn cross_language_java_class_move_updates_kotlin_property_accessor_users() {
    let out = run_batch(
        &[
            (
                "src/p/Bean.java",
                Language::Java,
                "package p;\n\npublic class Bean {\n    private int count;\n    public int getCount() { return count; }\n    public void setCount(int v) { count = v; }\n}\n",
            ),
            (
                "src/p/UseBean.kt",
                Language::Kotlin,
                "package p\n\nfun bump(b: Bean): Int {\n    b.count += 1\n    return b.count\n}\n",
            ),
            (
                "src/q/OtherBean.kt",
                Language::Kotlin,
                "package q\n\nimport p.Bean\n\nfun read(b: Bean): Int = b.count\n",
            ),
        ],
        &[(0, Some("r"), None)],
        ImportLayout::default(),
    )
    .unwrap();

    assert!(out[0].starts_with("package r;\n"));
    assert_eq!(
        out[1],
        "package p\n\nimport r.Bean\n\nfun bump(b: Bean): Int {\n    b.count += 1\n    return b.count\n}\n"
    );
    assert_eq!(
        out[2],
        "package q\n\nimport r.Bean\n\nfun read(b: Bean): Int = b.count\n"
    );
}

#[test]
fn cross_language_kotlin_facade_and_jvm_name_move_updates_java_callers() {
    let out = run_batch(
        &[
            (
                "src/p/MathOps.kt",
                Language::Kotlin,
                "package p\n\nfun twice(x: Int): Int = x * 2\n",
            ),
            (
                "src/p/NamedOps.kt",
                Language::Kotlin,
                "@file:JvmName(\"CustomMath\")\npackage p\n\nfun triple(x: Int): Int = x * 3\n",
            ),
            (
                "src/q/JavaUser.java",
                Language::Java,
                "package q;\n\nimport p.CustomMath;\nimport p.MathOpsKt;\n\nclass JavaUser {\n    int f(int n) { return MathOpsKt.twice(n) + CustomMath.triple(n); }\n}\n",
            ),
            (
                "src/q/StaticUser.java",
                Language::Java,
                "package q;\n\nimport static p.MathOpsKt.twice;\n\nclass StaticUser {\n    int g(int n) { return twice(n); }\n}\n",
            ),
        ],
        &[(0, Some("r"), None), (1, Some("r"), None)],
        ImportLayout::default(),
    )
    .unwrap();

    assert!(out[0].starts_with("package r\n"));
    assert!(out[1].contains("package r\n"));
    assert!(out[2].contains("import r.CustomMath;"));
    assert!(out[2].contains("import r.MathOpsKt;"));
    assert!(!out[2].contains("import p."));
    assert!(out[3].contains("import static r.MathOpsKt.twice;"));
}

#[test]
fn layout_callback_is_invoked_only_for_files_whose_imports_are_edited() {
    let mut db = TestDb::new();
    let a = db
        .add_file_at(
            "src/p/A.java",
            "package p;\n\npublic class A {}\n",
            Language::Java,
        )
        .0;
    let user = db
        .add_file_at(
            "src/q/User.java",
            "package q;\n\nimport p.A;\n\nclass User { A a; }\n",
            Language::Java,
        )
        .0;
    let unrelated = db
        .add_file_at(
            "src/z/Unrelated.java",
            "package z;\n\nclass Unrelated {}\n",
            Language::Java,
        )
        .0;
    db.seal_workspace();

    let calls = AtomicUsize::new(0);
    let tx = moved_files(
        db.db(),
        &[FileMove {
            file: a,
            package: PackageName::for_source(db.db(), a, "r"),
            stem: None,
        }],
        &|file_id| {
            calls.fetch_add(1, Ordering::Relaxed);
            assert_eq!(file_id, user.file_id(db.db()));
            ImportLayout::default()
        },
    )
    .unwrap();

    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(
        applied(&db, &tx, &[unrelated])[0],
        "package z;\n\nclass Unrelated {}\n"
    );
}

#[test]
fn kotlin_alias_and_java_static_import_layouts_order_repathed_imports() {
    let java_out = run_batch(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A { public static final int X = 1; }\n",
            ),
            (
                "src/q/User.java",
                Language::Java,
                "package q;\n\nimport a.B;\n\nimport static p.A.X;\n\nclass User { int x = X; }\n",
            ),
        ],
        &[(0, Some("r"), None)],
        ImportLayout::new(StaticImports::Last, AliasImports::Sorted),
    )
    .unwrap();
    assert_eq!(
        java_out[1],
        "package q;\n\nimport a.B;\n\nimport static r.A.X;\n\nclass User { int x = X; }\n"
    );

    let kt_out = run_batch(
        &[
            ("src/p/A.kt", Language::Kotlin, "package p\n\nclass A\n"),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport z.Z\nimport p.A as Alias\n\nfun f(a: Alias): Alias = a\n",
            ),
        ],
        &[(0, Some("a"), None)],
        ImportLayout::new(StaticImports::First, AliasImports::Last),
    )
    .unwrap();
    assert_eq!(
        kt_out[1],
        "package q\n\nimport z.Z\n\nimport a.A as Alias\n\nfun f(a: Alias): Alias = a\n"
    );
}

#[test]
fn two_moved_files_claiming_the_same_destination_class_name_are_refused() {
    let err = run_batch(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
            (
                "src/q/B.java",
                Language::Java,
                "package q;\npublic class B {}\n",
            ),
        ],
        &[
            (0, Some("r"), Some("Shared")),
            (1, Some("r"), Some("Shared")),
        ],
        ImportLayout::default(),
    )
    .unwrap_err();
    assert_eq!(
        err,
        RenameError::Conflict {
            conflicting_with: SmolStr::from("r.Shared"),
        }
    );
}
