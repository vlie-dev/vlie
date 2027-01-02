// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `file_moves/links.rs` and `file_moves/modules.rs`.

use smol_str::SmolStr;
use vlie_core::Language;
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

fn run_moves(
    files: &[(&str, Language, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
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
    let tx = moved_files(db.db(), &planned, &|_| ImportLayout::default())?;
    Ok(applied(&db, &tx, &sources))
}

#[test]
fn java_markdown_doc_comment_links_update_on_file_move() {
    let out = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {\n    public void ping() {}\n}\n",
            ),
            (
                "src/p/Peer.java",
                Language::Java,
                "package p;\n\n/// See [A] and [A#ping()].\npublic class Peer {}\n",
            ),
            (
                "src/q/Other.java",
                Language::Java,
                "package q;\n\n/// Refers to [p.A] and [p.A#ping()].\npublic class Other {}\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    assert_eq!(
        out[1],
        "package p;\n\n/// See [r.A] and [r.A#ping()].\npublic class Peer {}\n"
    );
    assert_eq!(
        out[2],
        "package q;\n\n/// Refers to [r.A] and [r.A#ping()].\npublic class Other {}\n"
    );
}

#[test]
fn kdoc_links_to_top_level_functions_properties_typealiases_and_backticked_names_update() {
    let out = run_moves(
        &[
            (
                "src/p/Defs.kt",
                Language::Kotlin,
                "package p\n\nfun make(): Int = 1\nval size: Int = 2\ntypealias Label = Docs\nclass `when`\n",
            ),
            (
                "src/p/Docs.kt",
                Language::Kotlin,
                "package p\n\n/** Uses [make], [size], and [`when`]. */\nclass Docs\n",
            ),
            (
                "src/q/QualDocs.kt",
                Language::Kotlin,
                "package q\n\n/** Uses [p.make], [p.size], and [p.`when`]. */\nclass QualDocs\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    assert_eq!(
        out[1],
        "package p\n\n/** Uses [r.make], [r.size], and [r.`when`]. */\nclass Docs\n"
    );
    assert_eq!(
        out[2],
        "package q\n\n/** Uses [r.make], [r.size], and [r.`when`]. */\nclass QualDocs\n"
    );
}

#[test]
fn links_to_type_moved_to_default_package_follow_java_vs_kotlin_rules() {
    // Java in another package cannot name a default-package class, so the link stays untouched.
    let java_out = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {}\n",
            ),
            (
                "src/q/Doc.java",
                Language::Java,
                "package q;\n\n/** See {@link p.A}. */\npublic class Doc {}\n",
            ),
        ],
        &[(0, Some(""), None)],
    )
    .unwrap();
    assert_eq!(
        java_out[1],
        "package q;\n\n/** See {@link p.A}. */\npublic class Doc {}\n"
    );

    // Kotlin CAN name a default-package class, so `[p.A]` simplifies to `[A]`.
    let kt_out = run_moves(
        &[
            ("src/p/A.kt", Language::Kotlin, "package p\n\nclass A\n"),
            (
                "src/q/Doc.kt",
                Language::Kotlin,
                "package q\n\n/** See [p.A]. */\nclass Doc\n",
            ),
        ],
        &[(0, Some(""), None)],
    )
    .unwrap();
    assert_eq!(kt_out[1], "package q\n\n/** See [A]. */\nclass Doc\n");
}

#[test]
fn unqualified_doc_link_stays_unqualified_when_destination_is_wildcard_imported() {
    let out = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {}\n",
            ),
            (
                "src/r/R.java",
                Language::Java,
                "package r;\n\npublic class R {}\n",
            ),
            (
                "src/p/Doc.java",
                Language::Java,
                "package p;\n\nimport r.*;\n\n/** See {@link A}. */\npublic class Doc { R r; }\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    // `Doc` already has `import r.*;`, so `{@link A}` remains in scope without qualifying.
    assert_eq!(
        out[2],
        "package p;\n\nimport r.*;\n\n/** See {@link A}. */\npublic class Doc { R r; }\n"
    );
}

#[test]
fn doc_link_prefix_boundary_does_not_corrupt_longer_type_name() {
    let out = run_moves(
        &[
            (
                "src/p/Foo.java",
                Language::Java,
                "package p;\n\npublic class Foo {}\n",
            ),
            (
                "src/p/FooBar.java",
                Language::Java,
                "package p;\n\npublic class FooBar {}\n",
            ),
            (
                "src/p/Doc.java",
                Language::Java,
                "package p;\n\n/** Links {@link Foo} and {@link FooBar}. */\npublic class Doc {}\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    assert_eq!(
        out[2],
        "package p;\n\n/** Links {@link r.Foo} and {@link FooBar}. */\npublic class Doc {}\n"
    );
}

#[test]
fn module_opens_directive_splits_collides_and_deduplicates_on_file_moves() {
    // Splitting `opens p;` across two destination packages `q` and `r`.
    let split = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    opens p;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
            (
                "src/p/B.java",
                Language::Java,
                "package p;\npublic class B {}\n",
            ),
        ],
        &[(1, Some("q"), None), (2, Some("r"), None)],
    )
    .unwrap();
    assert_eq!(split[0], "module app {\n    opens q;\n    opens r;\n}\n");

    // Colliding `opens p to m1;` moving into `q` which is already `opens q to m2;` is refused.
    let collide = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    opens p to m1;\n    opens q to m2;\n}\n",
            ),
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
        &[(1, Some("q"), None)],
    )
    .unwrap_err();
    assert_eq!(
        collide,
        RenameError::NotRenamable {
            reason: "a package into one that the module exports or opens to other modules",
        }
    );

    // Covered `opens p to m1;` moving into `q` which has unqualified `opens q;` drops the redundant directive.
    let covered = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    opens p to m1;\n    opens q;\n}\n",
            ),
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
        &[(1, Some("q"), None)],
    )
    .unwrap();
    assert_eq!(covered[0], "module app {\n    opens q;\n}\n");
}

#[test]
fn module_directives_on_same_line_as_opening_brace_and_crlf_endings_are_handled() {
    // Directive on the same line as `{`: `line_start` is empty so nothing before `exports` is deleted.
    let inline = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app { exports p; }\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();
    assert_eq!(inline[0], "module app { exports q; }\n");

    // CRLF line endings preserved when splitting and removing directives.
    let crlf_split = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\r\n    exports p;\r\n}\r\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\r\npublic class A {}\r\n",
            ),
            (
                "src/p/B.java",
                Language::Java,
                "package p;\r\npublic class B {}\r\n",
            ),
        ],
        &[(1, Some("q"), None), (2, Some("r"), None)],
    )
    .unwrap();
    assert_eq!(
        crlf_split[0],
        "module app {\r\n    exports q;\r\n    exports r;\r\n}\r\n"
    );

    let crlf_remove = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\r\n    exports p to m1;\r\n    exports q;\r\n}\r\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\r\npublic class A {}\r\n",
            ),
            (
                "src/q/B.java",
                Language::Java,
                "package q;\r\npublic class B {}\r\n",
            ),
        ],
        &[(1, Some("q"), None)],
    )
    .unwrap();
    assert_eq!(crlf_remove[0], "module app {\r\n    exports q;\r\n}\r\n");
}

#[test]
fn moving_file_of_named_module_to_default_package_is_refused() {
    let err = run_moves(
        &[
            (
                "src/module-info.java",
                Language::Java,
                "module app {\n    exports p;\n}\n",
            ),
            (
                "src/p/A.java",
                Language::Java,
                "package p;\npublic class A {}\n",
            ),
        ],
        &[(1, Some(""), None)],
    )
    .unwrap_err();
    assert_eq!(
        err,
        RenameError::NotRenamable {
            reason: "a file of a named module that would then be in the default package",
        }
    );
}
