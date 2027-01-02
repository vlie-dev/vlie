// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `file_moves/packages.rs` and `file_moves/uses.rs`.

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
fn static_and_wildcard_member_imports_moving_into_own_package_are_repathed_not_removed() {
    let out = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {\n    public static final int F = 1;\n    public static class Nested {}\n}\n",
            ),
            (
                "src/q/UserStatic.java",
                Language::Java,
                "package q;\n\nimport static p.A.F;\n\nclass UserStatic { int x = F; }\n",
            ),
            (
                "src/q/UserStar.java",
                Language::Java,
                "package q;\n\nimport p.A.*;\n\nclass UserStar { Nested n; }\n",
            ),
            (
                "src/q/UserPlain.java",
                Language::Java,
                "package q;\n\nimport p.A;\n\nclass UserPlain { A a; }\n",
            ),
        ],
        &[(0, Some("q"), None)],
    )
    .unwrap();

    assert_eq!(
        out[1],
        "package q;\n\nimport static q.A.F;\n\nclass UserStatic { int x = F; }\n"
    );
    assert_eq!(
        out[2],
        "package q;\n\nimport q.A.*;\n\nclass UserStar { Nested n; }\n"
    );
    // Plain type import moving into the file's own package IS removed.
    assert_eq!(out[3], "package q;\n\nclass UserPlain { A a; }\n");
}

#[test]
fn kotlin_aliased_import_moving_into_own_package_is_repathed_not_removed() {
    let out = run_moves(
        &[
            ("src/p/A.kt", Language::Kotlin, "package p\n\nclass A\n"),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport p.A as Alias\n\nfun f(x: Alias): Alias = x\n",
            ),
            (
                "src/q/Plain.kt",
                Language::Kotlin,
                "package q\n\nimport p.A\n\nfun g(x: A): A = x\n",
            ),
        ],
        &[(0, Some("q"), None)],
    )
    .unwrap();

    assert_eq!(
        out[1],
        "package q\n\nimport q.A as Alias\n\nfun f(x: Alias): Alias = x\n"
    );
    assert_eq!(out[2], "package q\n\nfun g(x: A): A = x\n");
}

#[test]
fn wildcard_import_of_package_kept_alive_by_subpackage_is_preserved() {
    let out = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {}\n",
            ),
            (
                "src/p/sub/B.java",
                Language::Java,
                "package p.sub;\n\npublic class B {}\n",
            ),
            (
                "src/q/User.java",
                Language::Java,
                "package q;\n\nimport p.*;\n\nclass User { A a; }\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    // `p` is still non-empty because `p.sub` exists, so `import p.*;` stays while `import r.A;` is added.
    assert!(out[2].contains("import p.*;"));
    assert!(out[2].contains("import r.A;"));
}

#[test]
fn package_qualifier_is_rejected_after_dot_or_safe_dot_selection() {
    let out = run_moves(
        &[
            (
                "src/p/A.kt",
                Language::Kotlin,
                "package p\n\nclass A\n",
            ),
            (
                "src/q/Holder.kt",
                Language::Kotlin,
                "package q\n\nclass Inner { val A: Int = 1 }\nclass Outer { val p: Inner = Inner() }\nfun f(x: Outer, y: Outer?): Int = x.p.A + (y?.p?.A ?: 0)\nfun g(): p.A = p.A()\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    // `x.p.A` and `y?.p?.A` are member selections, not package qualifiers.
    assert!(out[1].contains("x.p.A + (y?.p?.A ?: 0)"));
    // Actual package qualifier `p.A` updates to `r.A`.
    assert!(out[1].contains("fun g(): r.A = r.A()"));
}

#[test]
fn kotlin_callable_whose_prefix_resolves_to_local_or_field_is_not_rewritten_as_package() {
    let out = run_moves(
        &[
            (
                "src/p/Ops.kt",
                Language::Kotlin,
                "package p\n\nfun make(): Int = 1\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nclass Box { fun make(): Int = 2 }\nfun localPrefix(): Int {\n    val p = Box()\n    return p.make()\n}\nfun pkgPrefix(): Int = p.make()\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    // `val p = Box(); return p.make()` resolves `p` to local, so it stays `p.make()`.
    assert!(out[1].contains("val p = Box()\n    return p.make()"));
    // `pkgPrefix()` uses package `p`, so it rewrites to `r.make()`.
    assert!(out[1].contains("fun pkgPrefix(): Int = r.make()"));
}

#[test]
fn overloaded_kotlin_top_level_functions_and_typealias_follow_package_move() {
    let out = run_moves(
        &[
            (
                "src/p/Api.kt",
                Language::Kotlin,
                "package p\n\ntypealias Label = String\nfun parse(s: Label): Int = s.length\nfun parse(n: Int): Int = n\n",
            ),
            (
                "src/p/Peer.kt",
                Language::Kotlin,
                "package p\n\nfun use(x: Label): Int = parse(x) + parse(1)\n",
            ),
            (
                "src/q/Client.kt",
                Language::Kotlin,
                "package q\n\nimport p.Label\nimport p.parse\n\nfun call(x: Label): Int = parse(x) + parse(2)\n",
            ),
            (
                "src/q/Qualified.kt",
                Language::Kotlin,
                "package q\n\nfun callQ(x: p.Label): Int = p.parse(x) + p.parse(3)\n",
            ),
        ],
        &[(0, Some("r"), None)],
    )
    .unwrap();

    assert!(out[0].starts_with("package r\n"));
    assert!(out[1].contains("import r.Label"));
    assert!(out[1].contains("import r.parse"));
    assert!(out[2].contains("import r.Label"));
    assert!(out[2].contains("import r.parse"));
    assert!(!out[2].contains("import p."));
    assert!(out[3].contains("fun callQ(x: r.Label): Int = r.parse(x) + r.parse(3)"));
}

#[test]
fn moving_file_to_default_package_removes_package_directive_in_java_and_kotlin() {
    let out_java = run_moves(
        &[(
            "src/p/Solo.java",
            Language::Java,
            "package p;\n\npublic class Solo {}\n",
        )],
        &[(0, Some(""), None)],
    )
    .unwrap();
    assert!(!out_java[0].contains("package p;"));
    assert!(out_java[0].contains("public class Solo {}"));

    let out_kt = run_moves(
        &[
            (
                "src/p/Solo.kt",
                Language::Kotlin,
                "package p\n\nclass Solo\nfun ping(): Int = 1\n",
            ),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nfun f(): Int {\n    val s: p.Solo = p.Solo()\n    return p.ping()\n}\n",
            ),
        ],
        &[(0, Some(""), None)],
    )
    .unwrap();
    assert!(!out_kt[0].contains("package p"));
    assert!(out_kt[0].contains("class Solo"));
    // Kotlin drops package qualifiers when moving to default package and adds imports.
    assert!(out_kt[1].contains("import Solo"));
    assert!(out_kt[1].contains("import ping"));
    assert!(out_kt[1].contains("val s: Solo = Solo()"));
    assert!(out_kt[1].contains("return ping()"));
}

#[test]
fn moving_java_file_to_default_package_refuses_when_other_package_imports_it() {
    let err = run_moves(
        &[
            (
                "src/p/Solo.java",
                Language::Java,
                "package p;\n\npublic class Solo {}\n",
            ),
            (
                "src/q/User.java",
                Language::Java,
                "package q;\n\nimport p.Solo;\n\nclass User { Solo s; }\n",
            ),
        ],
        &[(0, Some(""), None)],
    )
    .unwrap_err();
    assert_eq!(
        err,
        RenameError::NotRenamable {
            reason: "a class of the default package that Java code in another package would use",
        }
    );
}

#[test]
fn moving_default_package_file_into_named_package_inserts_package_with_crlf_and_imports() {
    let out = run_moves(
        &[
            (
                "src/A.java",
                Language::Java,
                "// header\r\npublic class A { B b; }\r\n",
            ),
            ("src/B.java", Language::Java, "public class B {}\r\n"),
        ],
        &[(0, Some("p"), None)],
    );
    // `A` uses `B` from the default package, so moving `A` into `p` is refused in Java.
    assert_eq!(
        out.unwrap_err(),
        RenameError::NotRenamable {
            reason: "a class of the default package that Java code in another package would use",
        }
    );

    // Without a default-package dependency, `A` moves cleanly and keeps CRLF endings.
    let ok = run_moves(
        &[(
            "src/A.java",
            Language::Java,
            "// header\r\npublic class A {}\r\n",
        )],
        &[(0, Some("p"), None)],
    )
    .unwrap();
    assert_eq!(
        ok[0],
        "package p;\r\n\r\n// header\r\npublic class A {}\r\n"
    );
}

#[test]
fn moving_file_into_same_package_as_itself_produces_no_package_edits() {
    let out = run_moves(
        &[(
            "src/p/A.java",
            Language::Java,
            "package p;\n\npublic class A {}\n",
        )],
        &[(0, Some("p"), None)],
    )
    .unwrap();
    assert_eq!(out[0], "package p;\n\npublic class A {}\n");
}

#[test]
fn moving_file_into_package_with_existing_class_of_same_name_reports_conflict() {
    let err = run_moves(
        &[
            (
                "src/p/A.java",
                Language::Java,
                "package p;\n\npublic class A {}\n",
            ),
            (
                "src/q/A.java",
                Language::Java,
                "package q;\n\npublic class A {}\n",
            ),
        ],
        &[(0, Some("q"), None)],
    )
    .unwrap_err();
    assert_eq!(
        err,
        RenameError::Conflict {
            conflicting_with: SmolStr::from("q.A"),
        }
    );
}

#[test]
fn moving_kotlin_file_with_keyword_package_escapes_backticks_in_package_and_imports() {
    let out = run_moves(
        &[
            ("src/p/A.kt", Language::Kotlin, "package p\n\nclass A\n"),
            (
                "src/q/User.kt",
                Language::Kotlin,
                "package q\n\nimport p.A\n\nfun make(): A = A()\n",
            ),
        ],
        &[(0, Some("in.when"), None)],
    )
    .unwrap();
    assert!(out[0].starts_with("package `in`.`when`\n"));
    assert!(out[1].contains("import `in`.`when`.A"));
}
