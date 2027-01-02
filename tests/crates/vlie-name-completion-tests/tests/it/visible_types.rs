// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types a scope lists from its package and the implicit imports.

use std::sync::Arc;

use vlie_hir_queries::function_body;
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_resolution::{Namespace, ResolvedName, file_import_map, resolve_name_in_class};
use vlie_salsa::{DeclOrigin, Language, TestDb, TypeId};

use crate::common::{func_loc, named_here, single, visible_here, visible_names_at};

#[test]
fn visible_names_includes_same_package_types() {
    let mut db = TestDb::new();
    db.add_java("package com.example; public class Foo {}");
    let (sf, _) = db.add_java("package com.example; class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from same package, got {names:?}"
    );
    assert!(
        names.contains(&"Bar"),
        "expected Bar from same package, got {names:?}"
    );
}

#[test]
fn visible_names_includes_default_package_types() {
    // Regression for #258: no `package` declaration means
    // `file_import_map.package` is `None`. Completion's same-package
    // layer must still fall back to the empty default-package string
    // instead of skipping same-file siblings entirely.
    let mut db = TestDb::new();
    db.add_java("public class Foo {}");
    let (sf, _) = db.add_java("class Bar { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"Foo"),
        "expected Foo from the default package, got {names:?}"
    );
    assert!(
        names.contains(&"Bar"),
        "expected Bar from the default package, got {names:?}"
    );
}

#[test]
fn kotlin_lists_no_file_facade_as_a_type_and_java_does() {
    // A Kotlin file facade is a class only to Java (REQ-9913).
    let mut db = TestDb::new();
    let (kotlin, _) = db.add_kotlin("package p\nfun util() {}\nclass K { fun m() {} }");
    let (java, _) = db.add_java("package p; class J { void m() {} }");
    db.seal_workspace();
    let facade = |db: &TestDb, sf| {
        let func = func_loc(db, sf, 0);
        let bws = function_body(db.db(), func);
        visible_names_at(db.db(), func, bws.scopes.root, Namespace::Type, None)
            .into_iter()
            .filter(|c| match c.kind {
                CompletionCandidateKind::Type(t) => {
                    vlie_declaration_index::type_decl(db.db(), t).is_kotlin_file_facade(db.db())
                }
                _ => false,
            })
            .count()
    };
    assert_eq!(facade(&db, java), 1, "Java sees the facade");
    assert_eq!(facade(&db, kotlin), 0, "Kotlin doesn't");
}

#[test]
fn kotlin_visible_types_list_builtins_ahead_of_default_imports() {
    // A builtin needs no class file, and `java.lang.String` is imported by
    // default after `kotlin.*`, so it must not claim `String`.
    let jdk = vlie_binary_archives::jdk_jar_entry();
    let mut db = TestDb::new();
    if let Some(jdk) = jdk {
        let cp = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(std::slice::from_ref(jdk)));
        db.db_mut().set_classpath(cp);
    }
    let sf = db.add_kotlin("fun f() {}").0;
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let scope = function_body(db.db(), func).scopes.root;
    for name in ["String", "Int", "List"] {
        let visible = visible_names_at(db.db(), func, scope, Namespace::Type, Some(name));
        let types: Vec<_> = visible.iter().filter(|c| c.name == name).collect();
        let [candidate] = types.as_slice() else {
            panic!("{name}: {visible:?}")
        };
        let CompletionCandidateKind::Type(t) = candidate.kind else {
            panic!("{name}: {visible:?}")
        };
        assert_eq!(
            Some(t),
            vlie_declaration_index::kotlin_builtin_type_id(db.db(), name),
            "{name}"
        );
        assert!(
            t.fqn(db.db()).package.starts_with("kotlin"),
            "{name}: {:?}",
            t.fqn(db.db())
        );
    }
    if jdk.is_none() {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
    }
}

/// The class `name` names in `file`, by name resolution and by completion,
/// which must agree.
fn resolved_and_offered_type<'db>(
    db: &'db TestDb,
    file: vlie_salsa::SourceFile,
    name: &str,
) -> Option<TypeId<'db>> {
    let func = func_loc(db, file, 0);
    let scope = function_body(db.db(), func).scopes.root;
    let map = file_import_map(db.db(), file);
    let id = file.file_id(db.db());
    let resolved = resolve_name_in_class(db.db(), &map, id, &[], name, Namespace::Type);
    let offered: Vec<_> = visible_names_at(db.db(), func, scope, Namespace::Type, Some(name))
        .into_iter()
        .filter(|candidate| candidate.name == name)
        .map(|candidate| candidate.kind)
        .collect();
    let [ResolvedName::Type(class)] = resolved.as_slice() else {
        panic!("{name}: {resolved:?}")
    };
    assert_eq!(offered, [CompletionCandidateKind::Type(*class)], "{name}");
    Some(*class)
}

#[test]
fn kotlin_modeled_default_named_imports_outrank_a_star_import() {
    // No standard library declares the builtins.
    let mut db = TestDb::new();
    let q = db
        .add_kotlin("package q\ninterface List\ninterface Sequence")
        .0;
    let file = db.add_kotlin("import q.*\nfun f() {}").0;
    db.seal_workspace();
    assert_eq!(
        resolved_and_offered_type(&db, file, "List"),
        vlie_declaration_index::kotlin_builtin_type_id(db.db(), "List")
    );
    // A builtin no default import names loses to the star import.
    let sequence = resolved_and_offered_type(&db, file, "Sequence").unwrap();
    assert_eq!(
        sequence.origin(db.db()),
        DeclOrigin::Source(q.file_id(db.db()))
    );
}

#[test]
fn kotlin_default_named_imports_bring_in_only_visible_declarations() {
    let mut db = TestDb::new();
    let q = db.add_kotlin("package q\ninterface List\ninterface Set").0;
    let builtins = db
        .add_kotlin("package kotlin.collections\ninterface List\nprivate interface Set")
        .0;
    let file = db.add_kotlin("import q.*\nfun f() {}").0;
    db.seal_workspace();
    for (name, declaring) in [("List", builtins), ("Set", q)] {
        let class = resolved_and_offered_type(&db, file, name).unwrap();
        assert_eq!(
            class.origin(db.db()),
            DeclOrigin::Source(declaring.file_id(db.db())),
            "{name}"
        );
    }
}

/// JLS 6.3, 6.4.1, 8.5: a class body has the member types of its class, own
/// and inherited, then those of the classes around it, then the package's.
#[test]
fn a_java_body_lists_the_member_types_around_it() {
    for (case, source, expected) in [
        (
            "own, inherited and outer",
            "class O { class X {} class B { class Y {} class Z {} } \
             class A extends B { class Z {} void f() { here(); } } }",
            &[
                "type O.A.Z",
                "type O.B.Y",
                "type O.A",
                "type O.B",
                "type O.X",
                "type O",
            ][..],
        ),
        (
            "a private one of a superclass",
            "class B { private class P {} class Y {} } class A extends B { void f() { here(); } }",
            &["type B.Y", "type A", "type B"],
        ),
        (
            "one name from two interfaces",
            "interface I { class T {} } interface J { class T {} } \
             class A implements I, J { void f() { here(); } }",
            &["type A", "type I", "type J"],
        ),
        (
            "one that hides a class of the package",
            "class T {} class A { class T {} void f() { here(); } }",
            &["type A.T", "type A"],
        ),
    ] {
        let (db, sf) = single(Language::Java, source);
        let mut found = visible_here(&db, sf, Namespace::Type);
        // The package's own classes have no order of their own.
        let package = found
            .iter()
            .position(|name| !name.contains('.'))
            .unwrap_or(found.len());
        found[package..].sort_unstable();
        assert_eq!(found, expected, "{case}");
    }
}

/// A Kotlin class body has the nested classes of its class and superclasses,
/// and none of an interface.
#[test]
fn a_kotlin_body_lists_the_nested_classes_of_its_superclasses() {
    for (case, source, expected) in [
        (
            "own and a superclass's",
            "open class B { class Y; private class P }\n\
             class A : B() { class Z; fun f() { here() } }",
            &["type A.Z", "type B.Y", "type A", "type B"][..],
        ),
        (
            "an interface's",
            "interface I { class Y }\nclass A : I { fun f() { here() } }",
            &["type A", "type I"],
        ),
        (
            "a class in a body and its member class",
            "class O { class X; fun m() { class L { inner class M { fun f() { here() } } } } }",
            &["type L.M", "type O.X", "type O"],
        ),
        (
            "an outer class's, from a class that isn't inner",
            "class O { class X; class N { fun f() { here() } } }",
            &["type O.N", "type O.X", "type O"],
        ),
    ] {
        let (db, sf) = single(Language::Kotlin, source);
        let own: Vec<_> = visible_here(&db, sf, Namespace::Type)
            .into_iter()
            .filter(|name| !name.starts_with("type kotlin."))
            .collect();
        let (members, mut package): (Vec<_>, Vec<_>) =
            own.into_iter().partition(|name| name.contains('.'));
        package.sort_unstable();
        assert_eq!([members, package].concat(), expected, "{case}");
    }
}

/// A class and a variable of one name are both in scope, so the list of both
/// namespaces has the first of them and each namespace's own list has its own.
#[test]
fn each_namespace_lists_its_own_declaration_of_a_shared_name() {
    let (db, sf) = single(
        Language::Java,
        "class A { int T; class T {} void f() { here(); } }",
    );
    for (ns, expected) in [
        (Namespace::Value, "A.T"),
        (Namespace::Type, "type A.T"),
        (Namespace::Both, "A.T"),
    ] {
        assert_eq!(named_here(&db, sf, ns, &["T"]), [expected], "{ns:?}");
    }
}

#[test]
fn kotlin_nested_typealias_is_a_visible_classifier() {
    let (mut db, sf) = single(
        Language::Kotlin,
        "package p\nclass Target\nopen class Parent { private typealias Hidden = Target; typealias Inherited = Target }\nclass Holder : Parent() { typealias Nested = Target; companion object { typealias FromCompanion = Target }; fun f() { here() } }",
    );
    crate::common::set_kotlin_api(&mut db, &[sf], "2.2");
    for alias in ["Nested", "Inherited", "FromCompanion"] {
        assert_eq!(
            named_here(&db, sf, Namespace::Type, &[alias]),
            ["type p.Target"],
            "{alias}"
        );
    }
    assert!(named_here(&db, sf, Namespace::Type, &["Hidden"]).is_empty());
}

#[test]
fn kotlin_outer_classifier_precedes_a_file_alias_in_completion() {
    let (db, sf) = single(
        Language::Kotlin,
        "package p\nclass A\ntypealias Clash = A\nclass Outer { class Clash; inner class Inner { fun f() { here() } } }",
    );
    assert_eq!(
        named_here(&db, sf, Namespace::Type, &["Clash"]),
        ["type p.Outer.Clash"]
    );
}
