// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin builtins Vlie models for a project without a standard library.

use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, TypeDecl, is_kotlin_builtin, kotlin_builtin_names, kotlin_builtin_type_id,
    kotlin_builtin_type_id_from, kotlin_builtin_type_id_in_view, type_decl,
};
use vlie_declaration_types::{CompanionFact, DeclKind};
use vlie_item_tree::item_tree::{Modifiers, Variance, Visibility};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb};

use super::{Library, compilation_id, named, show_args, shown, stub};

fn builtin(db: &dyn Db, name: &str) -> Arc<TypeDecl> {
    let id = kotlin_builtin_type_id(db, name).unwrap_or_else(|| panic!("no builtin {name}"));
    type_decl(db, id)
}

/// The supertypes of the builtin `name` with the arguments it gives each.
fn supertypes(db: &dyn Db, name: &str) -> Vec<String> {
    let decl = builtin(db, name);
    let found = decl.binary_supertypes(db).expect("a modeled class");
    assert!(found.complete, "{name}");
    found
        .superclass
        .into_iter()
        .chain(found.interfaces.iter().copied())
        .map(|id| {
            let arguments = show_args(db, &decl.supertype_type_args(db, id));
            let class = named(db, [id]).remove(0);
            if arguments.is_empty() {
                class
            } else {
                format!("{class}<{arguments}>")
            }
        })
        .collect()
}

#[test]
fn a_builtin_has_the_supertypes_kotlin_declares() {
    let db = TestDb::new();
    let db = db.db();
    let any = "kotlin.Any";
    for (name, expected) in [
        ("Any", &[][..]),
        ("Unit", &[any]),
        ("Throwable", &[any]),
        ("Int", &["kotlin.Number", "kotlin.Comparable<kotlin.Int!>"]),
        (
            "Double",
            &["kotlin.Number", "kotlin.Comparable<kotlin.Double!>"],
        ),
        // `Char` and `Boolean` are no numbers.
        ("Char", &[any, "kotlin.Comparable<kotlin.Char!>"]),
        ("Boolean", &[any, "kotlin.Comparable<kotlin.Boolean!>"]),
        ("UInt", &[any, "kotlin.Comparable<kotlin.UInt!>"]),
        (
            "String",
            &[
                any,
                "kotlin.Comparable<kotlin.String!>",
                "kotlin.CharSequence",
            ],
        ),
        ("Enum", &[any, "kotlin.Comparable<#0>"]),
        ("IntArray", &[any]),
        (
            "UIntArray",
            &[any, "kotlin.collections.Collection<kotlin.UInt!>"],
        ),
        (
            "UByteArray",
            &[any, "kotlin.collections.Collection<kotlin.UByte!>"],
        ),
        ("MutableMap", &[any, "kotlin.collections.Map<#0, #1>"]),
        (
            "MutableListIterator",
            &[
                any,
                "kotlin.collections.ListIterator<#0>",
                "kotlin.collections.MutableIterator<#0>",
            ],
        ),
        ("Function0", &[any, "kotlin.Function<#0>"]),
        ("Function22", &[any, "kotlin.Function<#22>"]),
        ("SuspendFunction1", &[any, "kotlin.Function<#1>"]),
    ] {
        assert_eq!(supertypes(db, name), expected, "{name}");
    }
}

#[test]
fn a_builtin_has_the_kind_and_modality_kotlin_declares() {
    let db = TestDb::new();
    let db = db.db();
    for (name, kind, modifiers) in [
        ("Any", DeclKind::Class, Modifiers::OPEN),
        ("Annotation", DeclKind::Interface, Modifiers::EMPTY),
        ("Enum", DeclKind::Class, Modifiers::ABSTRACT),
        ("Unit", DeclKind::Object, Modifiers::EMPTY),
        ("Nothing", DeclKind::Class, Modifiers::EMPTY),
        ("UInt", DeclKind::ValueClass, Modifiers::EMPTY),
        ("UIntArray", DeclKind::ValueClass, Modifiers::EMPTY),
        ("Int", DeclKind::Class, Modifiers::EMPTY),
        ("Map", DeclKind::Interface, Modifiers::EMPTY),
        ("Function3", DeclKind::Interface, Modifiers::EMPTY),
    ] {
        let decl = builtin(db, name);
        assert_eq!(
            (decl.kind(db), decl.modifiers(db)),
            (kind, modifiers),
            "{name}"
        );
        assert_eq!(decl.visibility(db), Visibility::Public);
        assert_eq!(decl.origin(), DeclOrigin::Error);
        assert!(decl.nested_types(db).is_empty() && decl.annotations(db).is_empty());
        assert!(decl.source_location(db).is_none());
    }
}

#[test]
fn a_builtin_has_the_type_parameters_kotlin_declares() {
    use Variance::{Contravariant, Covariant, Invariant};
    let db = TestDb::new();
    let db = db.db();
    for (name, expected) in [
        ("Int", &[][..]),
        ("Array", &[Invariant]),
        ("Enum", &[Invariant]),
        ("Map", &[Invariant, Covariant]),
        ("MutableMap", &[Invariant, Invariant]),
        ("Function0", &[Covariant]),
        ("Function1", &[Contravariant, Covariant]),
        ("SuspendFunction1", &[Contravariant, Covariant]),
    ] {
        let parameters = builtin(db, name).type_params(db);
        let variances: Vec<_> = parameters.iter().map(|p| p.variance).collect();
        assert_eq!(variances, expected, "{name}");
    }
    assert_eq!(builtin(db, "Function22").type_params(db).len(), 23);

    // `Enum<E : Enum<E>>` is the one with a bound.
    let bounded = builtin(db, "Enum");
    let bounds = bounded.type_params(db)[0].bounds.clone();
    assert_eq!(shown(&bounds), ["kotlin.Enum<T0>!"]);
    let ids = bounded.type_param_bounds(db, 0);
    assert_eq!(named(db, ids.iter().copied()), ["kotlin.Enum"]);
    assert!(bounded.type_param_bounds(db, 1).is_empty());
    assert!(builtin(db, "List").type_param_bounds(db, 0).is_empty());
}

#[test]
fn the_written_supertypes_name_the_package_of_each_class() {
    let db = TestDb::new();
    let decl = builtin(db.db(), "MutableList");
    let superclass = decl.superclass().expect("Any");
    assert_eq!(shown(&[superclass]), ["kotlin.Any"]);
    assert_eq!(
        shown(&decl.interfaces()),
        [
            "kotlin.collections.List",
            "kotlin.collections.MutableCollection"
        ]
    );
    assert!(builtin(db.db(), "Any").superclass().is_none());
}

#[test]
fn a_builtin_companion_is_known_to_be_there_or_not() {
    let db = TestDb::new();
    let db = db.db();
    for (name, declared) in [
        ("Int", true),
        ("Char", true),
        ("Boolean", true),
        ("String", true),
        ("Enum", true),
        ("UShort", true),
        ("Any", false),
        ("Unit", false),
        ("Number", false),
        ("UIntArray", false),
        ("List", false),
    ] {
        match builtin(db, name).companion_fact(db) {
            CompanionFact::Declared(companion) => {
                assert!(declared, "{name}");
                assert_eq!(companion.as_str(), "Companion");
            }
            CompanionFact::Absent => assert!(!declared, "{name}"),
            CompanionFact::Unknown => panic!("{name} is fully known"),
        }
    }
}

#[test]
fn a_name_is_a_builtin_in_its_own_package_alone() {
    let db = TestDb::new();
    let db = db.db();
    for name in [
        "Function23",
        "Function",
        "Function01",
        "Int2",
        "Foo",
        "",
        "SuspendFunction23",
    ] {
        let expected = name == "Function";
        assert_eq!(
            kotlin_builtin_type_id(db, name).is_some(),
            expected,
            "{name:?}"
        );
    }
    for (package, path, expected) in [
        ("kotlin", &["Function2"][..], true),
        ("kotlin.coroutines", &["Function2"], false),
        ("kotlin.coroutines", &["SuspendFunction2"], true),
        ("kotlin", &["SuspendFunction2"], false),
        ("kotlin.sequences", &["Sequence"], true),
        ("kotlin", &["Int", "Companion"], false),
        ("kotlin", &["Companion", "Int"], false),
        ("", &["Int"], false),
        ("kotlin", &[], false),
    ] {
        let fqn = FqName::from_segments(package, path);
        assert_eq!(is_kotlin_builtin(&fqn), expected, "{package} {path:?}");
    }
    // Source writes a function type, never `Function1`.
    let names: Vec<_> = kotlin_builtin_names().collect();
    assert!(names.contains(&"Int") && names.contains(&"MutableMap"));
    assert!(names.contains(&"Function") && !names.contains(&"Function1"));
}

#[test]
fn a_declared_builtin_comes_before_the_modeled_one() {
    let mut library = Library::new(vec![vec![stub("kotlin.Int")], vec![stub("p.C")]]);
    let (kotlin, java) = (library.kotlin, library.java);
    library.compile(&[(kotlin, "with", &[0]), (java, "without", &[1])]);
    let db = library.db();
    let origin = |id: Option<vlie_salsa::TypeId<'_>>| id.expect("Int").origin(db);
    assert_eq!(
        origin(kotlin_builtin_type_id(db, "Int")),
        DeclOrigin::Bytecode
    );
    assert_eq!(
        origin(kotlin_builtin_type_id(db, "Long")),
        DeclOrigin::Error
    );
    for (module, file, expected) in [
        ("with", kotlin, DeclOrigin::Bytecode),
        ("without", java, DeclOrigin::Error),
    ] {
        let view = ClassViewKey::of_compilation(db, compilation_id(module));
        assert_eq!(
            origin(kotlin_builtin_type_id_in_view(db, view, "Int")),
            expected,
            "{module}"
        );
        assert_eq!(
            origin(kotlin_builtin_type_id_from(db, file, "Int")),
            expected,
            "{module}"
        );
        assert_eq!(kotlin_builtin_type_id_in_view(db, view, "Foo"), None);
        assert_eq!(kotlin_builtin_type_id_from(db, file, "Foo"), None);
    }
}

#[test]
fn a_modeled_class_resolves_its_supertypes_for_its_reader() {
    let mut library = Library::new(vec![vec![stub("kotlin.Number")], vec![stub("p.C")]]);
    let (kotlin, java) = (library.kotlin, library.java);
    library.compile(&[(kotlin, "with", &[0]), (java, "without", &[1])]);
    let db = library.db();
    let int = builtin(db, "Int");
    for (module, expected) in [
        ("with", DeclOrigin::Bytecode),
        ("without", DeclOrigin::Error),
    ] {
        let view = ClassViewKey::of_compilation(db, compilation_id(module))
            .compilation_view(db)
            .expect("a compilation");
        let read = int.with_compilation(view.clone());
        assert!(!Arc::ptr_eq(&int, &read));
        assert!(Arc::ptr_eq(&read, &read.with_compilation(view)));
        let number = read.binary_supertypes(db).expect("modeled").superclass;
        assert_eq!(number.expect("Number").origin(db), expected, "{module}");
    }
}

#[test]
fn the_sources_of_the_standard_library_declare_the_builtins() {
    let mut db = TestDb::new();
    let (_, from) = db.add_kotlin("package kotlin\nclass Int\nclass Foo");
    db.seal_workspace();
    let db = db.db();
    let id = kotlin_builtin_type_id_from(db, from, "Int").expect("Int");
    assert_eq!(id.origin(db), DeclOrigin::Source(from));
    let id = kotlin_builtin_type_id_from(db, from, "Long").expect("Long");
    assert_eq!(id.origin(db), DeclOrigin::Error);
    assert_eq!(
        kotlin_builtin_type_id_from(db, from, "Foo"),
        None,
        "no builtin"
    );
    // Without a file that looks, the classpath alone is asked.
    let id = kotlin_builtin_type_id(db, "Int").expect("Int");
    assert_eq!(id.origin(db), DeclOrigin::Error);
}
