// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the edits a file move makes.

use vlie_core::{AliasImports, StaticImports};
use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_ide_edit::{formatting::ImportLayout, transaction::RefactoringTransaction};
use vlie_ide_rename::{file_moves::*, rename::RenameError};
use vlie_salsa::SourceFile;

mod effects_tests;
mod joined_tests;
mod physical_tests;

/// The text of each of `files` once `transaction` is applied.
pub(super) fn applied(
    db: &TestDb,
    transaction: &RefactoringTransaction,
    files: &[SourceFile],
) -> Vec<String> {
    files
        .iter()
        .map(|file| {
            let id = file.file_id(db.db());
            let text = file.content(db.db());
            match transaction.file_edits.iter().find(|e| e.file == id) {
                Some(edit) => vlie_ide_edit::transaction::apply(text, &edit.edits),
                None => text.to_string(),
            }
        })
        .collect()
}

/// REQ-9866: a file moved to another package declares it, an import of
/// its type follows it, and the files of the old package that used it,
/// and the moved file that used them, gain an import, in Java.
#[test]
fn a_java_file_moved_to_another_package_takes_its_imports() {
    let mut db = TestDb::new();
    let lang = Language::Java;
    let a = db
        .add_file_at(
            "src/p/A.java",
            "package p;\n\npublic class A { B b; }\n",
            lang,
        )
        .0;
    let b = db
        .add_file_at(
            "src/p/B.java",
            "package p;\n\npublic class B { A a; }\n",
            lang,
        )
        .0;
    let user = db
        .add_file_at(
            "src/q/User.java",
            "package q;\n\nimport p.A;\n\nclass User { A a; }\n",
            lang,
        )
        .0;
    db.seal_workspace();
    let moved = moved_files(
        db.db(),
        &[FileMove {
            file: a,
            package: PackageName::for_source(db.db(), a, "r"),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &moved, &[a, b, user]),
        [
            "package r;\n\nimport p.B;\n\npublic class A { B b; }\n",
            "package p;\n\nimport r.A;\n\npublic class B { A a; }\n",
            "package q;\n\nimport r.A;\n\nclass User { A a; }\n",
        ]
    );
    assert!(moved.moves.is_empty());
}

/// REQ-3313: the import a move adds goes where the edited file's layout
/// puts it, which a per-file layout sets.
#[test]
fn a_moved_types_import_follows_the_edited_files_layout() {
    let mut db = TestDb::new();
    let lang = Language::Java;
    let a = db
        .add_file_at("src/p/A.java", "package p;\n\npublic class A {}\n", lang)
        .0;
    let user = db
        .add_file_at(
            "src/q/User.java",
            "package q;\n\nimport static s.S.*;\n\nimport p.A;\nimport t.T;\n\nclass User { A a; T t; }\n",
            lang,
        )
        .0;
    db.seal_workspace();
    let moves = [FileMove {
        file: a,
        package: PackageName::for_source(db.db(), a, "r"),
        stem: None,
    }];
    let first = ImportLayout::new(
        vlie_core::StaticImports::First,
        vlie_core::AliasImports::Sorted,
    );
    let moved = moved_files(db.db(), &moves, &|_| first).unwrap();
    assert_eq!(
        applied(&db, &moved, &[user])[0],
        "package q;\n\nimport static s.S.*;\n\nimport r.A;\nimport t.T;\n\nclass User { A a; T t; }\n"
    );
}

/// REQ-9866: the same move in Kotlin, where a top-level function's
/// import follows it too.
#[test]
fn a_kotlin_file_moved_to_another_package_takes_its_imports() {
    let mut db = TestDb::new();
    let lang = Language::Kotlin;
    let a = db
        .add_file_at(
            "src/p/A.kt",
            "package p\n\nclass A(val b: B)\n\nfun make() = 1\n",
            lang,
        )
        .0;
    let b = db
        .add_file_at("src/p/B.kt", "package p\n\nclass B(val a: A?)\n", lang)
        .0;
    let user = db
        .add_file_at(
            "src/q/User.kt",
            "package q\n\nimport p.A\nimport p.make\n\nclass User(val a: A)\n",
            lang,
        )
        .0;
    db.seal_workspace();
    let moved = moved_files(
        db.db(),
        &[FileMove {
            file: a,
            package: PackageName::for_source(db.db(), a, "r"),
            stem: None,
        }],
        &|_| ImportLayout::default(),
    )
    .unwrap();
    assert_eq!(
        applied(&db, &moved, &[a, b, user]),
        [
            "package r\n\nimport p.B\n\nclass A(val b: B)\n\nfun make() = 1\n",
            "package p\n\nimport r.A\n\nclass B(val a: A?)\n",
            "package q\n\nimport r.A\nimport r.make\n\nclass User(val a: A)\n",
        ]
    );
}

/// The texts of `shown` once each file at `files` moves as its
/// `(package, stem)` says.
pub(super) fn moved_texts(
    lang: Language,
    files: &[(&str, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
) -> Vec<String> {
    moved_texts_in(ImportLayout::default(), lang, files, moves)
}

/// [`moved_texts`] with `layout` as every file's import layout.
fn moved_texts_in(
    layout: ImportLayout,
    lang: Language,
    files: &[(&str, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
) -> Vec<String> {
    try_moved_texts_in(layout, lang, files, moves).unwrap()
}

/// [`moved_texts_in`], or why the move is refused.
pub(super) fn try_moved_texts_in(
    layout: ImportLayout,
    lang: Language,
    files: &[(&str, &str)],
    moves: &[(usize, Option<&str>, Option<&str>)],
) -> Result<Vec<String>, RenameError> {
    let mut db = TestDb::new();
    let sources: Vec<SourceFile> = files
        .iter()
        .map(|(path, text)| {
            let lang = if path.ends_with(".java") {
                Language::Java
            } else {
                lang
            };
            db.add_file_at(path, text, lang).0
        })
        .collect();
    db.seal_workspace();
    let moves: Vec<FileMove> = moves
        .iter()
        .map(|&(index, package, stem)| FileMove {
            file: sources[index],
            package: package
                .map(|name| PackageName::for_source(db.db(), sources[index], name).unwrap()),
            stem: stem.map(SmolStr::from),
        })
        .collect();
    let moved = moved_files(db.db(), &moves, &|_| layout)?;
    Ok(applied(&db, &moved, &sources))
}

/// REQ-9866: Kotlin declarations and their overloads follow a package move.
#[test]
fn kotlin_top_level_references_follow_a_file_move() {
    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/A.kt",
                "package p\n\nfun make() = 1\nfun make(n: Int) = helper(n) + offset\nval size = 2\n",
            ),
            (
                "src/p/B.kt",
                "package p\n\nfun helper() = 1\nfun helper(n: Int) = n\nval offset = 2\nval samePackage = make(1) + size\n",
            ),
            (
                "src/q/Star.kt",
                "package q\n\nimport p.*\n\nval fromStar = make() + make(1) + size\n",
            ),
            (
                "src/q/Qualified.kt",
                "package q\n\nval qualified = p.make() + p.make(1) + p.size\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        kotlin,
        [
            "package r\n\nimport p.helper\nimport p.offset\n\nfun make() = 1\nfun make(n: Int) = helper(n) + offset\nval size = 2\n",
            "package p\n\nimport r.make\nimport r.size\n\nfun helper() = 1\nfun helper(n: Int) = n\nval offset = 2\nval samePackage = make(1) + size\n",
            "package q\n\nimport p.*\nimport r.make\nimport r.size\n\nval fromStar = make() + make(1) + size\n",
            "package q\n\nval qualified = r.make() + r.make(1) + r.size\n",
        ]
    );
}

/// BUG-0840, REQ-9866: a name qualified by the moved type's old package
/// follows the type to its new package, in Java and Kotlin.
#[test]
fn a_qualified_name_follows_the_moved_type() {
    let java = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            (
                "src/q/U.java",
                "package q;\n\nclass U { p.A a = new p.A(); }\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(java[1], "package q;\n\nclass U { r.A a = new r.A(); }\n");
    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            ("src/q/U.kt", "package q\n\nclass U(val a: p.A)\n"),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(kotlin[1], "package q\n\nclass U(val a: r.A)\n");
}

/// A type moved into the default package is named bare, and text before
/// a qualified name that isn't one byte a character is never cut.
#[test]
fn a_qualified_name_into_the_default_package_drops_its_qualifier() {
    let java = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            (
                "src/U.java",
                "class U { String s = \"é\"; p.A a; Object b = \"Café\"+new p.A(); }\n",
            ),
        ],
        &[(0, Some(""), None)],
    );
    assert_eq!(
        java[1],
        "class U { String s = \"é\"; A a; Object b = \"Café\"+new A(); }\n"
    );
    // `€` is three bytes, so the qualifier's length back from `A` falls
    // inside it.
    let after_euro = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            (
                "src/q/U.java",
                "package q;\n\nimport p.A;\n\nclass U {\n//€\nA a; }\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        after_euro[1],
        "package q;\n\nimport r.A;\n\nclass U {\n//€\nA a; }\n"
    );
}

/// REQ-9866: a type moved into the package of a file that imported it
/// needs no import there, so the import goes.
#[test]
fn an_import_of_a_type_moved_into_the_users_package_goes() {
    let java = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            (
                "src/q/U.java",
                "package q;\n\nimport p.A;\n\nclass U { A a; }\n",
            ),
        ],
        &[(0, Some("q"), None)],
    );
    assert_eq!(java[1], "package q;\n\nclass U { A a; }\n");
}

/// REQ-9866: a static, on-demand or aliased import of a moved type in
/// the block a plain import's move rewrites follows the type in place.
#[test]
fn a_non_plain_import_in_a_rewritten_block_follows_the_type() {
    let java = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            ("src/q/B.java", "package q;\n\npublic class B {}\n"),
            (
                "src/u/U.java",
                "package u;\n\nimport p.A;\nimport p.A.*;\nimport static p.A.f;\nimport q.B;\n\nclass U { A a; B b; }\n",
            ),
        ],
        &[(0, Some("z"), None)],
    );
    assert_eq!(
        java[2],
        "package u;\n\nimport q.B;\nimport z.A;\nimport z.A.*;\n\nimport static z.A.f;\n\nclass U { A a; B b; }\n"
    );
    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            ("src/q/B.kt", "package q\n\nclass B\n"),
            (
                "src/u/U.kt",
                "package u\n\nimport p.A\nimport p.A as Ay\nimport q.B\n\nclass U(val a: A, val y: Ay, val b: B)\n",
            ),
        ],
        &[(0, Some("z"), None)],
    );
    assert_eq!(
        kotlin[2],
        "package u\n\nimport q.B\nimport z.A\nimport z.A as Ay\n\nclass U(val a: A, val y: Ay, val b: B)\n"
    );
}

/// REQ-9866: an annotated package declaration keeps its annotation and
/// its keyword; only the name changes.
#[test]
fn an_annotated_package_declaration_keeps_its_annotation() {
    let java = moved_texts(
        Language::Java,
        &[("src/p/package-info.java", "@Deprecated\npackage p;\n")],
        &[(0, Some("z.w"), None)],
    );
    assert_eq!(java, ["@Deprecated\npackage z.w;\n"]);
}

/// REQ-9866: a package declaration added to a default-package file goes
/// after its header comment and, in Kotlin, its `@file:` annotations.
#[test]
fn an_added_package_declaration_follows_the_file_header() {
    let java = moved_texts(
        Language::Java,
        &[("src/A.java", "/* Licensed. */\n\nclass A {}\n")],
        &[(0, Some("x"), None)],
    );
    assert_eq!(java, ["/* Licensed. */\n\npackage x;\n\nclass A {}\n"]);
    let kotlin = moved_texts(
        Language::Kotlin,
        &[(
            "src/Util.kt",
            "// Licensed.\n\n@file:JvmName(\"Utils\")\n\nfun f() = 1\n",
        )],
        &[(0, Some("x"), None)],
    );
    assert_eq!(
        kotlin,
        ["// Licensed.\n\n@file:JvmName(\"Utils\")\n\npackage x\n\nfun f() = 1\n"]
    );
    let documented = moved_texts(
        Language::Java,
        &[("src/A.java", "/** A type. */\nclass A {}\n")],
        &[(0, Some("x"), None)],
    );
    assert_eq!(documented, ["package x;\n\n/** A type. */\nclass A {}\n"]);
}

/// REQ-9866: files of one package moved to different packages import
/// each other's types, in Java and Kotlin.
#[test]
fn files_moved_apart_import_each_other() {
    let java = moved_texts(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A { B b; }\n"),
            ("src/p/B.java", "package p;\n\npublic class B { A a; }\n"),
        ],
        &[(0, Some("q"), None), (1, Some("r"), None)],
    );
    assert_eq!(
        java,
        [
            "package q;\n\nimport r.B;\n\npublic class A { B b; }\n",
            "package r;\n\nimport q.A;\n\npublic class B { A a; }\n",
        ]
    );
    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A(val b: B?)\n"),
            ("src/p/B.kt", "package p\n\nclass B(val a: A?)\n"),
        ],
        &[(0, Some("q"), None), (1, Some("r"), None)],
    );
    assert_eq!(
        kotlin,
        [
            "package q\n\nimport r.B\n\nclass A(val b: B?)\n",
            "package r\n\nimport q.A\n\nclass B(val a: A?)\n",
        ]
    );
}

/// ADR-0439: a Kotlin file's facade class follows the file's new name
/// and package in the Java that names it, unless `@file:JvmName` pins it.
#[test]
fn a_kotlin_file_facade_follows_its_file() {
    let user = "package p;\n\nclass U { int f() { return UtilKt.helper(); } }\n";
    let other =
        "package q;\n\nimport p.UtilKt;\n\nclass V { int f() { return UtilKt.helper(); } }\n";
    let files = [
        ("src/p/Util.kt", "package p\n\nfun helper() = 1\n"),
        ("src/p/U.java", user),
        ("src/q/V.java", other),
    ];
    let renamed = moved_texts(Language::Kotlin, &files, &[(0, None, Some("Tools"))]);
    assert_eq!(
        renamed[1..],
        [
            "package p;\n\nclass U { int f() { return ToolsKt.helper(); } }\n",
            "package q;\n\nimport p.ToolsKt;\n\nclass V { int f() { return ToolsKt.helper(); } }\n",
        ]
    );
    let moved = moved_texts(Language::Kotlin, &files, &[(0, Some("r"), None)]);
    assert_eq!(
        moved[1..],
        [
            "package p;\n\nimport r.UtilKt;\n\nclass U { int f() { return UtilKt.helper(); } }\n",
            "package q;\n\nimport r.UtilKt;\n\nclass V { int f() { return UtilKt.helper(); } }\n",
        ]
    );
    let pinned = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/Util.kt",
                "@file:JvmName(\"UtilKt\")\npackage p\n\nfun helper() = 1\n",
            ),
            ("src/p/U.java", user),
        ],
        &[(0, None, Some("Tools"))],
    );
    assert_eq!(pinned[1], user);
}

/// REQ-9865: a file renamed in its directory renames the type it's
/// named after and its references, and moves no file, in Java and
/// Kotlin.
#[test]
fn a_renamed_file_renames_its_type() {
    let cases = [
        (
            Language::Java,
            "src/p/A.java",
            "package p;\n\npublic class A {}\n",
            "src/p/U.java",
            "package p;\n\nclass U { A a; }\n",
            "package p;\n\npublic class Bee {}\n",
            "package p;\n\nclass U { Bee a; }\n",
        ),
        (
            Language::Kotlin,
            "src/p/A.kt",
            "package p\n\nclass A\n",
            "src/p/U.kt",
            "package p\n\nclass U(val a: A)\n",
            "package p\n\nclass Bee\n",
            "package p\n\nclass U(val a: Bee)\n",
        ),
    ];
    for (lang, a_path, a_text, u_path, u_text, a_after, u_after) in cases {
        let mut db = TestDb::new();
        let a = db.add_file_at(a_path, a_text, lang).0;
        let u = db.add_file_at(u_path, u_text, lang).0;
        db.seal_workspace();
        let moved = moved_files(
            db.db(),
            &[FileMove {
                file: a,
                package: None,
                stem: Some("Bee".into()),
            }],
            &|_| ImportLayout::default(),
        )
        .unwrap();
        assert_eq!(
            applied(&db, &moved, &[a, u]),
            [a_after, u_after],
            "{lang:?}"
        );
        assert!(moved.moves.is_empty(), "{lang:?}");
    }
}

/// The block of `text` organized under `layout`, `None` when it is.
fn organized(language: Language, text: &str, layout: ImportLayout) -> Option<String> {
    let mut db = TestDb::new();
    let file = db.add_file_at("src/u/U", text, language).0;
    db.seal_workspace();
    let block = vlie_ide_edit::imports::ImportBlock::of(db.db(), file);
    let (range, new_text) = block.organize(text, &[], layout)?;
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &new_text);
    Some(out)
}

/// REQ-3313: a block organized under the file's layout stays organized when
/// the type its imports name moves, and a static, on-demand or aliased
/// import takes its place in the order of its new path.
#[test]
fn a_moved_types_imports_keep_the_block_organized_under_each_layout() {
    let statics_first = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
    let java = moved_texts_in(
        statics_first,
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            ("src/q/B.java", "package q;\n\npublic class B {}\n"),
            (
                "src/u/U.java",
                "package u;\n\nimport static p.A.f;\n\nimport p.A;\nimport p.A.*;\nimport q.B;\n\nclass U { A a; B b; }\n",
            ),
        ],
        &[(0, Some("z"), None)],
    );
    assert_eq!(
        java[2],
        "package u;\n\nimport static z.A.f;\n\nimport q.B;\nimport z.A;\nimport z.A.*;\n\nclass U { A a; B b; }\n"
    );
    assert_eq!(organized(Language::Java, &java[2], statics_first), None);

    let aliases_last = ImportLayout::new(StaticImports::Last, AliasImports::Last);
    let kotlin = moved_texts_in(
        aliases_last,
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            ("src/q/B.kt", "package q\n\nclass B\n"),
            (
                "src/u/U.kt",
                "package u\n\nimport p.A\nimport q.B\n\nimport p.A as Ay\n\nclass U(val a: A, val y: Ay, val b: B)\n",
            ),
        ],
        &[(0, Some("z"), None)],
    );
    assert_eq!(
        kotlin[2],
        "package u\n\nimport q.B\nimport z.A\n\nimport z.A as Ay\n\nclass U(val a: A, val y: Ay, val b: B)\n"
    );
    assert_eq!(organized(Language::Kotlin, &kotlin[2], aliases_last), None);
}

/// REQ-3313: a block with a comment between its imports is edited in place,
/// and the comment stays where it is, whatever the layout.
#[test]
fn a_comment_between_imports_survives_a_move() {
    let statics_first = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
    let java = moved_texts_in(
        statics_first,
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            (
                "src/u/U.java",
                "package u;\n\nimport static s.S.s;\n// keeps A for the plugin\nimport p.A;\n\nclass U { A a; }\n",
            ),
        ],
        &[(0, Some("z"), None)],
    );
    assert!(
        java[1].contains("// keeps A for the plugin\n"),
        "{}",
        java[1]
    );
    assert!(java[1].contains("import z.A;"), "{}", java[1]);
    assert!(!java[1].contains("import p.A;"), "{}", java[1]);
}

/// REQ-9866: package insertion and new imports share one ordered edit.
#[test]
fn default_package_move_keeps_dependencies_with_and_without_existing_imports() {
    let lang = Language::Kotlin;
    for (header, imports, existing) in [
        ("", "", ""),
        ("", "import z.Marker\n\n", "\nimport z.Marker"),
        ("// Header\n\n", "", ""),
        ("// Header\n\n", "import z.Marker\n\n", "\nimport z.Marker"),
    ] {
        let body = "fun make(item: Item) = helper() + offset\n";
        let input = format!("{header}{imports}{body}");
        let result = moved_texts(
            lang,
            &[
                ("src/A.kt", &input),
                ("src/B.kt", "class Item\nfun helper() = 1\nval offset = 2\n"),
                ("src/z/Marker.kt", "package z\nclass Marker\n"),
            ],
            &[(0, Some("r"), None)],
        );
        assert_eq!(
            result[0],
            format!(
                "{header}package r\n\nimport Item\nimport helper\nimport offset{existing}\n\n{body}"
            )
        );
    }
}

/// REQ-9866: even a short template's name keeps its original binding.
#[test]
fn kotlin_short_templates_follow_file_moves() {
    let result = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/A.kt",
                "package p\n\nval size = 1\nval a = \"$offset\"\n",
            ),
            (
                "src/p/B.kt",
                "package p\n\nval offset = 2\nval b = \"$size\"\n",
            ),
            (
                "src/q/C.kt",
                "package q\n\nimport p.*\n\nval c = \"$size\"\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        result,
        [
            "package r\n\nimport p.offset\n\nval size = 1\nval a = \"$offset\"\n",
            "package p\n\nimport r.size\n\nval offset = 2\nval b = \"$size\"\n",
            "package q\n\nimport p.*\nimport r.size\n\nval c = \"$size\"\n",
        ]
    );
}

/// REQ-9866: a qualified callable follows its package across trivia and quoting.
#[test]
fn kotlin_qualified_callable_matches_package_tokens() {
    let result = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/in/A.kt",
                "package `in`\n\nfun make() = 1\nvar size = 2\n",
            ),
            (
                "src/q/B.kt",
                "package q\n\nfun use() {\n    `in`\n        .size = `in` /* qualifier */.make()\n}\n",
            ),
            (
                "src/q/C.kt",
                "package q\n\nimport `in`.make\n\nval x = make()\n",
            ),
            ("src/q/D.kt", "package q\n\nimport `in`.*\n\nval x = size\n"),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        result[1],
        "package q\n\nfun use() {\n    r\n        .size = r /* qualifier */.make()\n}\n"
    );
    assert_eq!(result[2], "package q\n\nimport r.make\n\nval x = make()\n");
    assert_eq!(result[3], "package q\n\nimport r.size\n\nval x = size\n");
}

/// REQ-9866: a qualified Kotlin callable moving to the default package becomes an import.
#[test]
fn kotlin_qualified_callable_moved_to_default_package() {
    let result = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nfun make() = 1\nval size = 2\n"),
            ("src/q/B.kt", "package q\n\nval both = p.make() + p.size\n"),
        ],
        &[(0, Some(""), None)],
    );
    assert_eq!(
        result[1],
        "package q\n\nimport make\nimport size\n\nval both = make() + size\n"
    );
}

/// REQ-9866: a receiver spelled like the old package stays a receiver.
#[test]
fn kotlin_extension_uses_keep_their_receiver_and_gain_imports() {
    let result = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/A.kt",
                "package p\n\nfun Receiver.make() = 1\nval Receiver.size: Int get() = 2\n",
            ),
            (
                "src/p/B.kt",
                "package p\n\nclass Receiver\nfun use(p: Receiver) = p.make() + p.size\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        result[1],
        "package p\n\nimport r.make\nimport r.size\n\nclass Receiver\nfun use(p: Receiver) = p.make() + p.size\n"
    );
}

/// REQ-9866: a use by an operator needs the function's import as a call by
/// its name does, and holds no package to rewrite.
#[test]
fn kotlin_operator_uses_gain_imports() {
    let result = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/A.kt",
                "package p\n\noperator fun V.plus(o: V) = o\noperator fun V.get(i: Int) = this\n",
            ),
            (
                "src/p/B.kt",
                "package p\n\nclass V\nfun use(a: V) = (a + a)[1]\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        result[1],
        "package p\n\nimport r.get\nimport r.plus\n\nclass V\nfun use(a: V) = (a + a)[1]\n"
    );
}

/// Java can't name a class of the default package from a named one (JLS 7.5),
/// so a move that would need it is refused, whichever of the two moves.
#[test]
fn a_move_that_hides_a_java_type_in_the_default_package_is_refused() {
    let refused = |files: &[(&str, &str)], package: &str| {
        let layout = ImportLayout::default();
        let moves = [(0, Some(package), None)];
        try_moved_texts_in(layout, Language::Java, files, &moves).unwrap_err()
    };
    for user in [
        "package q;\n\nclass U { p.A a; }\n",
        "package q;\n\nimport p.A;\n\nclass U { A a; }\n",
        "package q;\n\nimport p.*;\n\nclass U { A a; }\n",
    ] {
        let files = [
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            ("src/q/U.java", user),
        ];
        let error = refused(&files, "");
        assert!(
            matches!(error, RenameError::NotRenamable { .. }),
            "{user}: {error}"
        );
    }
    let files = [
        ("src/U.java", "public class U { A a; }\n"),
        ("src/A.java", "public class A {}\n"),
    ];
    assert!(matches!(
        refused(&files, "r"),
        RenameError::NotRenamable { .. }
    ));
}

/// Kotlin imports a class of the default package by its name alone.
#[test]
fn a_qualified_kotlin_type_moved_to_the_default_package_gains_an_import() {
    let texts = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            ("src/q/U.kt", "package q\n\nclass U(val a: p.A)\n"),
        ],
        &[(0, Some(""), None)],
    );
    assert_eq!(texts[1], "package q\n\nimport A\n\nclass U(val a: A)\n");
}

/// Neither javac nor kotlinc accepts a wildcard import of a package with
/// nothing in it.
#[test]
fn a_wildcard_import_of_an_emptied_package_goes() {
    let java = |other: (&str, &str)| {
        moved_texts(
            Language::Java,
            &[
                ("src/p/A.java", "package p;\n\npublic class A {}\n"),
                (
                    "src/q/U.java",
                    "package q;\n\nimport p.*;\n\nclass U { A a; }\n",
                ),
                other,
            ],
            &[(0, Some("r"), None)],
        )
        .swap_remove(1)
    };
    let emptied = "package q;\n\nimport r.A;\n\nclass U { A a; }\n";
    let kept = "package q;\n\nimport p.*;\nimport r.A;\n\nclass U { A a; }\n";
    assert_eq!(java(("src/s/B.java", "package s;\n")), emptied);
    assert_eq!(java(("src/p/B.java", "package p;\nclass B {}\n")), kept);
    assert_eq!(java(("src/p/x/B.java", "package p.x;\nclass B {}\n")), kept);
    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            (
                "src/q/U.kt",
                "package q\n\nimport p.*\n\nclass U(val a: A)\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(kotlin[1], "package q\n\nimport r.A\n\nclass U(val a: A)\n");
}

/// REQ-9866: a type alias follows its file as a class does, and a moved file
/// imports the alias it leaves behind.
#[test]
fn a_kotlin_type_alias_follows_its_file() {
    let moved = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\ntypealias Id = Int\n"),
            ("src/p/B.kt", "package p\n\nval x: Id = 1\n"),
            (
                "src/q/C.kt",
                "package q\n\nimport p.*\n\nval x: Id = 1\nval y: p.Id = 1\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(moved[1], "package p\n\nimport r.Id\n\nval x: Id = 1\n");
    assert_eq!(
        moved[2],
        "package q\n\nimport p.*\nimport r.Id\n\nval x: Id = 1\nval y: r.Id = 1\n"
    );
    let left = moved_texts(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A(val x: Id)\n"),
            ("src/p/B.kt", "package p\n\ntypealias Id = Int\n"),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(left[0], "package r\n\nimport p.Id\n\nclass A(val x: Id)\n");
}

/// Two files of one request can't bring one class name into one package.
#[test]
fn moves_that_declare_one_class_twice_are_refused() {
    let result = try_moved_texts_in(
        ImportLayout::default(),
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            ("src/q/A.java", "package q;\n\npublic class A {}\n"),
        ],
        &[(0, Some("r"), None), (1, Some("r"), None)],
    );
    assert_eq!(
        result,
        Err(RenameError::Conflict {
            conflicting_with: "r.A".into()
        })
    );
}
