// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of what a move brings into reach: the package-private declarations
//! of the package it leads to, and the names that package gains.

use super::tests::try_moved_texts_in;
use super::*;

/// Whether the files of `moves` can go to the packages these name.
fn can_move(files: &[(&str, &str)], moves: &[(usize, &str)]) -> bool {
    let moves: Vec<_> = moves
        .iter()
        .map(|&(file, package)| (file, Some(package), None))
        .collect();
    match try_moved_texts_in(ImportLayout::default(), Language::Kotlin, files, &moves) {
        Ok(_) => true,
        Err(RenameError::NotRenamable { .. }) => false,
        Err(error) => panic!("{files:?}: {error}"),
    }
}

/// Whether `p.A` with the `members` can join `q`, where `user` is.
fn joins(members: &str, path: &str, user: &str) -> bool {
    let class = format!("package p;\npublic class A {{ public A() {{}} {members} }}\n");
    let end = if path.ends_with(".kt") { "" } else { ";" };
    let user = format!("package q{end}\nimport p.A{end}\n{user}\n");
    can_move(&[("src/p/A.java", &class), (path, &user)], &[(0, "q")])
}

const JAVA: &str = "src/q/B.java";
const KOTLIN: &str = "src/q/B.kt";

/// A subclass in another package has a method of its own where the
/// superclass has a package-private one. In one package the two are one
/// method (JLS 8.4.8.1), if the language takes the pair at all.
#[test]
fn a_move_that_forms_an_override_is_refused() {
    for (members, path, user) in [
        (
            "void f() {}",
            JAVA,
            "class B extends A { int f() { return 1; } }",
        ),
        ("void f() {}", JAVA, "class B extends A { void f() {} }"),
        (
            "void f() {}",
            JAVA,
            "class B extends A { private void f() {} }",
        ),
        (
            "void f() {}",
            JAVA,
            "class B extends A { static void f() {} }",
        ),
        (
            "static void f() {}",
            JAVA,
            "class B extends A { void f() {} }",
        ),
        (
            "static void f() {}",
            JAVA,
            "class B extends A { static int f() { return 1; } }",
        ),
        (
            "final void f() {}",
            JAVA,
            "class B extends A { void f() {} }",
        ),
        (
            "final static void f() {}",
            JAVA,
            "class B extends A { static void f() {} }",
        ),
        (
            "void f() {}",
            JAVA,
            "class B extends A { void f() throws Exception {} }",
        ),
        (
            "void f() {}",
            JAVA,
            "class M extends A {} class B extends M { int f() { return 1; } }",
        ),
        (
            "void f() {}",
            JAVA,
            "class U { Object o = new A() { int f() { return 1; } }; }",
        ),
        (
            "void f() {}",
            JAVA,
            "class U { void g() { class L extends A { int f() { return 1; } } } }",
        ),
        ("void f() {}", KOTLIN, "class B : A() { fun f(): Int = 1 }"),
        (
            "void f() {}",
            KOTLIN,
            "class B : A() { private fun f() {} }",
        ),
        (
            "int getX() { return 1; }",
            KOTLIN,
            "class B : A() { val x = 2 }",
        ),
        ("void setX(int a) {}", KOTLIN, "class B : A() { var x = 2 }"),
        (
            "void f(int a) {}",
            KOTLIN,
            "class B : A() { suspend fun f(a: Int) {} }",
        ),
        (
            "static void f() {}",
            JAVA,
            "class B extends A { static void f() throws Exception {} }",
        ),
        (
            "static void f() {}",
            JAVA,
            "class U { void g() { class L extends A { static int f() { return 1; } } } }",
        ),
    ] {
        assert!(!joins(members, path, user), "{members} | {user}");
    }
}

/// Methods that share no signature stay apart in one package too.
#[test]
fn a_move_that_forms_no_override_is_made() {
    for (members, path, user) in [
        (
            "void f(int a) {}",
            JAVA,
            "class B extends A { int f(long a) { return 1; } }",
        ),
        (
            "void f() {}",
            JAVA,
            "class B extends A { int f(long a) { return 1; } }",
        ),
        (
            "private void f() {}",
            JAVA,
            "class B extends A { int f() { return 1; } }",
        ),
        (
            "public void f() {}",
            JAVA,
            "class B extends A { public void f() {} }",
        ),
        (
            "static void f() {}",
            JAVA,
            "class B extends A { static void f() {} }",
        ),
        (
            "void f() {}",
            JAVA,
            "class B { int f() { return 1; } A a; }",
        ),
        (
            "void f(int a) {}",
            KOTLIN,
            "class B : A() { fun f(): Int = 1 }",
        ),
        (
            "static void f() {}",
            KOTLIN,
            "class B : A() { fun f(): Int = 1 }",
        ),
        (
            "private void f() {}",
            KOTLIN,
            "class B : A() { fun f(): Int = 1 }",
        ),
        (
            "int getX() { return 1; }",
            KOTLIN,
            "class B : A() { private val x = 2 }",
        ),
        (
            "int getX() { return 1; }",
            KOTLIN,
            "class B : A() { val y = 2 }",
        ),
        (
            "void f(int a) {}",
            KOTLIN,
            "class B : A() { suspend fun f(a: String) {} }",
        ),
        (
            "static void f(int a) {}",
            KOTLIN,
            "class B : A() { suspend fun f(a: Int) {} }",
        ),
    ] {
        assert!(joins(members, path, user), "{members} | {user}");
    }
}

/// A type variable of the superclass stands for the argument that the
/// subclass gives it, and two methods of one erasure can't meet either.
#[test]
fn a_move_compares_the_parameters_the_subclass_gives() {
    for (method, accepted) in [
        ("void f(String a) {}", false),
        ("static void f(String a) {}", false),
        ("void f(Object a) {}", false),
        ("private void f(Object a) {}", false),
        ("private void f(String a) {}", false),
        ("void f(Integer a) {}", true),
    ] {
        let user = format!("package q;\nclass B extends p.A<String> {{ {method} }}\n");
        let files = [
            (
                "lib/String.java",
                "package java.lang; public final class String {}",
            ),
            (
                "lib/Integer.java",
                "package java.lang; public final class Integer {}",
            ),
            (
                "src/p/A.java",
                "package p;\npublic class A<T> { void f(T a) {} }\n",
            ),
            (JAVA, user.as_str()),
        ];
        assert_eq!(can_move(&files, &[(2, "q")]), accepted, "{method}");
    }
}

/// A static method hides another where it declares no checked exception that
/// the other doesn't (JLS 8.4.8.3).
#[test]
fn a_static_method_that_a_move_hides_allows_its_exceptions() {
    let library = |name: &str, base: &str| {
        (
            format!("lib/{name}.java"),
            format!("package java.lang; public class {name} extends {base} {{}}"),
        )
    };
    let library = [
        (
            "lib/Object.java".to_owned(),
            "package java.lang; public class Object {}".to_owned(),
        ),
        library("Throwable", "Object"),
        library("Error", "Throwable"),
        library("Exception", "Throwable"),
        library("RuntimeException", "Exception"),
        library("IllegalStateException", "RuntimeException"),
        library("InterruptedException", "Exception"),
    ];
    for (hidden, own, accepted) in [
        ("", "throws IllegalStateException", true),
        ("", "throws Error, RuntimeException", true),
        ("", "throws InterruptedException", false),
        ("", "throws RuntimeException, InterruptedException", false),
        ("", "throws Missing", false),
        ("throws Exception", "throws InterruptedException", true),
        ("throws InterruptedException", "throws Exception", false),
        ("throws Exception", "", true),
    ] {
        let class = format!("package p;\npublic class A {{ static void f() {hidden} {{}} }}\n");
        let user = format!("package q;\nclass B extends p.A {{ static void f() {own} {{}} }}\n");
        let mut files: Vec<(&str, &str)> = library
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        files.extend([("src/p/A.java", class.as_str()), (JAVA, user.as_str())]);
        assert_eq!(
            can_move(&files, &[(library.len(), "q")]),
            accepted,
            "{hidden} | {own}"
        );
    }
}

/// The subclass can be the file that moves, and both can.
#[test]
fn classes_from_two_packages_form_an_override_where_they_meet() {
    let files = |method: &str| {
        [
            (
                "src/p/A.java",
                "package p;\npublic class A { void f() {} }\n".to_owned(),
            ),
            (
                "src/r/B.java",
                format!("package r;\nimport p.A;\npublic class B extends A {{ {method} }}\n"),
            ),
        ]
    };
    for (method, meet) in [
        ("int f() { return 1; }", false),
        ("int g() { return 1; }", true),
    ] {
        let files = files(method);
        let files = [(files[0].0, files[0].1.as_str()), (files[1].0, &files[1].1)];
        assert_eq!(can_move(&files, &[(1, "p")]), meet, "{method}");
        assert_eq!(can_move(&files, &[(0, "r")]), meet, "{method}");
        assert_eq!(can_move(&files, &[(0, "q"), (1, "q")]), meet, "{method}");
        assert!(can_move(&files, &[(0, "q"), (1, "s")]), "{method}");
    }
}

/// A more specific method that comes into reach takes the call.
#[test]
fn a_move_that_gives_a_call_another_overload_is_refused() {
    for (members, path, user) in [
        (
            "public void f(long a) {} void f(int a) {}",
            JAVA,
            "class U { void g(A a) { a.f(1); } }",
        ),
        (
            "public void f(long a) {} protected void f(int a) {}",
            JAVA,
            "class U { void g(A a) { a.f(1); } }",
        ),
        (
            "public A(long a) {} A(int a) {}",
            JAVA,
            "class U { A a = new A(1); }",
        ),
        (
            "public void f(long a) {} void f(int a) {}",
            JAVA,
            "class B extends A { void g() { f(1); } }",
        ),
        (
            "public void f(Object a) {} void f(String a) {}",
            KOTLIN,
            "fun g(a: A) = a.f(\"\")",
        ),
    ] {
        assert!(!joins(members, path, user), "{members} | {user}");
    }
    for (members, path, user) in [
        (
            "public void f(long a) {} void f(boolean a) {}",
            JAVA,
            "class U { void g(A a) { a.f(1); } }",
        ),
        (
            "public void f(long a) {} void f(int a, int b) {}",
            JAVA,
            "class U { void g(A a) { a.f(1); } }",
        ),
        (
            "public void f(long a) {} private void f(int a) {}",
            JAVA,
            "class U { void g(A a) { a.f(1); } }",
        ),
        (
            "public void f(long a) {} protected void f(int a) {}",
            JAVA,
            "class B extends A { void g() { f(1L); } }",
        ),
    ] {
        assert!(joins(members, path, user), "{members} | {user}");
    }
}

/// A subclass inherits a package-private member in its own package only, and
/// an inherited member hides one around the class (JLS 6.4.1).
#[test]
fn a_move_that_gives_a_name_an_inherited_member_is_refused() {
    let inner = |body: &str| {
        format!(
            "class U {{ int f; int m() {{ return 1; }} class T {{}} class B extends A {{ {body} }} }}"
        )
    };
    for (members, body) in [
        ("int f;", "int g() { return f; }"),
        ("int m() { return 2; }", "int g() { return m(); }"),
        ("static class T {}", "T t;"),
    ] {
        assert!(!joins(members, JAVA, &inner(body)), "{members}");
        // A name of its own, a selected one and one of another kind stay.
        assert!(joins(
            members,
            JAVA,
            &inner("int g(U u) { return u.f + u.m(); }")
        ));
    }
    assert!(joins(
        "int f;",
        JAVA,
        &inner("int f; int g() { return f; }")
    ));
    assert!(joins("int m;", JAVA, &inner("int g() { return m(); }")));
}

/// A field that a class in a body comes to inherit hides a local around the
/// class that the class captures. Kotlin prefers the local.
#[test]
fn a_move_that_gives_a_captured_local_an_inherited_field_is_refused() {
    let java =
        |parameter: &str, body: &str| format!("class U {{ void g({parameter}) {{ {body} }} }}");
    for (parameter, body, accepted) in [
        (
            "",
            "int f = 1; class L extends A { int h() { return f; } }",
            false,
        ),
        ("", "int f = 1; new A() { int h() { return f; } };", false),
        (
            "int f",
            "class L extends A { int h() { return f; } }",
            false,
        ),
        (
            "",
            "int f = 1; class L extends A { class M { int h() { return f; } } }",
            false,
        ),
        (
            "",
            "int f = 1; class L extends A { int h() { int f = 2; return f; } }",
            true,
        ),
        (
            "",
            "int f = 1; class L extends A { int f; int h() { return f; } }",
            true,
        ),
        ("", "int f = 1; class L extends A {} int h = f;", true),
        ("", "int f = 1; class L { int h() { return f; } }", true),
        (
            "",
            "int e = 1; class L extends A { int h() { return e; } }",
            true,
        ),
    ] {
        let user = java(parameter, body);
        assert_eq!(joins("int f;", JAVA, &user), accepted, "{user}");
    }
    assert!(!joins(
        "int f;",
        JAVA,
        "class U extends A { void g() { int f = 1; class L extends A { int h() { return f; } } } }",
    ));
    assert!(joins(
        "int f = 2;",
        KOTLIN,
        "fun g() { val f = 1\nclass L : A() { fun h() = f } }",
    ));
}

/// A class of the package comes before one of a wildcard import, and two
/// wildcard imports of one name are ambiguous (JLS 6.4.1, 6.5.5.1).
#[test]
fn a_move_that_gives_a_name_another_class_is_refused() {
    let moved = ("src/p/A.java", "package p;\npublic class A {}\n");
    let other = ("src/r/A.java", "package r;\npublic class A {}\n");
    for (path, user, accepted) in [
        (
            "src/q/U.java",
            "package q;\nimport r.*;\nclass U { A a; }\n",
            false,
        ),
        (
            "src/q/U.java",
            "package q;\nimport r.A;\nclass U { A a; }\n",
            true,
        ),
        ("src/q/U.java", "package q;\nclass U { r.A a; }\n", true),
        (
            "src/s/U.java",
            "package s;\nimport q.*;\nimport r.*;\nclass U { A a; V v; }\n",
            false,
        ),
        (
            "src/s/U.java",
            "package s;\nimport r.*;\nclass U { A a; }\n",
            true,
        ),
        (
            "src/q/U.kt",
            "package q\nimport r.*\nclass U(val a: A)\n",
            false,
        ),
        (
            "src/q/U.kt",
            "package q\nimport r.A\nclass U(val a: A)\n",
            true,
        ),
        (
            "src/s/U.kt",
            "package s\nimport q.*\nimport r.*\nclass U(val a: A, val v: V)\n",
            false,
        ),
    ] {
        let files = [
            moved,
            other,
            ("src/q/V.java", "package q;\npublic class V {}\n"),
            (path, user),
        ];
        assert_eq!(can_move(&files, &[(0, "q")]), accepted, "{user}");
    }
    // The file that moves meets the names of its new package.
    for (import, accepted) in [("r.*", false), ("r.A", true)] {
        let user = format!("package s;\nimport {import};\npublic class U {{ A a; }}\n");
        let files = [
            ("src/q/A.java", "package q;\npublic class A {}\n"),
            other,
            ("src/s/U.java", user.as_str()),
        ];
        assert_eq!(can_move(&files, &[(2, "q")]), accepted, "{import}");
    }
}

/// A Kotlin package comes before a wildcard import for functions too.
#[test]
fn a_move_that_gives_a_call_another_function_is_refused() {
    let user = "package q\nimport r.*\nfun g() = f(1)\n";
    for (moved, accepted) in [
        ("fun f(a: Int) = 2", false),
        ("fun f() = 2", true),
        ("val f = 2", true),
    ] {
        let moved = format!("package p\n{moved}\n");
        let files = [
            ("src/p/F.kt", moved.as_str()),
            ("src/r/R.kt", "package r\nfun f(a: Int) = 1\n"),
            ("src/q/U.kt", user),
        ];
        assert_eq!(can_move(&files, &[(0, "q")]), accepted, "{moved}");
    }
}

/// Where each class goes is looked up, however many move, and so is each
/// package a file could keep.
#[test]
fn a_cycle_of_moves_reads_each_move_once() {
    let work = |count: usize| {
        let files: Vec<(String, String)> = (0..count)
            .map(|index| {
                (
                    format!("src/p{index}/A.java"),
                    format!("package p{index};\npublic class A {{}}\n"),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let packages: Vec<String> = (0..count)
            .map(|index| format!("p{}", (index + 1) % count))
            .collect();
        let moves: Vec<_> = packages
            .iter()
            .enumerate()
            .map(|(index, package)| (index, package.as_str()))
            .collect();
        packages::LOOKED_UP.set(0);
        assert!(can_move(&files, &moves));
        packages::LOOKED_UP.get()
    };
    let (few, many) = (work(4), work(40));
    assert!(few > 0 && many <= few * 10, "{few} {many}");
}

/// The words of the files that leave a package are read once, not for each
/// declaration they part from.
#[test]
fn files_that_part_from_many_declarations_are_read_once() {
    let work = |count: usize| {
        let texts: Vec<(String, String)> = (0..count)
            .flat_map(|index| {
                let class = |name: &str, body: &str| {
                    (
                        format!("src/p/{name}{index}.java"),
                        format!("package p;\npublic class {name}{index} {{ {body} }}\n"),
                    )
                };
                [
                    class("Goes", &format!("Stays{index} a;")),
                    class("Stays", ""),
                    class("Other", ""),
                ]
            })
            .collect();
        let files: Vec<(&str, &str)> = texts
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        let moves: Vec<_> = (0..count)
            .map(|index| (index * 3, Some("q"), None))
            .collect();
        packages::LOOKED_UP.set(0);
        let moved =
            try_moved_texts_in(ImportLayout::default(), Language::Kotlin, &files, &moves).unwrap();
        let read = packages::LOOKED_UP.get();
        for index in 0..count {
            let text = &moved[index * 3];
            assert!(text.contains(&format!("import p.Stays{index};")), "{text}");
            assert!(!text.contains("import p.Other"), "{text}");
        }
        read
    };
    let (few, many) = (work(4), work(40));
    assert!(few > 0 && many <= few * 10, "{few} {many}");
}
