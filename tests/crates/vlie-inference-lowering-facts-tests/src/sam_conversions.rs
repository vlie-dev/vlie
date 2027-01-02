// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! SAM and suspend conversion compatibility.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::{Body, Expr};
use vlie_inference_context::context::ValidConversion;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::{functional::SamRule, subtype_checker::SamDescriptorAdaptation};

use crate::lowering_facts::extract;
use vlie_inference_context::state::CoercionKind;

fn has_conversion<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    from: Type<'db>,
    to: Type<'db>,
    kind: CoercionKind,
) -> bool {
    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let facts = extract(db, source, SamRule::Kotlin, &body, &[Some(from)], |input| {
        input.valid_conversions.insert(
            expr,
            ValidConversion {
                target: to,
                constant_narrowing: false,
            },
        );
    });
    facts
        .coercions_of(expr)
        .any(|coercion| coercion.kind == kind && coercion.from == from && coercion.to == to)
}

#[test]
fn kotlin_invalid_sam_and_suspend_mismatches_record_no_coercion() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun interface Consumer { fun accept(x: Int) }\n\
             fun interface Runnable { fun run() }",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
    let consumer = Type::new(
        db,
        TypeKind::Applied {
            base: consumer_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let int_ty = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let string_ty = Type::new(
        db,
        TypeKind::Applied {
            base: TypeId::new(
                db,
                DeclOrigin::Error,
                FqName::from_segments("kotlin", &["String"]),
            ),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let unit_ty = vlie_type_views::kotlin_view::unit_type(db, view);
    let fn_ty = |params: &[_], suspend: bool| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: params.into(),
                ret: unit_ty,
                suspend,
            },
            Nullability::NotNull,
        )
    };

    for (from, to, kind, expected) in [
        (
            fn_ty(&[], false),
            consumer,
            CoercionKind::SamConversion,
            false,
        ),
        (
            fn_ty(&[string_ty], false),
            consumer,
            CoercionKind::SamConversion,
            false,
        ),
        (
            fn_ty(&[int_ty], false),
            consumer,
            CoercionKind::SamConversion,
            true,
        ),
        (
            fn_ty(&[], false),
            fn_ty(&[int_ty], true),
            CoercionKind::SuspendConversion,
            false,
        ),
        (
            fn_ty(&[string_ty], false),
            fn_ty(&[int_ty], true),
            CoercionKind::SuspendConversion,
            false,
        ),
        (
            fn_ty(&[int_ty], false),
            fn_ty(&[int_ty], true),
            CoercionKind::SuspendConversion,
            true,
        ),
    ] {
        assert_eq!(
            has_conversion(db, sf, from, to, kind),
            expected,
            "{from:?} -> {to:?}"
        );
    }
}

#[test]
fn sam_conversion_compatible_handles_contravariant_and_star_wildcards() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public class Integer {}");
    let (source, java_file) = db.add_java("interface Consumer<T> { void accept(T t); }\n");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
    let applied = |pkg: &str, name: &str| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, pkg, name).expect(name),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let object_ty = applied("java.lang", "Object");
    let string_ty = applied("java.lang", "String");
    let integer_ty = applied("java.lang", "Integer");
    let unit_ty = Type::new_unit(db);
    let fn_of = |param| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret: unit_ty,
                suspend: false,
            },
            Nullability::NotNull,
        )
    };
    let consumer_super_string = Type::new(
        db,
        TypeKind::Applied {
            base: consumer_id,
            args: Box::new([vlie_type_model::TypeArg::Contravariant(string_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let consumer_star = Type::new(
        db,
        TypeKind::Applied {
            base: consumer_id,
            args: Box::new([vlie_type_model::TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    );

    assert!(
        has_conversion(
            db,
            source,
            fn_of(string_ty),
            consumer_super_string,
            CoercionKind::SamConversion
        ),
        "(String) -> void must convert to Consumer<? super String>"
    );
    assert!(
        has_conversion(
            db,
            source,
            fn_of(object_ty),
            consumer_super_string,
            CoercionKind::SamConversion
        ),
        "(Object) -> void must convert to Consumer<? super String>"
    );
    assert!(
        !has_conversion(
            db,
            source,
            fn_of(integer_ty),
            consumer_super_string,
            CoercionKind::SamConversion
        ),
        "(Integer) -> void must not convert to Consumer<? super String>"
    );
    assert!(
        has_conversion(
            db,
            source,
            fn_of(object_ty),
            consumer_star,
            CoercionKind::SamConversion
        ),
        "(Object) -> void must convert to Consumer<?>"
    );
    assert!(
        !has_conversion(
            db,
            source,
            fn_of(integer_ty),
            consumer_star,
            CoercionKind::SamConversion
        ),
        "(Integer) -> void must not convert to Consumer<?>"
    );
}

#[test]
fn sam_descriptor_adaptation_erases_raw_targets_and_preserves_partial_wildcard_bounds() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (source, java_file) = db.add_java(
        "class Box<T> {}\n\
             interface RawConsumer<T> { void accept(Box<T> b); }\n\
             interface Bounded<M extends Box<Missing>> { void on(M m); }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
    let raw_consumer_id =
        resolve_type_id_in_view(db, view, "", "RawConsumer").expect("RawConsumer");
    let bounded_id = resolve_type_id_in_view(db, view, "", "Bounded").expect("Bounded");
    let string_ty = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let raw_box = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let box_of_string = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([vlie_type_model::TypeArg::Invariant(string_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let unit_ty = Type::new_unit(db);
    let fn_of = |param| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret: unit_ty,
                suspend: false,
            },
            Nullability::NotNull,
        )
    };

    // 1. Raw functional interface: `RawConsumer` erases `Box<T>` to raw `Box`
    // (JLS 9.9), NOT `Box<Object>`.
    let t_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: raw_consumer_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let box_of_t = Type::new(
        db,
        TypeKind::Applied {
            base: box_id,
            args: Box::new([vlie_type_model::TypeArg::Invariant(t_param)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let raw_adapt =
        SamDescriptorAdaptation::new(db, view, raw_consumer_id, &[], None).expect("raw adaptation");
    assert!(raw_adapt.is_raw());
    let adapted_raw_param = raw_adapt.adapt(db, view, box_of_t);
    assert!(
        matches!(
            adapted_raw_param.kind(db),
            TypeKind::Applied { base, args, .. } if *base == box_id && args.is_empty()
        ),
        "raw RawConsumer must erase Box<T> to raw Box, got {adapted_raw_param:?}"
    );

    let raw_consumer = Type::new(
        db,
        TypeKind::Applied {
            base: raw_consumer_id,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert!(
        has_conversion(
            db,
            source,
            fn_of(raw_box),
            raw_consumer,
            CoercionKind::SamConversion
        ),
        "(Box) -> void must convert to raw RawConsumer"
    );
    assert!(
        has_conversion(
            db,
            source,
            fn_of(box_of_string),
            raw_consumer,
            CoercionKind::SamConversion
        ),
        "(Box<String>) -> void must convert to raw RawConsumer via erased Box"
    );
    assert!(
        !has_conversion(
            db,
            source,
            fn_of(string_ty),
            raw_consumer,
            CoercionKind::SamConversion
        ),
        "(String) -> void must not convert to raw RawConsumer"
    );

    // 2. Wildcard functional interface with partially unresolved bound
    // `Bounded<M extends Box<Missing>>` used as `Bounded<?>`: preserves
    // the outer classifier `Box` rather than collapsing to `Object`.
    let m_param = Type::new(
        db,
        TypeKind::TypeParam {
            owner: bounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let star_adapt = SamDescriptorAdaptation::new(
        db,
        view,
        bounded_id,
        &[vlie_type_model::TypeArg::Star],
        None,
    )
    .expect("wildcard adaptation");
    assert!(!star_adapt.is_raw());
    let adapted_bounded_param = star_adapt.adapt(db, view, m_param);
    assert!(
        matches!(
            adapted_bounded_param.kind(db),
            TypeKind::Applied { base, .. } if *base == box_id
        ),
        "Bounded<?> must preserve outer Box from `M extends Box<Missing>`, got {adapted_bounded_param:?}"
    );

    let bounded_star = Type::new(
        db,
        TypeKind::Applied {
            base: bounded_id,
            args: Box::new([vlie_type_model::TypeArg::Star]),
            outer: None,
        },
        Nullability::NotNull,
    );
    assert!(
        has_conversion(
            db,
            source,
            fn_of(box_of_string),
            bounded_star,
            CoercionKind::SamConversion
        ),
        "(Box<String>) -> void must convert to Bounded<?>"
    );
    assert!(
        !has_conversion(
            db,
            source,
            fn_of(string_ty),
            bounded_star,
            CoercionKind::SamConversion
        ),
        "(String) -> void must not convert to Bounded<?>"
    );
}
