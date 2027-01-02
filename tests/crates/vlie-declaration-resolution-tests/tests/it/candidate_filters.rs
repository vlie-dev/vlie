// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The filters that pick candidates by namespace and by what they declare,
//! the classes around a function, and the inheritance predicates.

use smallvec::SmallVec;
use vlie_declaration_resolution::resolve::member_closure::supertypes_of;
use vlie_declaration_resolution::resolve::member_shape::is_interface_type;
use vlie_declaration_resolution::resolve::shared::{
    filter_callable, filter_ns, filter_variables, is_extension_property, join_package,
    package_to_string,
};
use vlie_declaration_resolution::{
    Namespace, ResolvedName, enclosing_type_ids, is_inherited, is_inherited_by, without_functions,
};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::{Name, PackageName};
use vlie_salsa::{Language, TypeId};

use crate::member_support::{Sources, class_name, java, kotlin};

type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;

/// Every member of `owner`, as the candidates of a lookup.
fn members<'a>(sources: &'a Sources, owner: TypeId<'a>) -> Names<'a> {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(sources.db(), owner) {
        return (0..members.len() as u32)
            .map(|member_index| ResolvedName::Member {
                owner,
                member_index,
            })
            .collect();
    }
    vlie_declaration_index::type_decl(sources.db(), owner)
        .members(sources.db())
        .iter()
        .map(|member| ResolvedName::Member {
            owner,
            member_index: member.member_index,
        })
        .collect()
}

/// The same candidates, found through an extension receiver.
fn as_extensions<'db>(names: &Names<'db>) -> Names<'db> {
    names
        .iter()
        .map(|name| match *name {
            ResolvedName::Member {
                owner,
                member_index,
            } => ResolvedName::Extension {
                receiver: owner,
                member_index,
            },
            ref other => other.clone(),
        })
        .collect()
}

#[test]
fn a_call_keeps_methods_and_a_variable_lookup_the_rest() {
    let sources = Sources::new(&[
        java(
            "class A { class Before {} int x; void m() {} A(int a) {} } enum E { C; void n() {} } \
             class H { void h() { class L { int x; void m() {} } \
             new Object() { int x; void m() {} }; } }",
        ),
        kotlin("class K { typealias T = Int\nval p = 1\nfun f() {} }"),
    ]);
    let method = sources.body(0, 2, 0);
    // The reader is a file of the language of the class: a Java file reads a
    // Kotlin class by its JVM members.
    for (owner, from, callable, variables) in [
        (
            sources.class("A"),
            0,
            &["A.<init>(int)", "A.m()"][..],
            &["A.x"][..],
        ),
        (sources.class("E"), 0, &["E.n()"], &["E.C"]),
        (sources.class("K"), 1, &["K.f()"], &["K.p"]),
        (sources.local(method, 0), 0, &["L.m()"], &["L.x"]),
        (
            sources.anonymous(method, 0),
            0,
            &["anonymous.m()"],
            &["anonymous.x"],
        ),
    ] {
        let (db, from) = (sources.db(), sources.file(from));
        let all: Names<'_> = members(&sources, owner)
            .into_iter()
            .filter(|name| {
                let shown = sources.show([name.clone()]);
                callable
                    .iter()
                    .chain(variables)
                    .any(|known| shown == [*known])
            })
            .collect();
        for (prefix, all) in [("", all.clone()), ("receiver ", as_extensions(&all))] {
            let expect = |names: &[&str]| -> Vec<String> {
                names.iter().map(|name| format!("{prefix}{name}")).collect()
            };
            assert_eq!(
                sources.show_sorted(filter_callable(db, from, all.clone())),
                expect(callable)
            );
            assert_eq!(
                sources.show_sorted(filter_variables(db, from, all.clone())),
                expect(variables)
            );
            assert_eq!(
                sources.show_sorted(without_functions(db, from, all)),
                expect(variables)
            );
        }
    }
}

#[test]
fn a_candidate_that_is_no_member_has_one_side() {
    let sources = Sources::new(&[kotlin("class A\nfun f() {}")]);
    let (db, from) = (sources.db(), sources.file(0));
    let function = ResolvedName::TopLevelFn {
        file: from,
        item_index: 1,
    };
    let property = ResolvedName::ScriptProperty {
        file: from,
        item_index: 1,
    };
    let class = ResolvedName::Type(sources.class("A"));
    let package = ResolvedName::Package(PackageName(Box::new([Name::new("p")])));
    // The candidate, and whether a call, a Java variable lookup, a Kotlin
    // read, the value namespace and the type namespace keep it.
    for (name, expected) in [
        (function, [true, true, false, true, false]),
        (property, [false, true, true, true, false]),
        (class, [false, true, true, false, true]),
        (package, [false, true, true, false, true]),
        (ResolvedName::Error, [true; 5]),
    ] {
        let one = || -> Names<'_> { SmallVec::from_iter([name.clone()]) };
        let kept = [
            filter_callable(db, from, one()),
            filter_variables(db, from, one()),
            without_functions(db, from, one()),
            filter_ns(one(), Namespace::Value),
            filter_ns(one(), Namespace::Type),
        ]
        .map(|kept| !kept.is_empty());
        assert_eq!(kept, expected, "{name:?}");
        assert_eq!(filter_ns(one(), Namespace::Both), one(), "{name:?}");
        assert!(!is_extension_property(db, from, &name), "{name:?}");
    }
}

#[test]
fn an_extension_property_has_a_receiver() {
    let sources = Sources::new(&[kotlin(
        "val Int.top: Int get() = 1\nval plain = 1\n\
         class A { val Int.e: Int get() = 1\nval p = 1\nfun Int.f() {} }\n\
         class H { fun m() { class L { val Int.e: Int get() = 1\nval p = 1 } } }",
    )]);
    let (db, from) = (sources.db(), sources.file(0));
    let facade = vlie_declaration_index::source_facade(db, sources.files[0]).expect("a facade");
    let local = sources.local(sources.body(0, 3, 0), 0);
    for (owner, expected) in [
        (facade, &["File0Kt.Int.top"][..]),
        (sources.class("A"), &["A.Int.e"]),
        (local, &["L.Int.e"]),
    ] {
        let extensions = members(&sources, owner)
            .into_iter()
            .filter(|name| is_extension_property(db, from, name));
        let shown: Vec<_> = extensions
            .clone()
            .filter_map(|name| match name {
                ResolvedName::Member { member_index, .. } => Some(member_index),
                _ => None,
            })
            .collect();
        assert_eq!(shown, [0], "{expected:?}");
        for name in as_extensions(&extensions.collect()) {
            assert!(is_extension_property(db, from, &name));
        }
    }
}

#[test]
fn a_package_joins_its_segments_with_dots() {
    for (segments, expected) in [
        (&[][..], ""),
        (&["p"], "p"),
        (&["p", "q"], "p.q"),
        (&["a", "bc", "def"], "a.bc.def"),
    ] {
        let package = PackageName(segments.iter().map(|segment| Name::new(*segment)).collect());
        assert_eq!(join_package(&package), expected);
        assert_eq!(package_to_string(&Some(package)), expected);
    }
    assert_eq!(package_to_string(&None), "");
}

#[test]
fn a_function_is_inside_its_classes_innermost_first() {
    let sources = Sources::new(&[
        java(
            "package p; class A { class B { interface C { void m(); } void m() {} } void m() {} }",
        ),
        kotlin("package p\nfun top() {}\nclass K { companion object { fun m() {} } }"),
    ]);
    let db = sources.db();
    let at = |file: usize, top_level, nesting: &[u32], member| {
        let loc = ItemLoc {
            top_level,
            nesting: nesting.into(),
        };
        enclosing_type_ids(
            db,
            FunctionLoc::of_member(db, sources.file(file), loc, member),
        )
        .into_iter()
        .map(|class| class_name(db, class))
        .collect::<Vec<_>>()
    };
    assert_eq!(at(0, 0, &[], 1), ["p/A"]);
    assert_eq!(at(0, 0, &[0], 1), ["p/A.B", "p/A"]);
    assert_eq!(at(0, 0, &[0, 0], 0), ["p/A.B.C", "p/A.B", "p/A"]);
    assert_eq!(at(1, 1, &[0], 0), ["p/K.Companion", "p/K"]);
    assert!(at(1, 0, &[], 0).is_empty(), "a top-level function");
    assert!(at(1, 9, &[], 0).is_empty(), "no such item");
    let absent = vlie_core::FileId::new(77);
    let function = FunctionLoc::of_member(db, absent, ItemLoc::top_level(0), 0);
    assert!(enclosing_type_ids(db, function).is_empty(), "no such file");
}

#[test]
fn a_subtype_inherits_all_but_static_interface_methods() {
    // JLS 8.4.8, 9.2, 9.4.1.
    let sources = Sources::new(&[java(
        "class C { public void open() {} protected void guarded() {} void near() {} \
         public static void shared() {} public static int field; public int value; } \
         interface I { void m(); static void s() {} int F = 1; } \
         interface Sub extends I {} class Impl extends C implements I {} @interface A {}",
    )]);
    let db = sources.db();
    // The member, whether its type passes it on, and whether `Sub`, `A` and
    // `Impl` inherit it.
    for (owner, name, passed_on, to_interface, to_class) in [
        ("C", "open", true, true, true),
        ("C", "guarded", true, false, true),
        ("C", "near", true, false, true),
        ("C", "shared", true, false, true),
        ("C", "field", true, false, true),
        ("C", "value", true, true, true),
        ("I", "m", true, true, true),
        ("I", "s", false, false, false),
        ("I", "F", true, true, true),
    ] {
        let owner = sources.class(owner);
        let decl = vlie_declaration_index::type_decl(db, owner);
        let members = decl.members(db);
        let member = members
            .iter()
            .find(|member| member.name.as_str() == name)
            .expect("a member");
        assert_eq!(is_inherited(db, owner, member), passed_on, "{name}");
        for (subtype, expected) in [
            ("Sub", to_interface),
            ("A", to_interface),
            ("Impl", to_class),
        ] {
            let subtype = sources.class(subtype);
            assert_eq!(
                is_inherited_by(db, subtype, owner, member),
                expected,
                "{name} to {subtype:?}"
            );
        }
    }
}

#[test]
fn an_interface_is_told_from_a_class_in_every_place() {
    let sources = Sources::new(&[
        java(
            "class C { void m() { interface I {} record R() {} class L {} new Object() {}; } } \
             interface I {} @interface A {} enum E {}",
        ),
        kotlin("fun interface F { fun f() }\nobject O"),
    ]);
    let method = sources.body(0, 0, 0);
    for (class, expected) in [
        (sources.class("C"), false),
        (sources.class("I"), true),
        (sources.class("A"), true),
        (sources.class("E"), false),
        (sources.class("F"), true),
        (sources.class("O"), false),
        (sources.local(method, 0), true),
        (sources.local(method, 1), false),
        (sources.local(method, 2), false),
        (sources.anonymous(method, 0), false),
    ] {
        assert_eq!(
            is_interface_type(sources.db(), class),
            expected,
            "{}",
            class_name(sources.db(), class)
        );
    }
}

#[test]
fn supertypes_list_the_kotlin_side_then_interfaces_then_the_class() {
    let sources = Sources::new(&[
        java("package java.util; public interface Collection<E> {}"),
        java("package java.util; public interface List<E> extends Collection<E> {}"),
        java(
            "class B {} interface I {} class S extends B implements I { void m() { class L extends B implements I {} } }",
        ),
        kotlin("class K : B(), I"),
        kotlin("package kotlin.collections\ninterface MutableList<E>"),
    ]);
    let db = sources.db();
    let listed = |class, file| {
        supertypes_of(db, sources.file(file), class)
            .into_iter()
            .map(|class| class_name(db, class))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(sources.class("S"), 2), ["I", "B"]);
    assert_eq!(listed(sources.class("K"), 3), ["I", "B"]);
    let mut local = listed(sources.local(sources.body(2, 2, 0), 0), 2);
    local.sort();
    assert_eq!(local, ["B", "I"]);
    let list = sources.class("java.util/List");
    let to_java = listed(list, 2);
    assert!(
        !to_java.iter().any(|class| class.starts_with("kotlin")),
        "{to_java:?}"
    );
    assert_eq!(
        listed(list, 3).first().map(String::as_str),
        Some("kotlin.collections/MutableList")
    );
    assert_eq!(sources.files[3].language(db), Language::Kotlin);
}
