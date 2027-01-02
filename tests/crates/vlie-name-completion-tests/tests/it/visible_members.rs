// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members of classes and implicit receivers a scope lists.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_resolution::Namespace;
use vlie_salsa::Language::{self, Java, Kotlin};
use vlie_salsa::TestDb;

use crate::common::{
    files, func_loc, innermost_block_scope, set_kotlin_api, visible_here, visible_names_at,
};

#[test]
fn visible_names_includes_enclosing_class_members() {
    let (mut db, sf) =
        TestDb::single_java("class A { int alpha; int beta; void m() { int y = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 2); // member 2 = void m()
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"alpha"),
        "expected field alpha, got {names:?}"
    );
    assert!(
        names.contains(&"beta"),
        "expected field beta, got {names:?}"
    );
    assert!(names.contains(&"y"), "expected local y, got {names:?}");
}

#[test]
fn visible_names_include_what_an_extension_receiver_inherits() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun Dog.f() { val y = 1 }\n\
         interface Named { val title: String }\n\
         open class Animal { val legs = 4\n private val hidden = 1\n fun eat() {} }\n\
         class Dog : Animal(), Named { override val title = \"\"\n val tail = 1\n \
         private val secret = 1 }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let named = |name: &str| result.iter().filter(|c| c.name == name).count();
    for name in ["tail", "legs", "eat", "title"] {
        assert_eq!(named(name), 1, "{name} in {result:?}");
    }
    for name in ["hidden", "secret"] {
        assert_eq!(named(name), 0, "{name} in {result:?}");
    }
}

#[test]
fn visible_names_kotlin_receiver_members_included() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Foo { val field1: Int = 0; val field2: Int = 0; fun test() {} }",
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 2); // member 0 = field1, 1 = field2, 2 = test
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"field1"),
        "expected field1 from dispatch receiver, got {names:?}"
    );
    assert!(
        names.contains(&"field2"),
        "expected field2 from dispatch receiver, got {names:?}"
    );
}

#[test]
fn visible_names_kotlin_type_ns_excludes_implicit_receivers() {
    // For Type namespace, implicit receiver members should not be included.
    let (mut db, sf) = TestDb::single_kotlin("class Foo { val field1: Int = 0; fun test() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let field1 = result.iter().find(|c| c.name == "field1");
    assert!(
        field1.is_none(),
        "field1 should not appear in Type namespace"
    );
}

#[test]
fn inaccessible_receivers_and_instance_imports_leave_visible_names_unclaimed() {
    let mut db = TestDb::new();
    db.add_kotlin("class Box { private val value: Int = 1 }");
    let extension = db.add_kotlin("fun Box.use() {}").0;
    let kt = db
        .add_kotlin("class Host { val value = 2; fun Box.use() {} }")
        .0;
    db.add_java("package p; public class A { public int value; public static int good; }");
    db.add_java("package p; public class B { public static int value; }");
    let java = db
        .add_java("import static p.A.*; import static p.B.*; class C { void f() {} }")
        .0;
    db.seal_workspace();
    let func = func_loc(&db, extension, 0);
    let scope = function_body(db.db(), func).scopes.root;
    assert!(visible_names_at(db.db(), func, scope, Namespace::Value, Some("value")).is_empty());
    for (sf, index, expected) in [(kt, 1, "Host"), (java, 0, "B")] {
        let func = func_loc(&db, sf, index);
        let scope = function_body(db.db(), func).scopes.root;
        let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some("value"));
        assert_eq!(visible.len(), 1, "{expected}: {visible:?}");
        let CompletionCandidateKind::Member { owner, .. } = visible[0].kind else {
            panic!("{expected}: {visible:?}");
        };
        assert_eq!(owner.fqn(db.db()).class_path.join("."), expected);
    }
}

#[test]
fn an_extension_receiver_lists_no_enum_entry() {
    let mut db = TestDb::new();
    db.add_kotlin("package com.example\nenum class Lang { AUTO, UNKNOWN }");
    let (sf, _) = db.add_kotlin("package com.example\nfun Lang.use() { val x = AUTO }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    let visible = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    assert!(
        !visible.iter().any(|c| c.name == "AUTO"),
        "an enum entry is its class's, not an instance's: {visible:?}"
    );
}

#[test]
fn a_kotlin_class_initializer_lists_its_constructor_parameters() {
    // A property initializer and an init block run in the class's
    // initialization, where the primary constructor's parameters are in
    // scope, and no member function's local is.
    let (mut db, sf) = TestDb::single_kotlin(
        "class C(given: Int) {\n    fun m() { val local = 1 }\n    \
         val p: Int = given\n    init { val q = p }\n}",
    );
    db.seal_workspace();
    let init = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let bws = function_body(db.db(), init);
    let scope = innermost_block_scope(&bws);
    let names: Vec<_> = visible_names_at(db.db(), init, scope, Namespace::Value, None)
        .into_iter()
        .filter(|c| matches!(c.kind, CompletionCandidateKind::Local(_)))
        .map(|c| c.name)
        .collect();
    assert!(names.iter().any(|n| n == "given"), "{names:?}");
    assert!(!names.iter().any(|n| n == "local"), "{names:?}");
}

#[test]
fn a_kotlin_script_extension_function_lists_its_receivers_members() {
    let mut db = TestDb::new();
    db.add_kotlin("class Foo { val secret: Int = 0 }");
    let (sf, _) = db.add_file_lang(
        "fun Foo.use() { val x = secret }",
        vlie_core::Language::KotlinScript,
    );
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    let visible = visible_names_at(db.db(), func, scope, Namespace::Value, Some("sec"));
    assert!(
        visible
            .iter()
            .any(|c| c.name == "secret"
                && matches!(c.kind, CompletionCandidateKind::Extension { .. })),
        "{visible:?}"
    );
}

type VisibleCase<'a> = (&'a str, &'a [(Language, &'a str)], &'a [&'a str]);

/// Compare the values listed at `here()` of each last text with the whole
/// expected list, but for what every Kotlin class inherits from `Any`.
fn check_values(cases: &[VisibleCase<'_>]) {
    for &(case, texts, expected) in cases {
        let (db, sf) = files(texts);
        let mut found = visible_here(&db, sf, Namespace::Value);
        found.retain(|name| !name.contains("Any."));
        assert_eq!(found, expected, "{case}");
    }
}

/// Every Kotlin class has the members of `Any`, and no Java class without a
/// library has any of `Object`.
#[test]
fn a_kotlin_class_lists_the_members_of_any() {
    for (case, source, expected) in [
        (
            "its own class",
            "class A { fun f() { here() } }",
            &["A.f()", "Any.equals()", "Any.hashCode()", "Any.toString()"][..],
        ),
        (
            "an extension receiver",
            "class A\nfun A.f() { here() }",
            &[
                "ext Any.equals()",
                "ext Any.hashCode()",
                "ext Any.toString()",
                "own f:1",
            ],
        ),
        ("no class", "fun f() { here() }", &["own f:0"]),
    ] {
        let (db, sf) = files(&[(Kotlin, source)]);
        assert_eq!(visible_here(&db, sf, Namespace::Value), expected, "{case}");
    }
}

/// JLS 6.3, 8.2, 8.3, 8.4.8: a class body has the members the class declares
/// and inherits, and a method hides no variable.
#[test]
fn a_java_class_lists_its_own_and_inherited_members() {
    check_values(&[
        (
            "own, then inherited, variables first",
            &[(
                Java,
                "class B { int b; int x; void m() {} void x() {} } \
                 class A extends B { int a; int x; void f() { here(); } void m() {} }",
            )],
            &["A.a", "A.x", "B.b", "A.f()", "A.m()"],
        ),
        (
            "a method of a variable's name in a class around it",
            &[(Java, "class O { int f; class A { void f() { here(); } } }")],
            &["O.f"],
        ),
        (
            "no private member of a superclass",
            &[(
                Java,
                "class B { private int p; private void q() {} int r; } \
                 class A extends B { void f() { here(); } }",
            )],
            &["B.r", "A.f()"],
        ),
        (
            "the class's own private members, from a class in it",
            &[(
                Java,
                "class O { private int p; static class A { void f() { here(); } } }",
            )],
            &["O.p", "O.A.f()"],
        ),
        (
            "an interface's constants and no static method of it",
            &[(
                Java,
                "interface I { int C = 1; static void s() {} default void d() {} } \
                 class A implements I { void f() { here(); } }",
            )],
            &["I.C", "A.f()", "I.d()"],
        ),
        (
            "what a superclass hides from another package",
            &[
                (
                    Java,
                    "package lib; public class B { int pkg; protected int prot; public int pub; }",
                ),
                (
                    Java,
                    "package app; class A extends lib.B { void f() { here(); } }",
                ),
            ],
            &["B.prot", "B.pub", "A.f()"],
        ),
        (
            // JLS 8.9.3 declares the two methods.
            "an enum's constants",
            &[(Java, "enum A { ONE, TWO; int x; void f() { here(); } }")],
            &[
                "A.ONE",
                "A.TWO",
                "A.x",
                "A.f()",
                "A.values()",
                "A.valueOf()",
            ],
        ),
    ]);
}

/// JLS 8.3: a field hides the inherited one of its name, which stays visible
/// where another path leads to it.
#[test]
fn a_field_hides_an_inherited_one_only_behind_it() {
    check_values(&[
        (
            "behind a private field",
            &[(
                Java,
                "class C { int x; } class B extends C { private int x; } \
                 class A extends B { void f() { here(); } }",
            )],
            &["A.f()"],
        ),
        (
            "beside it",
            &[(
                Java,
                "interface I { int X = 1; } class B implements I { private int X; } \
                 class A extends B implements I { void f() { here(); } }",
            )],
            &["I.X", "A.f()"],
        ),
    ]);
}

/// A Kotlin class body has its instance's members, then what the class itself
/// has, then its companion's, then the same of each superclass.
#[test]
fn a_kotlin_class_lists_its_scopes_in_order() {
    check_values(&[
        (
            "a class with a superclass",
            &[(
                Kotlin,
                "open class B { val b = 1; companion object { val cb = 1; val c = 2 } }\n\
                 class A : B() { val a = 1; fun f() { here() }\n\
                 companion object { val c = 1 } }",
            )],
            &["A.a", "A.f()", "B.b", "A.Companion.c", "B.Companion.cb"],
        ),
        (
            "an enum",
            &[(
                Kotlin,
                "enum class A { ONE, TWO; val x = 1; fun f() { here() } }",
            )],
            &[
                "A.x",
                "A.f()",
                "A.ONE",
                "A.TWO",
                "A.values()",
                "A.valueOf()",
                "A.entries",
            ],
        ),
        (
            "nothing private in a superclass",
            &[(
                Kotlin,
                "open class C { private companion object { val pc = 1 } }\n\
                 open class B : C() { private val p = 1\n\
                 companion object { private val q = 1; val c = 1 } }\n\
                 class A : B() { fun f() { here() }\n\
                 companion object { private val own = 1 } }",
            )],
            &["A.f()", "A.Companion.own", "B.Companion.c"],
        ),
        (
            "no companion of an interface",
            &[(
                Kotlin,
                "interface I { val i: Int; companion object { val ci = 1 } }\n\
                 abstract class A : I { fun f() { here() } }",
            )],
            &["A.f()", "I.i"],
        ),
        (
            "a static of a Java superclass",
            &[
                (Java, "package j; public interface I { int C = 1; } "),
                (
                    Java,
                    "package j; public class B implements I { public static int s; public int i; \
                     public static void m() {} }",
                ),
                (
                    Kotlin,
                    "class A : j.B() { fun f() { here() }; companion object { val s = 1 } }",
                ),
            ],
            &["A.f()", "B.i", "A.Companion.s", "B.m()", "I.C"],
        ),
        (
            "no constant of a Java interface",
            &[
                (Java, "package j; public interface I { int C = 1; }"),
                (Kotlin, "class A : j.I { fun f() { here() } }"),
            ],
            &["A.f()"],
        ),
        (
            "no extension property",
            &[(
                Kotlin,
                "class A { val A.e: Int get() = 1; val p = 1; fun A.m() { here() } }",
            )],
            &["ext A.p", "ext A.m()"],
        ),
    ]);
}

/// A class that isn't `inner` holds no instance of the class around it, and
/// every object holds itself.
#[test]
fn a_nested_kotlin_class_lists_no_outer_instance_member() {
    let members = "val x = 1; companion object { val c = 1 }";
    check_values(&[
        (
            "a nested class",
            &[(
                Kotlin,
                &format!("class O {{ {members}; class N {{ fun f() {{ here() }} }} }}"),
            )],
            &["O.N.f()", "O.Companion.c"],
        ),
        (
            "an inner class",
            &[(
                Kotlin,
                &format!("class O {{ {members}; inner class N {{ fun f() {{ here() }} }} }}"),
            )],
            &["O.N.f()", "O.x", "O.Companion.c"],
        ),
        (
            "a class in an object",
            &[(
                Kotlin,
                "object O { val x = 1; class N { fun f() { here() } } }",
            )],
            &["O.N.f()", "O.x"],
        ),
    ]);
}

/// A class in a body has its members ahead of what is around it, where Java
/// puts them before the locals of the body (JLS 6.4.1) and Kotlin after.
#[test]
fn a_class_in_a_body_lists_its_members_and_what_is_around() {
    check_values(&[
        (
            "an anonymous Java class",
            &[(
                Java,
                "class B { int b; } class A { int a; void m(int p, int q) { new B() { int q; \
                 void g(int l) { here(); } }; } }",
            )],
            &[
                "local l#0",
                "<anonymous>.q",
                "B.b",
                "captured(m) p#0",
                "<anonymous>.g()",
                "A.a",
                "A.m()",
            ],
        ),
        (
            "a local Java class and its member class",
            &[(
                Java,
                "class A { void m(int p) { class L { int x; class M { int y; \
                 void g() { here(); } } } } }",
            )],
            &["L.M.y", "L.x", "captured(m) p#0", "L.M.g()", "A.m()"],
        ),
        (
            "an anonymous Kotlin object",
            &[(
                Kotlin,
                "open class B { val b = 1; companion object { val c = 1 } }\n\
                 class A { val a = 1; fun m(p: Int, q: Int) = object : B() { val q = 1\n\
                 val p2 = 1; fun g(l: Int) { here() } } }",
            )],
            &[
                "local l#0",
                "captured(m) q#0",
                "captured(m) p#0",
                "<anonymous>.p2",
                "<anonymous>.g()",
                "B.b",
                "B.Companion.c",
                "A.a",
                "A.m()",
            ],
        ),
        (
            "a Java method of a captured local's name",
            &[(
                Java,
                "class A { void m(int g) { new Object() { void g() { here(); } }; } }",
            )],
            &["captured(m) g#0", "A.m()"],
        ),
    ]);
}

/// An extension receiver has what its instance has, as the code around it may
/// access.
#[test]
fn an_extension_receiver_lists_its_instance_members() {
    check_values(&[
        (
            "ahead of the class around it",
            &[(
                Kotlin,
                "open class S { val s = 1 }\nclass R : S() { val x = 1; val r = 1 }\n\
                 class A { val x = 2; val a = 1; fun R.f() { here() } }",
            )],
            &["ext R.x", "ext R.r", "ext S.s", "A.a", "A.f()"],
        ),
        (
            "no private member",
            &[(
                Kotlin,
                "class R { private val p = 1; val x = 1 }\nfun R.f() { here() }",
            )],
            &["ext R.x", "own f:1"],
        ),
        (
            "a private member inside its class",
            &[(
                Kotlin,
                "class R { private val p = 1; class N { fun R.f() { here() } } }",
            )],
            &["ext R.p", "R.N.f()"],
        ),
        (
            "no static member of a Java class",
            &[
                (
                    Java,
                    "package j; public class R { public static int s; public static void m() {} \
                     public int i; }",
                ),
                (Kotlin, "fun j.R.f() { here() }"),
            ],
            &["ext R.i", "own f:0"],
        ),
        (
            "every bound of a type parameter, whatever marker they share",
            &[(
                Kotlin,
                "@DslMarker annotation class M\n@M interface P { val p: Int }\n\
                 @M interface Q { val q: Int }\n\
                 fun <X> X.f() where X : P, X : Q { here() }",
            )],
            &["ext P.p", "ext Q.q", "own f:3"],
        ),
    ]);
}

/// A member the file's Kotlin API version lacks is no name in scope.
#[test]
fn a_member_of_a_later_kotlin_api_is_not_listed() {
    let source = "class A { @SinceKotlin(\"2.1\") val late = 1; val x = 1; fun f() { here() } }";
    let (mut db, sf) = files(&[(Kotlin, source)]);
    for (api, expected) in [
        ("2.0", &["A.x", "A.f()"][..]),
        ("2.1", &["A.late", "A.x", "A.f()"]),
    ] {
        set_kotlin_api(&mut db, &[sf], api);
        let mut found = visible_here(&db, sf, Namespace::Value);
        found.retain(|name| name.starts_with("A."));
        assert_eq!(found, expected, "{api}");
    }
}

#[test]
fn java_completion_respects_package_private_inheritance_paths() {
    for (superclass, visible) in [("p.Direct", true), ("q.Middle", false)] {
        let (db, sf) = files(&[
            (
                Java,
                "package p; public class Base { int x; static int s; public int y; }",
            ),
            (Java, "package p; public class Direct extends Base {}"),
            (Java, "package q; public class Middle extends p.Base {}"),
            (
                Java,
                &format!("package p; class Use extends {superclass} {{ void f() {{ here(); }} }}"),
            ),
        ]);
        let names = crate::common::named_here(&db, sf, Namespace::Value, &["x", "s", "y"]);
        assert_eq!(names.iter().any(|name| name.ends_with(".x")), visible);
        assert_eq!(names.iter().any(|name| name.ends_with(".s")), visible);
        assert!(names.iter().any(|name| name.ends_with(".y")));
    }
}

#[test]
fn kotlin_completion_preserves_dsl_receiver_suppression() {
    for (marker, held) in [("@Scope", false), ("@Other", true)] {
        let (db, sf) = files(&[(
            Kotlin,
            &format!(
                "@DslMarker annotation class Scope\n@DslMarker annotation class Other\n@Scope class Outer {{ val dispatchOnly = 1; fun Inner.run() {{ here() }} }}\n{marker} class Inner {{ val extensionOnly = 1 }}"
            ),
        )]);
        let names = crate::common::named_here(
            &db,
            sf,
            Namespace::Value,
            &["dispatchOnly", "extensionOnly"],
        );
        assert!(
            names.iter().any(|name| name.ends_with(".extensionOnly")),
            "{names:?}"
        );
        assert_eq!(
            names.iter().any(|name| name.ends_with(".dispatchOnly")),
            held,
            "{names:?}"
        );
    }
}
