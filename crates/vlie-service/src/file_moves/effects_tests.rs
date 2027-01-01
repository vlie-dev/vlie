// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of what a file move does to names outside code and imports, and of
//! the moves whose code couldn't compile.

use super::tests::{moved_texts, try_moved_texts_in};
use super::*;

/// The move of each `(file, package)`, or why it is refused.
fn try_moved(
    lang: Language,
    files: &[(&str, &str)],
    moves: &[(usize, &str)],
) -> Result<Vec<String>, RenameError> {
    let moves: Vec<_> = moves
        .iter()
        .map(|&(file, package)| (file, Some(package), None))
        .collect();
    try_moved_texts_in(ImportLayout::default(), lang, files, &moves)
}

/// A name that a file of the same request frees is free for another.
#[test]
fn two_files_of_one_name_can_swap_their_packages() {
    let java = try_moved(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A { B b; }\n"),
            ("src/q/A.java", "package q;\n\npublic class A {}\n"),
            ("src/p/B.java", "package p;\n\npublic class B { A a; }\n"),
            (
                "src/q/V.java",
                "package q;\n\nimport p.A;\n\npublic class V { A a; q.A b; }\n",
            ),
            (
                "src/s/W.java",
                "package s;\n\nimport p.A;\n\nclass W { A a; q.A b; }\n",
            ),
        ],
        &[(0, "q"), (1, "p")],
    );
    assert_eq!(
        java.unwrap(),
        [
            "package q;\n\nimport p.B;\n\npublic class A { B b; }\n",
            "package p;\n\npublic class A {}\n",
            "package p;\n\nimport q.A;\n\npublic class B { A a; }\n",
            "package q;\n\npublic class V { A a; p.A b; }\n",
            "package s;\n\nimport q.A;\n\nclass W { A a; p.A b; }\n",
        ]
    );
    let kotlin = try_moved(
        Language::Kotlin,
        &[
            ("src/p/A.kt", "package p\n\nclass A\n"),
            ("src/q/A.kt", "package q\n\nclass A\n"),
            (
                "src/s/W.kt",
                "package s\n\nimport p.A\n\nclass W(val a: A, val b: q.A)\n",
            ),
        ],
        &[(0, "q"), (1, "p")],
    );
    assert_eq!(
        kotlin.unwrap()[2],
        "package s\n\nimport q.A\n\nclass W(val a: A, val b: p.A)\n"
    );
    let taken = try_moved(
        Language::Java,
        &[
            ("src/p/A.java", "package p;\n\npublic class A {}\n"),
            ("src/q/A.java", "package q;\n\npublic class A {}\n"),
        ],
        &[(0, "q")],
    );
    assert!(
        matches!(taken, Err(RenameError::Conflict { .. })),
        "{taken:?}"
    );
}

/// The package declaration and the imports a move writes end their lines as
/// the file does, and are apart from each other by one blank line.
#[test]
fn a_move_keeps_the_line_endings_of_a_file_without_a_package() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    for (lang, end) in [(Language::Java, ";"), (Language::Kotlin, "")] {
        let extension = if end.is_empty() { "kt" } else { "java" };
        for header in ["", "// The header.\n\n"] {
            let user = if end.is_empty() {
                "class A(val b: B)\n"
            } else {
                "public class A { B b; }\n"
            };
            let texts = [
                format!("{header}{user}"),
                format!("{header}public class B{{}}\n"),
            ];
            let paths = [format!("src/A.{extension}"), format!("src/B.{extension}")];
            let expected = [
                format!("{header}package p{end}\n\nimport q.B{end}\n\n{user}"),
                format!("{header}package q{end}\n\npublic class B{{}}\n"),
            ];
            let moved = |ending: &dyn Fn(&str) -> String| {
                let texts = [ending(&texts[0]), ending(&texts[1])];
                let files = [
                    (paths[0].as_str(), texts[0].as_str()),
                    (&paths[1], &texts[1]),
                ];
                try_moved(lang, &files, &[(0, "p"), (1, "q")]).unwrap()
            };
            assert_eq!(moved(&str::to_owned), expected);
            assert_eq!(moved(&crlf), expected.map(|text| crlf(&text)));
        }
    }
}

/// Whether the file `moved` can leave its package `p`, where `left` stays.
fn leaves(moved: &str, left: (&str, &str)) -> bool {
    let files = [("src/p/A.java", moved), left];
    match try_moved(Language::Kotlin, &files, &[(0, "r")]) {
        Ok(_) => true,
        Err(RenameError::NotRenamable { .. }) => false,
        Err(error) => panic!("{moved} {left:?}: {error}"),
    }
}

/// Java's package access ends at the package (JLS 6.6.1), so a move that
/// puts a package-private declaration and its user in different packages is
/// refused, whichever of the two moves.
#[test]
fn a_move_that_ends_package_access_is_refused() {
    let java = "src/p/U.java";
    for (moved, path, left) in [
        ("class A {}", java, "class U { A a; }"),
        (
            "public class A { void f() {} }",
            java,
            "class U { void g(A a) { a.f(); } }",
        ),
        (
            "public class A { static int f; }",
            java,
            "class U { int g = A.f; }",
        ),
        (
            "public class A { static class In {} }",
            java,
            "class U { A.In a; }",
        ),
        (
            "public class A { A() {} }",
            java,
            "class U { A a = new A(); }",
        ),
        ("public class A { A() {} }", java, "class U extends A {}"),
        (
            "public class A { A() {} }",
            java,
            "class U extends A { U() { int x = 1; } }",
        ),
        (
            "public class A { A(int x) {} }",
            java,
            "class U extends A { U() { super(1); } }",
        ),
        (
            "public abstract class A { abstract void f(); }",
            java,
            "class U extends A { void f() {} }",
        ),
        (
            "public abstract class A { abstract void f(); }",
            java,
            "class U { Object o = new A() { void f() {} }; }",
        ),
        (
            "public abstract class A { abstract void f(); }",
            java,
            "class U { void g() { class L extends A { void f() {} } } }",
        ),
        (
            "public abstract class A { abstract void f(); }",
            java,
            "enum U { X { Object o = new A() { void f() {} }; } }",
        ),
        ("public class A { U u; }", java, "class U {}"),
        (
            "public class A { int g(U u) { return u.f(); } }",
            java,
            "public class U { int f() { return 1; } }",
        ),
        ("class A {}", "src/p/U.kt", "class U(val a: A)"),
        (
            "public class A { void f() {} }",
            "src/p/U.kt",
            "fun g(a: A) = a.f()",
        ),
    ] {
        let end = if path.ends_with(".kt") { "" } else { ";" };
        let moved = format!("package p;\n{moved}\n");
        let left = format!("package p{end}\n{left}\n");
        assert!(!leaves(&moved, (path, &left)), "{moved} {left}");
    }
}

/// A declaration no code of the other package uses can go, and so can one
/// that goes with its users.
#[test]
fn a_move_that_keeps_package_access_is_made() {
    for (moved, left) in [
        ("class A { void f() {} }", "public class U {}"),
        ("public class A { void f() {} }", "class U { A a; }"),
        (
            "public class A { A() {} public A(int x) {} }",
            "class U extends A { U() { super(1); } A a = new A(2); }",
        ),
        (
            "public class A { void f() {} public void g() {} }",
            "class U { Object o = new A() { public void g() {} void h() {} }; }",
        ),
    ] {
        let moved = format!("package p;\n{moved}\n");
        let left = format!("package p;\n{left}\n");
        assert!(leaves(&moved, ("src/p/U.java", &left)), "{moved} {left}");
    }
    let together = try_moved(
        Language::Java,
        &[
            (
                "src/p/A.java",
                "package p;\nclass A { A() {} void f() {} }\n",
            ),
            (
                "src/p/U.java",
                "package p;\nclass U { void g() { new A().f(); new A() { void f() {} }; } }\n",
            ),
        ],
        &[(0, "r"), (1, "r")],
    );
    assert_eq!(
        together.unwrap()[1],
        "package r;\nclass U { void g() { new A().f(); new A() { void f() {} }; } }\n"
    );
}

/// Outside the package only a subclass reaches a protected member, and only
/// on itself (JLS 6.6.2).
#[test]
fn a_move_keeps_protected_access_to_subclasses_only() {
    let member = "public class A { protected void f() {} protected static void s() {} }";
    let constructor = "public class A { protected A() {} }";
    for (moved, left, reached) in [
        (member, "class U { void g(A a) { a.f(); } }", false),
        (member, "class U { void g() { A.s(); } }", false),
        (
            member,
            "class U extends A { void g(A a) { a.f(); } }",
            false,
        ),
        (
            member,
            "class U extends A { void g(U u) { f(); this.f(); super.f(); u.f(); A.s(); } }",
            true,
        ),
        (constructor, "class U { A a = new A(); }", false),
        (constructor, "class U extends A { A a = new A(); }", false),
        (constructor, "class U extends A { U() { super(); } }", true),
        (constructor, "class U extends A {}", true),
        (constructor, "class U { A a = new A() {}; }", true),
    ] {
        let moved = format!("package p;\n{moved}\n");
        let left = format!("package p;\n{left}\n");
        assert_eq!(
            leaves(&moved, ("src/p/U.java", &left)),
            reached,
            "{moved} {left}"
        );
    }
}

const A: (&str, &str) = ("src/p/A.java", "package p;\n\npublic class A {}\n");
const B: (&str, &str) = ("src/p/B.java", "package p;\n\npublic class B {}\n");

/// The module declaration with `directives` after `moves` of [`A`], [`B`]
/// and `src/r/C.java`.
fn moved_module(directives: &str, moves: &[(usize, &str)]) -> Result<String, RenameError> {
    let module = format!("module m {{\n    {directives}\n}}\n");
    let files = [
        A,
        B,
        ("src/r/C.java", "package r;\n\npublic class C {}\n"),
        ("src/module-info.java", module.as_str()),
    ];
    let mut texts = try_moved(Language::Java, &files, moves)?;
    let text = texts.swap_remove(3);
    let inner = text
        .strip_prefix("module m {\n    ")
        .and_then(|text| text.strip_suffix("\n}\n"));
    Ok(inner.unwrap_or(&text).to_owned())
}

/// A module names its services and their providers by class (JLS 7.7.3,
/// 7.7.4), and exports and opens packages that declare something (7.7.2).
#[test]
fn module_directives_follow_the_moved_files() {
    let both = [(0, "s"), (1, "s")];
    for (before, moves, after) in [
        (
            "uses p.A;\n    provides p.A with p.B, p.A;",
            &[(0, "s")][..],
            "uses s.A;\n    provides s.A with p.B, s.A;",
        ),
        (
            "exports p;\n    opens p to x, y;",
            &both,
            "exports s;\n    opens s to x, y;",
        ),
        // `B` stays in the package.
        (
            "exports p;\n    opens p;",
            &[(0, "s")],
            "exports p;\n    opens p;",
        ),
        // Each package that gets a class of the exported one is exported.
        (
            "exports p to x;",
            &[(0, "s"), (1, "t")],
            "exports s to x;\n    exports t to x;",
        ),
        // The new package is exported as it is.
        (
            "exports p;\n    exports r;",
            &[(0, "r"), (1, "r")],
            "exports r;",
        ),
        (
            "exports r to x, y;\n    exports p to x;\n    uses p.A;",
            &[(0, "r"), (1, "r")],
            "exports r to x, y;\n    uses r.A;",
        ),
    ] {
        assert_eq!(
            moved_module(before, moves).as_deref(),
            Ok(after),
            "{before}"
        );
    }
}

/// A named module has no class in the default package (JLS 7.4.2), and one
/// package is exported once, to modules that are written there.
#[test]
fn a_move_that_a_module_declaration_forbids_is_refused() {
    for (directives, moves) in [
        ("requires java.base;", &[(0, "")][..]),
        ("exports p;\n    exports r to x;", &[(0, "r"), (1, "r")]),
        (
            "exports p to y;\n    exports r to x;",
            &[(0, "r"), (1, "r")],
        ),
    ] {
        let moved = moved_module(directives, moves);
        assert!(
            matches!(moved, Err(RenameError::NotRenamable { .. })),
            "{directives}: {moved:?}"
        );
    }
}

/// A module names a class that moves under a new name by both.
#[test]
fn a_module_directive_follows_a_renamed_and_moved_class() {
    let texts = moved_texts(
        Language::Java,
        &[
            A,
            ("src/module-info.java", "module m {\n    uses p.A;\n}\n"),
        ],
        &[(0, Some("r"), Some("Bee"))],
    );
    assert_eq!(texts[1], "module m {\n    uses r.Bee;\n}\n");
}

/// A Javadoc or KDoc link keeps its class: one with the package follows it,
/// and one by the simple name gains the package unless an import or the
/// package gives it the name.
#[test]
fn documentation_links_follow_the_moved_class() {
    let link = |package: &str, links: &str, class: &str| {
        format!("package {package};\n\n/** {links} */\n{class}\n")
    };
    let files = [
        (
            "src/p/A.java",
            link(
                "p",
                "{@link B} {@link p.B} {@link #f} {@link A}",
                "public class A { public void f() {} }",
            ),
        ),
        ("src/p/B.java", B.1.to_owned()),
        (
            "src/p/U.java",
            link(
                "p",
                "{@link A} {@link A#f() f} {@link p.A#f()} {@link B}",
                "class U {}",
            ),
        ),
        ("src/p/W.java", link("p", "{@link A}", "class W { A a; }")),
        (
            "src/q/V.java",
            "package q;\n\nimport p.A;\n\n/** {@link A} {@link p.A} */\nclass V {}\n".to_owned(),
        ),
        ("src/r/X.java", link("r", "{@link p.A}", "class X {}")),
    ];
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let java = moved_texts(Language::Java, &files, &[(0, Some("r"), None)]);
    assert_eq!(
        java[0],
        link(
            "r",
            "{@link p.B} {@link p.B} {@link #f} {@link A}",
            "public class A { public void f() {} }",
        )
    );
    assert_eq!(
        java[2],
        link(
            "p",
            "{@link r.A} {@link r.A#f() f} {@link r.A#f()} {@link B}",
            "class U {}",
        )
    );
    assert_eq!(
        java[3],
        "package p;\n\nimport r.A;\n\n/** {@link A} */\nclass W { A a; }\n"
    );
    assert_eq!(
        java[4],
        "package q;\n\nimport r.A;\n\n/** {@link A} {@link r.A} */\nclass V {}\n"
    );
    assert_eq!(java[5], link("r", "{@link r.A}", "class X {}"));

    let kotlin = moved_texts(
        Language::Kotlin,
        &[
            (
                "src/p/A.kt",
                "package p\n\n/** [B] */\nclass A { fun f() {} }\n",
            ),
            (
                "src/p/B.kt",
                "package p\n\n/** [A], [A.f], [p.A] */\nclass B\n",
            ),
        ],
        &[(0, Some("r"), None)],
    );
    assert_eq!(
        kotlin,
        [
            "package r\n\n/** [p.B] */\nclass A { fun f() {} }\n",
            "package p\n\n/** [r.A], [r.A.f], [r.A] */\nclass B\n",
        ]
    );
}
