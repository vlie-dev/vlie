// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes around a body: their own types, and the implicit receivers they
//! give it.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_hir_queries::inner_class_type_id;
use vlie_inference_context::utils::declared_enclosing_classes;
use vlie_inference_context::utils::enclosing_class_type_with_identity_args;
use vlie_inference_context::utils::enclosing_owner_type_id;
use vlie_inference_context::utils::identity_class_type;
use vlie_inference_context::utils::implicit_receiver_candidates;
use vlie_inference_context::utils::inner_class_type;
use vlie_inference_context::utils::object_type;
use vlie_salsa::Db;
use vlie_salsa::SourceFile;
use vlie_salsa::TestDb;
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;
use vlie_type_model::Type;
use vlie_type_model::TypeArg;
use vlie_type_model::TypeKind;

use super::anonymous_method;
use super::applied;
use super::class;
use super::local_method;
use super::member;
use super::nested_member;
use super::parameter;
use crate::support::context_of;
use crate::support::java;
use crate::support::kotlin;

/// The type of `base` whose arguments are its own `count` type parameters.
fn own_type<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    count: u16,
    nullability: Nullability,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: (0..count)
            .map(|index| TypeArg::Invariant(parameter(db, base, index, nullability)))
            .collect(),
        outer,
    };
    Type::new(db, kind, Nullability::NotNull)
}

const OUTER: &str = "class Outer<A, B> {
    void outer() {}
    class Inner<C> { void inner() {} }
    static class Nested<D> { void nested() {} }
    void locals() {
        new Object() { void anonymous() {} };
        class Local<E> { void local() { new Object() { void deep() {} }; } }
    }
}";

#[test]
fn a_class_has_its_own_parameters_as_arguments_and_its_outer_class_around_it() {
    let (db, file) = java(OUTER);
    let db = db.db();
    let ctx = context_of(db, file, member(db, file, 0, 0));
    let platform = Nullability::Unknown;
    let outer = own_type(db, class(db, file, &["Outer"]), 2, platform, None);
    let inner = class(db, file, &["Outer", "Inner"]);
    let nested = class(db, file, &["Outer", "Nested"]);
    assert_eq!(
        identity_class_type(&ctx, class(db, file, &["Outer"])),
        outer
    );
    let inner_type = identity_class_type(&ctx, inner);
    let TypeKind::Applied {
        outer: Some(around),
        ..
    } = inner_type.kind(db)
    else {
        panic!("an inner class of a generic class has an outer type");
    };
    assert_eq!(
        around.with_nullability_stripped(db),
        outer.with_nullability_stripped(db)
    );
    assert_eq!(inner_type, own_type(db, inner, 1, platform, Some(*around)));
    assert_eq!(
        identity_class_type(&ctx, nested),
        own_type(db, nested, 1, platform, None),
        "a static class has no outer instance"
    );
}

/// A Kotlin `T` is no platform type, but only Kotlin sees it so, and only in a
/// class that Kotlin declares.
#[test]
fn a_type_parameter_has_a_nullability_only_in_kotlin() {
    let mut db = TestDb::new();
    let (java, _) = db.add_java("class J<T> { void m() {} }");
    let (kotlin, _) = db.add_kotlin("class K<T> { fun m() {} }");
    db.seal_workspace();
    let db = db.db();
    let (j, k) = (class(db, java, &["J"]), class(db, kotlin, &["K"]));
    for (reader, of, nullability) in [
        (kotlin, k, Nullability::NotNull),
        (kotlin, j, Nullability::Unknown),
        (java, k, Nullability::Unknown),
        (java, j, Nullability::Unknown),
    ] {
        let ctx = context_of(db, reader, member(db, reader, 0, 0));
        let given = identity_class_type(&ctx, of);
        assert_eq!(given, own_type(db, of, 1, nullability, None), "{of:?}");
    }
}

/// The simple names of the classes of `types`. An anonymous class has none.
fn names(db: &dyn Db, types: &[Type<'_>]) -> Vec<String> {
    types
        .iter()
        .map(|ty| {
            let TypeKind::Applied { base, .. } = ty.kind(db) else {
                panic!("{ty:?} must be a class type");
            };
            if vlie_hir_queries::is_local_or_anonymous(db, *base) {
                match base.origin_ref(db) {
                    vlie_salsa::DeclOrigin::Anonymous { .. } => "<anonymous>".to_string(),
                    _ => "<local>".to_string(),
                }
            } else {
                base.fqn(db).display()
            }
        })
        .collect()
}

/// A body of [`OUTER`] with the names of its implicit receivers and of the
/// declared classes around it.
type Around<'db> = (
    FunctionLoc<'db>,
    &'static [&'static str],
    &'static [&'static str],
);

fn bodies(db: &dyn Db, file: SourceFile) -> Vec<Around<'_>> {
    let locals = member(db, file, 0, 3);
    let local = local_method(db, locals, 0);
    vec![
        (member(db, file, 0, 0), &["Outer"], &["Outer"]),
        (
            nested_member(db, file, &[0, 1], 0),
            &["Outer.Inner", "Outer"],
            &["Outer.Inner", "Outer"],
        ),
        (
            nested_member(db, file, &[0, 2], 0),
            &["Outer.Nested", "Outer"],
            &["Outer.Nested", "Outer"],
        ),
        (
            anonymous_method(db, locals, 0),
            &["<anonymous>", "Outer"],
            &["Outer"],
        ),
        (local, &["<local>", "Outer"], &["Outer"]),
        (
            anonymous_method(db, local, 0),
            &["<anonymous>", "<local>", "Outer"],
            &["Outer"],
        ),
    ]
}

#[test]
fn the_receivers_of_a_body_are_the_classes_around_it_from_the_inside_out() {
    let (db, file) = java(OUTER);
    let db = db.db();
    for (function, receivers, declared) in bodies(db, file) {
        let ctx = context_of(db, file, function);
        let given = implicit_receiver_candidates(&ctx);
        assert_eq!(names(db, &given), receivers);
        assert_eq!(given[0], enclosing_class_type_with_identity_args(&ctx));
        let classes = declared_enclosing_classes(&ctx);
        assert_eq!(names(db, &classes), declared);
        let innermost = TypeKind::clone(classes[0].kind(db));
        let TypeKind::Applied { base, .. } = innermost else {
            panic!("a declared class is a class type");
        };
        assert_eq!(enclosing_owner_type_id(&ctx), Some(base));
    }
}

#[test]
fn every_receiver_is_the_class_with_its_own_parameters() {
    let (db, file) = java(OUTER);
    let db = db.db();
    for (function, ..) in bodies(db, file) {
        let ctx = context_of(db, file, function);
        for receiver in implicit_receiver_candidates(&ctx) {
            let TypeKind::Applied { base, .. } = receiver.kind(db) else {
                panic!("a receiver is a class type");
            };
            assert_eq!(receiver, identity_class_type(&ctx, *base));
        }
    }
}

#[test]
fn only_a_member_of_a_class_in_a_body_has_an_inner_class() {
    let (db, file) = java(OUTER);
    let db = db.db();
    let locals = member(db, file, 0, 3);
    let ctx = context_of(db, file, locals);
    assert_eq!(inner_class_type(&ctx, locals), None);

    let anonymous = anonymous_method(db, locals, 0);
    let id = inner_class_type_id(db, anonymous).expect("a method of an anonymous class");
    assert_eq!(
        inner_class_type(&ctx, anonymous),
        Some(applied(db, id, &[]))
    );

    let local = local_method(db, locals, 0);
    let id = inner_class_type_id(db, local).expect("a method of a local class");
    let own = own_type(db, id, 1, Nullability::Unknown, None);
    assert_eq!(
        inner_class_type(&ctx, local).map(|ty| ty.with_nullability_stripped(db)),
        Some(identity_class_type(&ctx, id).with_nullability_stripped(db))
    );
    let given = identity_class_type(&ctx, id);
    let (TypeKind::Applied { args, .. }, TypeKind::Applied { args: own, .. }) =
        (given.kind(db), own.kind(db))
    else {
        panic!("both are class types");
    };
    assert_eq!(args, own, "a local class has its own parameter as argument");
}

#[test]
fn a_body_at_file_scope_has_the_top_class_around_it() {
    let (db, file) = kotlin(
        "fun top() { object { fun member() {} } }
         val property: Int get() = 1",
    );
    let db = db.db();
    let top = member(db, file, 0, 0);
    let accessor = FunctionLoc::accessor(db, file.file_id(db), ItemLoc::top_level(1), 0, false);
    for function in [top, accessor] {
        let ctx = context_of(db, file, function);
        let any = object_type(db, ctx.view);
        assert_eq!(enclosing_owner_type_id(&ctx), None);
        assert_eq!(declared_enclosing_classes(&ctx), []);
        assert_eq!(enclosing_class_type_with_identity_args(&ctx), any);
        assert_eq!(implicit_receiver_candidates(&ctx), [any]);
    }
    let ctx = context_of(db, file, anonymous_method(db, top, 0));
    assert_eq!(enclosing_owner_type_id(&ctx), None);
    let given = implicit_receiver_candidates(&ctx);
    assert_eq!(names(db, &given), ["<anonymous>"]);
}

#[test]
fn a_script_body_belongs_to_no_class() {
    let (db, file) = super::script("fun declared() {}\nconsume(object { fun member() {} })");
    let db = db.db();
    let script = FunctionLoc::script(db, file.file_id(db));
    let ctx = context_of(db, file, script);
    assert_eq!(enclosing_owner_type_id(&ctx), None);
    let any = object_type(db, ctx.view);
    assert_eq!(implicit_receiver_candidates(&ctx), [any]);
    let ctx = context_of(db, file, anonymous_method(db, script, 0));
    let given = implicit_receiver_candidates(&ctx);
    assert_eq!(names(db, &given), ["<anonymous>"]);
}
