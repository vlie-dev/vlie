// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the qualifier of a Javadoc reference names and where it is read: types,
//! type variables, packages, modules and anonymous classes. Each expected
//! target is the one javac 27's `DocTrees.getElement` gives, `unknown` where
//! a name that doesn't resolve could hide it.

use std::collections::BTreeMap;

use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_salsa::{LanguageVersions, TestDb};

use crate::support::{Jdk, assert_in, assert_named, workspace};

#[test]
fn a_qualifier_is_read_as_a_type_then_a_package_then_a_member() {
    assert_named(
        r#"import java.util.List;
class A {
    /** {@link A} {@link In} {@link A.In} {@link List} {@link List<String>} {@link java.util.List}
     * {@link java.util} {@link java.lang} {@link java.nothing} {@link java.util.Gone}
     * {@link field} {@link run} {@link Gone} {@link A.Gone} {@link Gone#x} {@link java.util#x}
     * {@link List<Gone>} {@link run()} {@link In#In()} */
    int field;
    void run() {}
    class In {}
}"#,
        &[
            ("A", "type A"),
            ("In", "type A.In"),
            ("A.In", "type A.In"),
            ("List", "type List"),
            ("List<String>", "type List"),
            ("java.util.List", "type List"),
            ("java.util", "package"),
            ("java.lang", "package"),
            ("java.nothing", "not in scope"),
            ("java.util.Gone", "not in scope"),
            ("field", "field A.field"),
            ("run", "method A.run()"),
            ("Gone", "not in scope"),
            ("A.Gone", "not in scope"),
            ("Gone#x", "not in scope"),
            ("java.util#x", "not in scope"),
            ("List<Gone>", "not in scope"),
            ("run()", "method A.run()"),
            ("In#In()", "type A.In"),
        ],
    );
}

#[test]
fn a_primitive_type_names_itself_and_has_no_member() {
    assert_named(
        r#"/** {@link int} {@link void} {@link int#x} */ class A {}"#,
        &[
            ("int", "primitive"),
            ("void", "primitive"),
            ("int#x", "unknown"),
        ],
    );
}

/// `##fragment` names a place on a page and no member: of the page of the
/// class it is written in, which isn't named, or of a class that is.
#[test]
fn a_fragment_names_the_class_before_it() {
    assert_named(
        r#"/** {@link ##top} {@link A##top} {@link Gone##top} {@link gone.q##top} {@link int##top}
 * {@link T##top} {@link java.util##top} {@link A<?>##top} {@link java.util.List##} */
class A<T> {
    /** {@link ##top} {@link top##top} {@link A#top} */
    int top;
    Object o = new Runnable() {
        /** {@link ##top} {@link A##top} */
        int x;
        /** {@link ##top} */
        class In {}
    };
}"#,
        &[
            ("##top", "type A"),
            ("A##top", "type A"),
            ("Gone##top", "not in scope"),
            ("gone.q##top", "not in scope"),
            ("int##top", "unresolved"),
            ("T##top", "variable T of Object"),
            ("java.util##top", "package"),
            ("A<?>##top", "type A"),
            ("java.util.List##", "type List"),
            ("##top", "type A"),
            ("top##top", "field A.top"),
            ("A#top", "field A.top"),
            ("##top", "type <anonymous>"),
            ("A##top", "type A"),
            // The comment of a declaration in a body is read around it.
            ("##top", "type <anonymous>"),
        ],
    );
}

#[test]
fn a_type_variable_hides_a_class_and_reads_the_members_of_its_bounds() {
    assert_named(
        r#"class A<B> {
    int low;
    /** {@link B} {@link T} {@link U} {@link V} {@link T#run} {@link T#compareTo} {@link V#low}
     * {@link V#run()} {@link T#missing} {@link B#hashCode} {@link U#run}
     * {@link V#hashCode(int)} */
    <T extends Runnable & Comparable<T>, U extends T, V extends A<B> & Runnable> void f() {}
}
class B {}"#,
        &[
            ("B", "variable B of Object"),
            ("T", "variable T of Runnable"),
            ("U", "variable U of Runnable"),
            ("V", "variable V of A"),
            ("T#run", "method Runnable.run()"),
            ("T#compareTo", "method Comparable.compareTo(other)"),
            ("V#low", "field A.low"),
            ("V#run()", "method Runnable.run()"),
            ("T#missing", "unresolved"),
            ("B#hashCode", "method Object.hashCode()"),
            ("U#run", "method Runnable.run()"),
            ("V#hashCode(int)", "unresolved"),
        ],
    );
}

/// The class javac makes of several bounds extends `Object`, which one
/// interface alone doesn't.
#[test]
fn several_interface_bounds_have_the_members_of_object() {
    assert_named(
        r#"interface A {
    /** {@link T#hashCode} {@link T#equals(Object)} */
    <T extends Runnable & Comparable<T>> void two();
    /** {@link T#hashCode} */
    <T extends Runnable> void one();
    /** {@link T#hashCode} {@link T#run} */
    <T extends Object & Runnable> void first();
}"#,
        &[
            ("T#hashCode", "method Object.hashCode()"),
            ("T#equals(Object)", "method Object.equals(o)"),
            ("T#hashCode", "unresolved"),
            ("T#hashCode", "method Object.hashCode()"),
            ("T#run", "method Runnable.run()"),
        ],
    );
}

#[test]
fn a_bound_that_resolves_to_nothing_leaves_a_member_unknown() {
    assert_named(
        r#"interface A {
    /** {@link T} {@link T#x} {@link U#run} {@link U#x} {@link V#x} {@link #g(T)} {@link #h(T)} */
    <T extends Gone, U extends Runnable & Gone, V extends Broken> void g(T t);
    void h(Object o);
    abstract class Broken extends Gone {}
}"#,
        &[
            ("T", "variable T of ?"),
            ("T#x", "unknown"),
            ("U#run", "unknown"),
            ("U#x", "unknown"),
            ("V#x", "unknown"),
            ("#g(T)", "method A.g(t)"),
            ("#h(T)", "method A.h(o)"),
        ],
    );
}

#[test]
fn a_member_of_an_anonymous_class_is_named_by_its_place() {
    assert_named(
        r#"class A {
    Object o = new Runnable() {
        public void run() {}
        /** {@link #own} {@link #run()} {@link #run} {@link #hashCode()} {@link #outer}
         * {@link #inner} {@link #missing()} {@link own} {@link run} {@link hashCode}
         * {@link outer} {@link Runnable} {@link #same} {@link #same()} */
        int own, second;
        void run2() { int inner = 0; }
        int same; void same() {}
    };
    void outer() {}
}"#,
        &[
            ("#own", "local own at line 7"),
            ("#run()", "local run at line 3"),
            ("#run", "local run at line 3"),
            ("#hashCode()", "method Object.hashCode()"),
            ("#outer", "method A.outer()"),
            ("#inner", "unresolved"),
            ("#missing()", "unresolved"),
            // Without `#` the name is read in the innermost class alone.
            ("own", "local own at line 7"),
            ("run", "local run at line 3"),
            ("hashCode", "method Object.hashCode()"),
            ("outer", "not in scope"),
            ("Runnable", "type Runnable"),
            ("#same", "local same at line 9"),
            ("#same()", "local same at line 9"),
        ],
    );
}

#[test]
fn a_method_of_an_anonymous_class_is_told_apart_by_its_parameters() {
    assert_named(
        r#"import java.util.*;
class A<E extends Number> {
    Object o = new Object() {
        /** {@link #w} {@link #w(int)} {@link #w(String)} {@link #w(boolean)} {@link #w()}
         * {@link #n(Number)} {@link #n(Object)} {@link #many(int[])} {@link #many(int...)}
         * {@link #l(List)} {@link #l(ArrayList<String>)} {@link #l(ArrayList)}
         * {@link #l(List<Integer>)} {@link #e(E)} {@link #e(Number)} {@link #any(E)} */
        int x;
        void w(long a) {}
        void w(double a) {}
        void w(CharSequence a) {}
        <T extends Number> void n(T t) {}
        void many(int... all) {}
        void l(List<String> l) {}
        void e(E e) {}
        void any(Object o) {}
        /** {@link #own(T)} {@link #own(Object)} */
        <T> void own(T t) {}
    };
}"#,
        &[
            ("#w", "local w at line 9"),
            ("#w(int)", "local w at line 10"),
            ("#w(String)", "local w at line 11"),
            ("#w(boolean)", "unresolved"),
            ("#w()", "unresolved"),
            ("#n(Number)", "local n at line 12"),
            ("#n(Object)", "unresolved"),
            ("#many(int[])", "local many at line 13"),
            ("#many(int...)", "local many at line 13"),
            ("#l(List)", "local l at line 14"),
            ("#l(ArrayList<String>)", "local l at line 14"),
            ("#l(ArrayList)", "unresolved"),
            ("#l(List<Integer>)", "unresolved"),
            ("#e(E)", "local e at line 15"),
            ("#e(Number)", "local e at line 15"),
            ("#any(E)", "local any at line 16"),
            ("#own(T)", "local own at line 18"),
            ("#own(Object)", "local own at line 18"),
        ],
    );
}

#[test]
fn an_anonymous_class_reads_its_supertype_and_the_bodies_around_it() {
    assert_named(
        r#"class Base { int low; void low(int a) {} }
class A {
    Object o = new Base() {
        int middle;
        Object p = new Base() {
            /** {@link #low} {@link #low(int)} {@link #middle} {@link #outer} {@link low}
             * {@link middle} */
            int x;
        };
    };
    Object q = new Gone() {
        /** {@link #own} {@link #inherited} {@link own} {@link inherited} */
        int own;
    };
    int outer;
}"#,
        &[
            ("#low", "field Base.low"),
            ("#low(int)", "method Base.low(a)"),
            ("#middle", "local middle at line 4"),
            ("#outer", "field A.outer"),
            ("low", "field Base.low"),
            ("middle", "not in scope"),
            ("#own", "local own at line 13"),
            ("#inherited", "unknown"),
            ("own", "local own at line 13"),
            ("inherited", "unknown"),
        ],
    );
}

#[test]
fn an_enum_constant_with_a_body_reads_the_enum_around_it() {
    assert_named(
        r#"class A {
    int outer;
    enum E {
        /** {@link #own()} {@link #shared} {@link #X} {@link X} */
        X {
            /** {@link #own()} {@link own} {@link #shared} {@link shared} {@link #X}
             * {@link #ordinal()} {@link E#valueOf(String)} */
            void own() {}
        };
        int shared;
    }
}"#,
        &[
            ("#own()", "unresolved"),
            ("#shared", "field A.E.shared"),
            ("#X", "field A.E.X"),
            ("X", "field A.E.X"),
            ("#own()", "local own at line 8"),
            ("own", "local own at line 8"),
            ("#shared", "field A.E.shared"),
            ("shared", "field A.E.shared"),
            ("#X", "field A.E.X"),
            ("#ordinal()", "method Enum.ordinal()"),
            ("E#valueOf(String)", "method A.E.valueOf(name)"),
        ],
    );
}

/// A package and a module have no member a reference could name.
#[test]
fn the_comment_of_a_package_names_types_and_no_member() {
    let source = "/** {@link #foo} {@link foo} {@link C} {@link p} {@link #C()} {@link C#C()} */\n\
                  package p;";
    let class = ("p/C.java", "package p; class C {}");
    let (db, file) = workspace("p/package-info.java", source, &[class]);
    assert_in(
        &db,
        file,
        &[
            ("#foo", "unresolved"),
            ("foo", "not in scope"),
            ("C", "type C"),
            ("p", "package"),
            ("#C()", "unresolved"),
            ("C#C()", "type C"),
        ],
    );
}

const Q: (&str, &str) = (
    "n/q/Q.java",
    "package q; /** {@link n/Q} {@link n/T} {@link n/Q#x} {@link n/Q.In} {@link n/q.Q#x} \
     {@link n/Q#missing} {@link n/Gone} {@link m/Q} {@link m/T} */ \
     public class Q<T> { int x; class In {} }",
);

/// A workspace of the modules `n`, which holds `q.Q`, and `m`, its
/// `module-info.java` of `n` or `Q.java` last, compiled by `compiler`.
fn modules(
    path: &str,
    source: &str,
    others: &[(&str, &str)],
    compiler: u8,
) -> Vec<(String, String)> {
    let (mut db, file) = workspace(path, source, others);
    let id = file.file_id(db.db());
    let versions = TargetVersions {
        java_compiler: JavaVersion(compiler),
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(db.db(), BTreeMap::from([(id, versions)]), versions);
    db.db_mut().set_language_versions(versions);
    crate::support::named(&db, file)
}

fn pairs(found: &[(String, String)]) -> Vec<(&str, &str)> {
    found
        .iter()
        .map(|(text, target)| (text.as_str(), target.as_str()))
        .collect()
}

#[test]
fn a_module_is_named_alone_and_a_missing_one_by_its_name() {
    let source = "/** {@link n} {@link n/} {@link m/} {@link java.base}\n\
                  {@link gone} {@link gone/}\n\
                  {@link gone/q.Q} {@link n/#x} {@link java.base#x} {@link #x} {@link q} */\n\
                  module n {}";
    let others = [Q, ("m/module-info.java", "module m {}")];
    let found = modules("n/module-info.java", source, &others, 27);
    assert_eq!(
        pairs(&found),
        [
            ("n", "module"),
            ("n/", "module"),
            ("m/", "module"),
            ("java.base", "module"),
            ("gone", "not in scope"),
            ("gone/", "missing module gone"),
            ("gone/q.Q", "missing module gone"),
            ("n/#x", "unresolved"),
            ("java.base#x", "not in scope"),
            ("#x", "unresolved"),
            ("q", "package"),
        ]
    );
}

/// From javac 27 on a name in scope that the module holds is read after
/// `module/`, and before it only a qualified one.
#[test]
fn a_type_after_a_module_is_read_in_scope_from_javac_27_on() {
    let others = [
        ("n/module-info.java", "module n {}"),
        ("m/module-info.java", "module m {}"),
    ];
    let found = modules(Q.0, Q.1, &others, 27);
    assert_eq!(
        pairs(&found),
        [
            ("n/Q", "type Q"),
            ("n/T", "variable T of Object"),
            ("n/Q#x", "field Q.x"),
            ("n/Q.In", "type Q.In"),
            ("n/q.Q#x", "field Q.x"),
            ("n/Q#missing", "unresolved"),
            ("n/Gone", "not in scope"),
            ("m/Q", "not in scope"),
            ("m/T", "not in scope"),
        ]
    );
    let found = modules(Q.0, Q.1, &others, 26);
    assert_eq!(
        pairs(&found),
        [
            ("n/Q", "not in scope"),
            ("n/T", "not in scope"),
            ("n/Q#x", "not in scope"),
            ("n/Q.In", "not in scope"),
            ("n/q.Q#x", "field Q.x"),
            ("n/Q#missing", "not in scope"),
            ("n/Gone", "not in scope"),
            ("m/Q", "not in scope"),
            ("m/T", "not in scope"),
        ]
    );
}

/// Only a package the module declares or reads through an export is seen
/// from it, and a name the file imports isn't one in the module.
#[test]
fn a_qualified_name_after_a_module_is_of_a_package_it_reads() {
    let source = "import java.util.List;\n\
                  /** {@link java.base/java.util.List} {@link java.base/java.util.List<String>}\n\
                  {@link java.base/java.util} {@link java.base/List}\n\
                  {@link java.base/java.util#x}\n\
                  {@link java.logging/java.util.List#add(Object)} {@link java.logging/java.util}\n\
                  {@link java.base/java.util.logging.Logger} {@link java.base/java.util.logging}\n\
                  {@link java.logging/java.util.logging.Logger} {@link java.logging/java.gone} */\n\
                  class A {}";
    let logger = (
        "java/util/logging/Logger.java",
        "package java.util.logging; public class Logger {}",
    );
    let jdk = Jdk::new(&[
        ("java.base", &[], &["java.lang", "java.util"]),
        ("java.logging", &["java.base"], &["java.util.logging"]),
    ]);
    let (mut db, file) = workspace("A.java", source, &[logger]);
    jdk.install(&mut db);
    assert_in(
        &db,
        file,
        &[
            ("java.base/java.util.List", "type List"),
            ("java.base/java.util.List<String>", "type List"),
            ("java.base/java.util", "package"),
            ("java.base/List", "not in scope"),
            ("java.base/java.util#x", "not in scope"),
            (
                "java.logging/java.util.List#add(Object)",
                "method List.add(e)",
            ),
            ("java.logging/java.util", "package"),
            ("java.base/java.util.logging.Logger", "unresolved"),
            ("java.base/java.util.logging", "not in scope"),
            ("java.logging/java.util.logging.Logger", "type Logger"),
            ("java.logging/java.gone", "not in scope"),
        ],
    );
}

/// A reference names a module its compilation resolves, before a `/` and
/// alone: what the file's module requires, or for the unnamed module a
/// module that exports a package to all.
#[test]
fn a_module_nothing_resolves_is_missing() {
    const COMMENT: &str = "/** {@link java.base/} {@link java.sql/}\n\
                           {@link java.logging/java.gone} {@link java.logging} {@link jdk.hidden/} {@link jdk.hidden} */\n";
    let jdk = Jdk::new(&[
        ("java.base", &[], &["java.lang", "java.util"]),
        ("java.logging", &["java.base"], &["java.util.logging"]),
        ("java.sql", &["java.base", "java.logging"], &["java.sql"]),
        ("jdk.hidden", &["java.base"], &[]),
    ]);
    let found = |path: &str, declaration: &str| {
        let (mut db, file) = workspace(path, &format!("{COMMENT}{declaration}"), &[]);
        jdk.install(&mut db);
        crate::support::named(&db, file)
    };
    let hidden = [
        ("jdk.hidden/", "missing module jdk.hidden"),
        ("jdk.hidden", "not in scope"),
    ];
    let resolved = [
        ("java.base/", "module"),
        ("java.sql/", "module"),
        ("java.logging/java.gone", "not in scope"),
        ("java.logging", "module"),
    ];
    let unresolved = [
        ("java.base/", "module"),
        ("java.sql/", "missing module java.sql"),
        ("java.logging/java.gone", "missing module java.logging"),
        ("java.logging", "not in scope"),
    ];
    for (path, declaration, expected) in [
        (
            "m/module-info.java",
            "module m { requires java.sql; }",
            resolved,
        ),
        ("m/module-info.java", "module m {}", unresolved),
        ("A.java", "class A {}", resolved),
    ] {
        let found = found(path, declaration);
        assert_eq!(
            pairs(&found),
            [&expected[..], &hidden].concat(),
            "{declaration}"
        );
    }
}

/// javac 27 reads a reference to an array type as one that names nothing.
#[test]
fn an_array_type_stands_for_its_element_before_javac_27() {
    let source = "/** {@link A[]} {@link java.lang.String[]} {@link int[]} {@link T[]}\n\
                  {@link A[][]#count} {@link Gone[]} {@link #join(A[])} */\n\
                  class A<T> { int count; void join(A[] all) {} }";
    let found = modules("A.java", source, &[], 27);
    assert_eq!(
        pairs(&found),
        [
            ("A[]", "unresolved"),
            ("java.lang.String[]", "unresolved"),
            ("int[]", "unresolved"),
            ("T[]", "unresolved"),
            ("A[][]#count", "unresolved"),
            ("Gone[]", "not in scope"),
            ("#join(A[])", "method A.join(all)"),
        ]
    );
    let found = modules("A.java", source, &[], 26);
    assert_eq!(
        pairs(&found),
        [
            ("A[]", "type A"),
            ("java.lang.String[]", "type String"),
            ("int[]", "primitive"),
            ("T[]", "variable T of Object"),
            ("A[][]#count", "field A.count"),
            ("Gone[]", "not in scope"),
            ("#join(A[])", "method A.join(all)"),
        ]
    );
}

/// With no `java.lang.Object` in the workspace an unbounded type variable
/// has no class to read.
#[test]
fn an_unbounded_variable_needs_the_class_object() {
    let mut db = TestDb::new();
    let source = "class A<T> { /** {@link T} {@link T#x} {@link #f(T)} */ int x; void f(T t) {} \
                  Runnable r = new A() { /** {@link #missing} */ int y; }; }";
    let (file, _) = db.add_file_at("A.java", source, Language::Java);
    db.seal_workspace();
    assert_in(
        &db,
        file,
        &[
            ("T", "variable T of ?"),
            ("T#x", "unknown"),
            ("#f(T)", "method A.f(t)"),
            ("#missing", "unresolved"),
        ],
    );
}

/// The class of several bounds has no constructor, and a single bound stands
/// for itself.
#[test]
fn a_variable_of_several_bounds_has_no_constructor() {
    assert_named(
        r#"class B { int b; B(int a) {} void B2() {} }
interface I { void i(); } interface J { void j(); }
/** {@link T#B} {@link T#B(int)} {@link T#B()} {@link T#T} {@link T#I} {@link T#b} {@link T#i()}
 * {@link T#j} {@link T#equals(Object)} {@link W#B(int)} {@link W#j()} {@link U#B} {@link U#B(int)}
 * {@link U#B()} {@link U#U} {@link V#Object()} {@link V#i()} {@link V#hashCode()} */
class A<T extends B & I & J, W extends T, U extends B, V extends I & J> {}"#,
        &[
            ("T#B", "unresolved"),
            ("T#B(int)", "unresolved"),
            ("T#B()", "unresolved"),
            ("T#T", "unresolved"),
            ("T#I", "unresolved"),
            ("T#b", "field B.b"),
            ("T#i()", "method I.i()"),
            ("T#j", "method J.j()"),
            ("T#equals(Object)", "method Object.equals(o)"),
            ("W#B(int)", "unresolved"),
            ("W#j()", "method J.j()"),
            ("U#B", "method B.<init>(a)"),
            ("U#B(int)", "method B.<init>(a)"),
            ("U#B()", "unresolved"),
            ("U#U", "unresolved"),
            ("V#Object()", "unresolved"),
            ("V#i()", "method I.i()"),
            ("V#hashCode()", "method Object.hashCode()"),
        ],
    );
}

/// Type arguments are as many as the class they follow declares parameters,
/// and each is a reference type that resolves or a wildcard.
#[test]
fn the_type_arguments_of_a_qualifier_are_checked_where_they_are_written() {
    assert_named(
        r#"/** {@link D<String,Integer>.In} {@link D<String,Integer>.In#q}
 * {@link D<String,Integer>.In#In()}
 * {@link D<String,Integer>.In#m(Object)} {@link D<String,Integer>.In#m(String)}
 * {@link A.D<String,Integer>.In} {@link D<?,? extends Gone>.In} {@link D<Integer[],A>.In}
 * {@link D<String,Integer>.Gone} {@link D<Gone,Integer>.In} {@link D<Gone,Integer>.In#q}
 * {@link D<String>.In} {@link D<int,int>.In} {@link D.In<String>} {@link Gone<String>.In}
 * {@link D<Gone,Integer>} {@link D<String>} {@link String<Integer>} {@link D<D<String>,A>}
 * {@link #t(D<String,Integer>.In)} {@link #t(D.In)} {@link #r(D<String,Integer>.In)} */
class A {
    static class D<X, Y> { class In { int q; void m(X x) {} } }
    void t(D<String, Integer>.In a) {}
    void r(D.In a) {}
}"#,
        &[
            ("D<String,Integer>.In", "type A.D.In"),
            ("D<String,Integer>.In#q", "field A.D.In.q"),
            ("D<String,Integer>.In#In()", "type A.D.In"),
            ("D<String,Integer>.In#m(Object)", "method A.D.In.m(x)"),
            ("D<String,Integer>.In#m(String)", "unresolved"),
            ("A.D<String,Integer>.In", "type A.D.In"),
            ("D<?,? extends Gone>.In", "type A.D.In"),
            ("D<Integer[],A>.In", "type A.D.In"),
            ("D<String,Integer>.Gone", "not in scope"),
            ("D<Gone,Integer>.In", "not in scope"),
            ("D<Gone,Integer>.In#q", "not in scope"),
            ("D<String>.In", "not in scope"),
            ("D<int,int>.In", "not in scope"),
            ("D.In<String>", "not in scope"),
            ("Gone<String>.In", "not in scope"),
            ("D<Gone,Integer>", "not in scope"),
            ("D<String>", "not in scope"),
            ("String<Integer>", "not in scope"),
            ("D<D<String>,A>", "not in scope"),
            ("#t(D<String,Integer>.In)", "method A.t(a)"),
            ("#t(D.In)", "method A.t(a)"),
            ("#r(D<String,Integer>.In)", "method A.r(a)"),
        ],
    );
}

/// A parameter type with the wrong number of arguments is any erasure, as
/// one that doesn't resolve is, and one with an argument that doesn't
/// resolve is none.
#[test]
fn a_parameter_type_of_the_wrong_arity_is_any_type() {
    assert_named(
        r#"/** {@link #a(L<String,String>)} {@link #a(String<Integer>)} {@link #a(L<Gone>)}
 * {@link #a(L<int>)}
 * {@link #c(String<Integer>)} {@link #c(L<?>)} {@link #c(L<? extends Gone>)}
 * {@link #c(String<Integer>[])} {@link #a(D<String>.In)} {@link #a(D<Gone,String>.In)} */
class A {
    void a(Object o) {} void a(L<Integer> last) {}
    void c(L<Integer> y) {} void c(Object last) {}
    static class L<X> {} static class D<X, Y> { class In {} }
}"#,
        &[
            ("#a(L<String,String>)", "method A.a(last)"),
            ("#a(String<Integer>)", "method A.a(last)"),
            ("#a(L<Gone>)", "not in scope"),
            ("#a(L<int>)", "not in scope"),
            ("#c(String<Integer>)", "method A.c(last)"),
            ("#c(L<?>)", "method A.c(last)"),
            ("#c(L<? extends Gone>)", "method A.c(last)"),
            ("#c(String<Integer>[])", "not in scope"),
            ("#a(D<String>.In)", "method A.a(last)"),
            ("#a(D<Gone,String>.In)", "not in scope"),
        ],
    );
}

/// The type arguments of a bound can name the variable it bounds, and one
/// that resolves to nothing leaves its class to search.
#[test]
fn a_bound_can_name_its_own_variable() {
    assert_named(
        r#"/** {@link T#compareTo(Object)} {@link T#compareTo(T)} {@link T#compareTo}
 * {@link U#add(Object)} {@link U#compareTo(Object)} {@link G#compareTo(Object)} {@link G#gone}
 * {@link L#add(Object)} {@link N#compareTo(Object)} {@link #own(T)} {@link #own(Comparable)}
 * {@link #own(String)} */
class A<T extends Comparable<T>, U extends java.util.List<T>, G extends Comparable<Gone>,
        L extends java.util.List<? extends L>, N extends Gone<T>> {
    void own(T t) {}
}"#,
        &[
            ("T#compareTo(Object)", "method Comparable.compareTo(other)"),
            ("T#compareTo(T)", "unresolved"),
            ("T#compareTo", "method Comparable.compareTo(other)"),
            ("U#add(Object)", "method List.add(e)"),
            ("U#compareTo(Object)", "unresolved"),
            ("G#compareTo(Object)", "method Comparable.compareTo(other)"),
            ("G#gone", "unresolved"),
            ("L#add(Object)", "method List.add(e)"),
            ("N#compareTo(Object)", "unknown"),
            ("#own(T)", "method A.own(t)"),
            ("#own(Comparable)", "method A.own(t)"),
            ("#own(String)", "unresolved"),
        ],
    );
}

/// An inner class takes the type variables of the class around it, each only
/// itself or its erasure.
#[test]
fn a_parameter_of_an_inner_class_can_be_a_variable_of_the_outer_one() {
    assert_named(
        r#"class A<X extends Number, Y> {
    class In {
        void m(X x) {} void a(Y[] y) {} void l(java.util.List<X> x) {} void both(Y y, X x) {}
        <Y> void own(Y y, X x) {}
        /** {@link #m(X)} {@link #m(Number)} {@link #m(Integer)} {@link #m(Y)} {@link #a(Y[])}
         * {@link #a(Object[])} {@link #a(X[])} {@link #a(String[])} {@link #l(java.util.List)}
         * {@link #l(java.util.List<X>)} {@link #l(java.util.List<Y>)} {@link #both(Y,X)}
         * {@link #both(X,Y)} {@link #both(Object,Number)} {@link #own(Y,X)}
         * {@link #own(Object,Number)} */
        int x;
        class Deep { /** {@link In#m(X)} {@link #m(X)} {@link In#m(Integer)} */ int y; }
    }
    /** {@link In#m(X)} {@link In#m(Number)} {@link In#m(Integer)} {@link In#a(Y[])} */
    int z;
}"#,
        &[
            ("#m(X)", "method A.In.m(x)"),
            ("#m(Number)", "method A.In.m(x)"),
            ("#m(Integer)", "unresolved"),
            ("#m(Y)", "unresolved"),
            ("#a(Y[])", "method A.In.a(y)"),
            ("#a(Object[])", "method A.In.a(y)"),
            ("#a(X[])", "unresolved"),
            ("#a(String[])", "unresolved"),
            ("#l(java.util.List)", "method A.In.l(x)"),
            ("#l(java.util.List<X>)", "method A.In.l(x)"),
            ("#l(java.util.List<Y>)", "unresolved"),
            ("#both(Y,X)", "method A.In.both(y,x)"),
            ("#both(X,Y)", "unresolved"),
            ("#both(Object,Number)", "method A.In.both(y,x)"),
            ("#own(Y,X)", "unresolved"),
            ("#own(Object,Number)", "method A.In.own(y,x)"),
            ("In#m(X)", "method A.In.m(x)"),
            ("#m(X)", "method A.In.m(x)"),
            ("In#m(Integer)", "unresolved"),
            ("In#m(X)", "method A.In.m(x)"),
            ("In#m(Number)", "method A.In.m(x)"),
            ("In#m(Integer)", "unresolved"),
            ("In#a(Y[])", "method A.In.a(y)"),
        ],
    );
}
