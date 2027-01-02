// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type arguments a source class gives its supertypes.

use vlie_declaration_index::{
    ClassViewKey, TypeDecl, declared_nested_type_id, kotlin_builtin_type_id, type_decl,
    type_decl_in,
};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_salsa::{Compilation, CompilationId, Db, DeclOrigin, FileCompilations, TestDb, TypeId};

use super::{compilation_id, show_args, source_decl, source_id};

const JAVA_TYPES: &str = "package p;
    public class Types {}
    interface Box<T> {}
    interface Other<T> {}
    class A {}
    class Out<O> { class In<I> { class Deep {} } static class Nest {} class Mid { class Low {} } }
    interface Pair<X, Y> {}";

const KOTLIN_TYPES: &str = "package p
    interface Box<T>
    interface Other<T>
    class A
    open class Out<O> { open inner class In<I>; class Nest }
    typealias Two<X> = Box<Box<X>>
    typealias Maybe = A?
    typealias Boxed<X> = Box<X>";

/// The arguments `class Sub<S, T>` gives the supertype it names with
/// `clause`.
fn arguments(java: bool, clause: &str) -> String {
    let mut db = TestDb::new();
    if java {
        db.add_java(JAVA_TYPES);
        db.add_java(&format!(
            "package p; class Sub<S, T> implements {clause} {{}}"
        ));
    } else {
        db.add_kotlin(KOTLIN_TYPES);
        db.add_kotlin(&format!("package p\nabstract class Sub<S, T> : {clause}"));
    }
    db.seal_workspace();
    let db = db.db();
    let decl = source_decl(db, "p", "Sub");
    show_args(db, &decl.supertype_type_args(db, source_id(db, "p", "Box")))
}

#[test]
fn a_java_argument_states_no_nullness() {
    for (argument, expected) in [
        ("T", "#1"),
        ("A", "p.A"),
        ("p.A", "p.A"),
        ("Gone", "<unresolved>"),
        ("?", "?"),
        ("? extends S", "? extends #0"),
        ("? super A", "? super p.A"),
        ("int[]", "int[]"),
        ("A[][]", "p.A[][]"),
        ("T[]", "#1[]"),
        ("Box<Other<?>>", "p.Box<p.Other<?>>"),
        ("Out<S>.In<T>", "p.Out<#0>~p.Out.In<#1>"),
        ("Out.In", "p.Out~p.Out.In"),
        ("Out.Nest", "p.Out.Nest"),
        ("p.Out<A>.In<A>", "p.Out<p.A>~p.Out.In<p.A>"),
    ] {
        assert_eq!(
            arguments(true, &format!("Box<{argument}>")),
            expected,
            "{argument}"
        );
    }
}

#[test]
fn a_kotlin_argument_states_its_nullness_at_every_depth() {
    for (argument, expected) in [
        ("T", "#1"),
        ("T?", "#1?"),
        ("T & Any", "#1!"),
        ("A", "p.A!"),
        ("A?", "p.A?"),
        ("*", "?"),
        ("out A", "? extends p.A!"),
        ("in A?", "? super p.A?"),
        ("Gone", "<unresolved>"),
        ("Box<A?>", "p.Box<p.A?>!"),
        ("Out<A>.In<T>", "p.Out<p.A!>~p.Out.In<#1>!"),
        ("Out.Nest", "p.Out.Nest!"),
        ("IntArray", "kotlin.IntArray!"),
        ("Array<A>", "kotlin.Array<p.A!>!"),
        // An alias stands for its type, whose `?` stays.
        ("Two<A>", "p.Box<p.Box<p.A!>!>!"),
        ("Maybe", "p.A?"),
        ("(A, S) -> A?", "(p.A!, #0) -> p.A?!"),
        ("((A) -> A)?", "(p.A!) -> p.A!?"),
        ("A.(T?) -> Unit", "p.A!.(#1?) -> kotlin.Unit!!"),
        ("suspend () -> A", "suspend () -> p.A!!"),
        ("context(A) (S) -> A", "(p.A!, #0) -> p.A!!"),
    ] {
        assert_eq!(
            arguments(false, &format!("Box<{argument}>")),
            expected,
            "{argument}"
        );
    }
}

#[test]
fn the_clause_that_names_the_supertype_gives_the_arguments() {
    assert_eq!(arguments(true, "Other<S>, Box<A>"), "p.A");
    assert_eq!(arguments(true, "Gone<S>, Box<A>"), "p.A");
    assert_eq!(arguments(true, "Box"), "", "a raw supertype");
    assert_eq!(arguments(true, "Other<Box<S>>"), "", "only an argument");
    assert_eq!(arguments(false, "Other<S>, Box<A>"), "p.A!");
    // An alias in the clause is read as the class it stands for.
    assert_eq!(arguments(false, "Boxed<A>"), "p.A!");
    assert_eq!(arguments(false, "Two<A>"), "p.Box<p.A!>!");
}

#[test]
fn a_function_supertype_is_the_function_class_of_its_arity() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nclass A\nabstract class Plain : (A, A) -> A?\nabstract class Later : suspend (A) -> A");
    db.seal_workspace();
    let db = db.db();
    let read = |class: &str, function: &str| {
        let id = kotlin_builtin_type_id(db, function).expect("a function class");
        show_args(db, &source_decl(db, "p", class).supertype_type_args(db, id))
    };
    assert_eq!(read("Plain", "Function2"), "p.A!, p.A!, p.A?");
    assert_eq!(read("Plain", "Function3"), "");
    assert_eq!(read("Later", "SuspendFunction1"), "p.A!, p.A!");
    assert_eq!(read("Later", "Function1"), "");
}

#[test]
fn an_enum_is_its_own_argument_to_the_enum_class_of_its_language() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Enum<E> {}");
    db.add_java("package p; enum J { A } class Plain {}");
    db.add_kotlin("package p\nenum class K { A }");
    db.seal_workspace();
    let db = db.db();
    let java = source_id(db, "java.lang", "Enum");
    let kotlin = kotlin_builtin_type_id(db, "Enum").expect("kotlin.Enum");
    let read =
        |class: &str, id| show_args(db, &source_decl(db, "p", class).supertype_type_args(db, id));
    assert_eq!(
        (read("J", java), read("J", kotlin)),
        ("p.J".into(), String::new())
    );
    assert_eq!(
        (read("K", java), read("K", kotlin)),
        (String::new(), "p.K".into())
    );
    assert_eq!(read("Plain", java), "");
}

fn of_nested<'db>(db: &'db dyn Db, outer: &str, path: &[&str]) -> TypeId<'db> {
    path.iter().fold(source_id(db, "p", outer), |id, name| {
        declared_nested_type_id(db, id, name).expect("a nested class")
    })
}

#[test]
fn a_parameter_of_an_enclosing_class_keeps_its_owner() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; interface Box<T> {}
         class J<O, N> { class Mid<M, N> { class Sub<S> implements Box<M> {}
             class Far implements Box<O> {} class Near implements Box<N> {} } }",
    );
    db.add_kotlin(
        "package p
         class K<O> { inner class In : Box<O>; class Nest : Box<O>; inner class Own<O> : Box<O> }",
    );
    db.seal_workspace();
    let db = db.db();
    let supertype = source_id(db, "p", "Box");
    let read = |outer: &str, path: &[&str]| {
        let decl = type_decl(db, of_nested(db, outer, path));
        show_args(db, &decl.supertype_type_args(db, supertype))
    };
    assert_eq!(read("J", &["Mid", "Sub"]), "p.J.Mid#0");
    assert_eq!(read("J", &["Mid", "Far"]), "p.J#0");
    assert_eq!(
        read("J", &["Mid", "Near"]),
        "p.J.Mid#1",
        "the nearest class wins"
    );
    assert_eq!(read("K", &["In"]), "p.K#0");
    assert_eq!(
        read("K", &["Own"]),
        "#0",
        "its own parameter hides the outer one"
    );
    // A Kotlin class that isn't `inner` can't name the outer parameter.
    assert_eq!(read("K", &["Nest"]), "<unresolved>");
}

#[test]
fn arguments_of_the_written_enclosing_types_are_listed_from_the_nearest_out() {
    let enclosing = |clause: &str, path: &[&str]| {
        let mut db = TestDb::new();
        db.add_java(JAVA_TYPES);
        db.add_java(&format!("package p; class Sub<S> extends {clause} {{}}"));
        db.seal_workspace();
        let db = db.db();
        let decl: std::sync::Arc<TypeDecl> = source_decl(db, "p", "Sub");
        decl.supertype_enclosing_type_args(db, of_nested(db, "Out", path))
            .iter()
            .map(|level| show_args(db, level))
            .collect::<Vec<_>>()
    };
    assert_eq!(enclosing("Out<A>.In<S>", &["In"]), ["p.A"]);
    assert_eq!(enclosing("p.Out<S>.In<A>", &["In"]), ["#0"]);
    assert_eq!(
        enclosing("Out<A>.In<S>.Deep", &["In", "Deep"]),
        ["#0", "p.A"]
    );
    // A level without parameters keeps its place.
    assert_eq!(enclosing("Out<A>.Mid.Low", &["Mid", "Low"]), ["", "p.A"]);
    let none: [&str; 0] = [];
    assert_eq!(enclosing("Out.In", &["In"]), none, "a raw type");
    assert_eq!(
        enclosing("Out<A>.In<S>", &[]),
        none,
        "the enclosing class itself"
    );
    assert_eq!(enclosing("Out<A>", &[]), none, "a top-level supertype");
    assert_eq!(enclosing("Out<A>.In<S>", &["Nest"]), none, "another class");
}

/// A shared file declares an `expect` class, and a class that names it in
/// each clause. The source set with the `actual` class reads that one.
#[test]
fn each_clause_names_the_class_its_reader_has() {
    let mut fixture = TestDb::new();
    let (_, shared) = fixture.add_kotlin(
        "package p
         expect class E
         interface Box<T>
         abstract class C<T : E> : Box<E>",
    );
    let (_, jvm) = fixture.add_kotlin("package p\nactual class E");
    fixture.seal_workspace();
    let source_set = |name: &str| CompilationId {
        name: name.into(),
        ..compilation_id("app")
    };
    let parts = [
        (shared, "common", vec![]),
        (jvm, "jvm", vec![source_set("common")]),
    ];
    let by_file = parts
        .iter()
        .map(|(file, name, _)| (*file, source_set(name)))
        .collect();
    let compilations = parts
        .iter()
        .map(|(_, name, refines)| {
            let compilation = Compilation {
                kmp_depends_on: refines.clone(),
                ..Compilation::default()
            };
            (source_set(name), compilation)
        })
        .collect();
    let table = FileCompilations::new(fixture.db(), by_file, compilations);
    fixture.db_mut().set_file_compilations(table);

    let db = fixture.db();
    let class = source_id(db, "p", "C");
    let supertype = source_id(db, "p", "Box");
    let origins = |file| {
        let decl = type_decl_in(db, ClassViewKey::of_file(db, file), class);
        let bound = decl.type_param_bounds(db, 0)[0].origin(db);
        let arguments = decl.supertype_type_args(db, supertype);
        let SupertypeTypeArg::Stated {
            nullable: false,
            ty,
        } = &arguments[0]
        else {
            panic!("{arguments:?}");
        };
        let SupertypeTypeArg::Concrete(argument, ..) = &**ty else {
            panic!("{ty:?}");
        };
        [bound, argument.origin(db)]
    };
    assert_eq!(
        origins(shared),
        [DeclOrigin::Source(shared), DeclOrigin::Source(shared)]
    );
    assert_eq!(
        origins(jvm),
        [DeclOrigin::Source(jvm), DeclOrigin::Source(jvm)]
    );
}

/// kotlinc compiles an enum class to a subclass of `java.lang.Enum`.
#[test]
fn a_kotlin_enum_extends_the_enum_class_of_its_reader() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Enum<E> {}");
    let (_, java) = db.add_java("package p; class J {}");
    let (_, kotlin) = db.add_kotlin("package p\nenum class K { A }");
    db.seal_workspace();
    let db = db.db();
    let of_java = source_id(db, "java.lang", "Enum");
    let of_kotlin = kotlin_builtin_type_id(db, "Enum").expect("kotlin.Enum");
    for (file, own, other) in [(java, of_java, of_kotlin), (kotlin, of_kotlin, of_java)] {
        let decl = type_decl_in(db, ClassViewKey::of_file(db, file), source_id(db, "p", "K"));
        assert_eq!(show_args(db, &decl.supertype_type_args(db, own)), "p.K");
        assert!(decl.supertype_type_args(db, other).is_empty());
    }
}
