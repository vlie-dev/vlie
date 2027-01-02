// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a resolved member is, and where its source and its body are.

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_index::source_facade;
use vlie_hir_queries::MemberId;
use vlie_hir_queries::inner_class_type_id;
use vlie_inference_context::utils::called_member;
use vlie_inference_context::utils::is_class_static_value;
use vlie_inference_context::utils::member_function;
use vlie_inference_context::utils::member_is_value;
use vlie_inference_context::utils::source_function;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_salsa::FileId;
use vlie_salsa::FqName;
use vlie_salsa::TypeId;

use super::anonymous_method;
use super::class;
use super::local_method;
use super::member;
use super::missing_class;
use super::nested_member;
use crate::support::context;
use crate::support::java;
use crate::support::kotlin;

/// Whether each member of a class is a static value and whether it is a value.
type Kinds = &'static [(bool, bool)];

const STATIC_VALUE: (bool, bool) = (true, true);
const INSTANCE_VALUE: (bool, bool) = (false, true);
/// An enum constant is a static value and no field of its own.
const CONSTANT: (bool, bool) = (true, false);
const OTHER: (bool, bool) = (false, false);

#[test]
fn a_java_field_is_static_as_written_or_as_an_interface_makes_it() {
    let (db, file) = java(
        "class Plain {
             static int shared;
             int own;
             static void method() {}
             void instance() {}
             static class Nested {}
         }
         interface Constants { int ONE = 1; void method(); }
         enum Color { RED; static int shared; int own; }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let cases: [(&str, Kinds); 3] = [
        (
            "Plain",
            &[STATIC_VALUE, INSTANCE_VALUE, OTHER, OTHER, OTHER],
        ),
        ("Constants", &[STATIC_VALUE, OTHER]),
        ("Color", &[CONSTANT, STATIC_VALUE, INSTANCE_VALUE]),
    ];
    for (name, kinds) in cases {
        let owner = class(db, file, &[name]);
        for (index, expected) in (0..).zip(kinds.iter().chain([&OTHER])) {
            let given = (
                is_class_static_value(&ctx, owner, index),
                member_is_value(&ctx, owner, index),
            );
            assert_eq!(given, *expected, "{name} {index}");
        }
    }
}

/// An object's property has a static field on the JVM and is still a value of
/// the object in Kotlin.
#[test]
fn a_kotlin_property_is_a_value_of_its_object_and_never_static() {
    let (db, file) = kotlin(
        "class Plain {
             val property = 1
             fun method() {}
             companion object { val shared = 1 }
         }
         object Single { val property = 1; fun method() {} }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let cases: [(&[&str], Kinds); 3] = [
        (&["Plain"], &[INSTANCE_VALUE, OTHER, OTHER]),
        (&["Plain", "Companion"], &[INSTANCE_VALUE]),
        (&["Single"], &[INSTANCE_VALUE, OTHER]),
    ];
    for (path, kinds) in cases {
        let owner = class(db, file, path);
        for (index, expected) in (0..).zip(kinds) {
            let given = (
                is_class_static_value(&ctx, owner, index),
                member_is_value(&ctx, owner, index),
            );
            assert_eq!(given, *expected, "{path:?} {index}");
        }
    }
}

#[test]
fn a_member_of_a_class_in_a_java_body_is_what_its_declaration_says() {
    let (db, file) = java(
        "class Host {
             void m() {
                 new Object() { static int shared; int own; void method() {} };
                 class Local { static int shared; int own; void method() {} }
                 enum Color { RED; static int shared; void method() {} }
                 interface Constants { int ONE = 1; default void method() {} }
             }
         }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let host = member(db, file, 0, 0);
    let plain: Kinds = &[STATIC_VALUE, INSTANCE_VALUE, OTHER, OTHER];
    for (function, kinds) in [
        (anonymous_method(db, host, 0), plain),
        (local_method(db, host, 0), plain),
        (
            super::second_local_method(db, host, 0),
            &[CONSTANT, STATIC_VALUE, OTHER, OTHER],
        ),
        (
            super::inner(db, host, vlie_hir_queries::InnerClass::Local(2), 0),
            &[STATIC_VALUE, OTHER, OTHER],
        ),
    ] {
        let owner = inner_class_type_id(db, function).expect("a class in a body");
        for (index, expected) in (0..).zip(kinds) {
            let given = (
                is_class_static_value(&ctx, owner, index),
                member_is_value(&ctx, owner, index),
            );
            assert_eq!(given, *expected, "{owner:?} {index}");
        }
    }
}

#[test]
fn a_member_of_a_kotlin_object_expression_is_what_its_declaration_says() {
    let (db, file) = kotlin("fun m() { object { val property = 1; fun method() {} } }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let function = anonymous_method(db, member(db, file, 0, 0), 0);
    let owner = inner_class_type_id(db, function).expect("a class in a body");
    for (index, expected) in [(0, INSTANCE_VALUE), (1, OTHER), (2, OTHER)] {
        let given = (
            is_class_static_value(&ctx, owner, index),
            member_is_value(&ctx, owner, index),
        );
        assert_eq!(given, expected, "{index}");
    }
}

#[test]
fn a_member_has_the_body_that_declares_it() {
    let (db, file) = java(
        "class Host {
             void m() {
                 new Object() { int field; void first() {} void second() {} };
                 class Local { Local() {} void method() {} }
             }
             class Inner { void inner() {} }
         }",
    );
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let host = member(db, file, 0, 0);
    let anonymous = anonymous_method(db, host, 0);
    let local = local_method(db, host, 1);
    let [anonymous_class, local_class] =
        [anonymous, local].map(|function| inner_class_type_id(db, function).expect("a class"));
    for (owner, index, expected) in [
        (class(db, file, &["Host"]), 0, Some(host)),
        (
            class(db, file, &["Host", "Inner"]),
            0,
            Some(nested_member(db, file, &[0, 1], 0)),
        ),
        (anonymous_class, 1, Some(anonymous)),
        (anonymous_class, 2, Some(anonymous_method(db, host, 1))),
        (local_class, 1, Some(local)),
        // Neither a field nor a constructor is a method of the class.
        (anonymous_class, 0, None),
        (local_class, 0, None),
        (anonymous_class, 9, None),
        (class(db, file, &["Gone"]), 0, None),
        (missing_class(db, "gone", "Gone"), 0, None),
    ] {
        let given = member_function(db, view, MemberId { owner, index });
        assert!(given == expected, "{owner:?} {index}");
    }
    let unknown = DeclOrigin::Source(FileId::new(99));
    let owner = TypeId::new(db, unknown, FqName::from_segments("", &["Host"]));
    assert!(member_function(db, view, MemberId { owner, index: 0 }).is_none());
}

#[test]
fn a_resolved_name_leads_to_the_function_its_source_declares() {
    let (db, file) = kotlin(
        "fun top() {}
         val property = 1
         class Host {
             val held = 1
             fun method() {}
             class Inner { fun inner() {} }
         }",
    );
    let db = db.db();
    let ctx = context(db, file, 0);
    let id = file.file_id(db);
    let facade = source_facade(db, file).expect("a file with functions has a facade");
    let host = class(db, file, &["Host"]);
    let top = |item_index| ResolvedName::TopLevelFn {
        file: id,
        item_index,
    };
    let of = |owner, member_index| ResolvedName::Member {
        owner,
        member_index,
    };
    let extension = |receiver, member_index| ResolvedName::Extension {
        receiver,
        member_index,
    };
    let unknown = DeclOrigin::Source(FileId::new(99));
    let unknown = TypeId::new(db, unknown, FqName::from_segments("", &["Host"]));
    for (name, expected) in [
        (top(0), Some("top")),
        (top(1), None),
        (top(9), None),
        (of(facade, 0), Some("top")),
        (of(facade, 1), None),
        (of(facade, 9), None),
        (of(host, 1), Some("method")),
        (extension(host, 1), Some("method")),
        (of(host, 0), None),
        (of(host, 9), None),
        (of(class(db, file, &["Host", "Inner"]), 0), Some("inner")),
        (of(class(db, file, &["Gone"]), 0), None),
        (of(missing_class(db, "gone", "Gone"), 0), None),
        (of(unknown, 0), None),
        (ResolvedName::Type(host), None),
        (ResolvedName::Error, None),
        (
            ResolvedName::TopLevelFn {
                file: FileId::new(99),
                item_index: 0,
            },
            None,
        ),
    ] {
        let given = source_function(&ctx, &name);
        let given = given.map(|(file, function)| (file, function.name.as_str()));
        assert_eq!(given, expected.map(|name| (id, name)), "{name:?}");
    }
}

#[test]
fn a_call_of_a_top_level_function_is_one_of_the_facades_member() {
    let (db, file) = kotlin("val property = 1\nfun top() {}\nclass Host { fun method() {} }");
    let db = db.db();
    let ctx = context(db, file, 0);
    let id = file.file_id(db);
    let facade = source_facade(db, file).expect("a file with functions has a facade");
    let host = class(db, file, &["Host"]);
    for (name, expected) in [
        (
            ResolvedName::TopLevelFn {
                file: id,
                item_index: 1,
            },
            Some((facade, 1)),
        ),
        (
            ResolvedName::TopLevelFn {
                file: FileId::new(99),
                item_index: 1,
            },
            None,
        ),
        (
            ResolvedName::Member {
                owner: host,
                member_index: 4,
            },
            Some((host, 4)),
        ),
        (
            ResolvedName::Extension {
                receiver: host,
                member_index: 2,
            },
            Some((host, 2)),
        ),
        (ResolvedName::Type(host), None),
        (ResolvedName::Error, None),
    ] {
        assert_eq!(called_member(&ctx, &name), expected, "{name:?}");
    }
}
