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

#[test]
fn kotlin_sam_conversion_respects_function_nullability_and_platform_checks() {
    let (mut db, sf) = TestDb::single_kotlin("fun interface Consumer { fun accept(x: Int) }");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
    let consumer = |nullability| {
        Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([]),
                outer: None,
            },
            nullability,
        )
    };
    let int_ty = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let unit_ty = vlie_type_views::kotlin_view::unit_type(db, view);
    let fn_with_nullability = |nullability| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([int_ty]),
                ret: unit_ty,
                suspend: false,
            },
            nullability,
        )
    };
    let nullable_fn = fn_with_nullability(Nullability::Nullable);
    let platform_fn = fn_with_nullability(Nullability::Unknown);
    let non_null_consumer = consumer(Nullability::NotNull);
    let nullable_consumer = consumer(Nullability::Nullable);

    assert!(
        !has_conversion(
            db,
            sf,
            nullable_fn,
            non_null_consumer,
            CoercionKind::SamConversion
        ),
        "nullable function must not convert to non-null SAM interface"
    );
    assert!(
        has_conversion(
            db,
            sf,
            nullable_fn,
            nullable_consumer,
            CoercionKind::SamConversion
        ),
        "nullable function must convert to nullable SAM interface"
    );

    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let facts = extract(
        db,
        sf,
        SamRule::Kotlin,
        &body,
        &[Some(platform_fn)],
        |input| {
            input.valid_conversions.insert(
                expr,
                ValidConversion {
                    target: non_null_consumer,
                    constant_narrowing: false,
                },
            );
        },
    );
    let kinds: Vec<_> = facts.coercions_of(expr).map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![CoercionKind::SamConversion, CoercionKind::NullCheck]
    );
}

#[test]
fn kotlin_sam_conversion_handles_receivers_generic_sam_methods_and_suspend_mismatches() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    let (source, java_file) = db.add_java(
        "class Base {}\n\
         class Sub extends Base {}\n\
         interface Consumer<T> { void accept(T t); }\n\
         interface GenericSam { <T> void accept(T t); }\n\
         interface BrokenSam { void accept(Missing m); }\n\
         interface NonFunctional { void a(); void b(); }\n",
    );
    let (kt_source, kt_file) =
        db.add_kotlin("fun interface SuspendConsumer { suspend fun accept(x: String) }");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let applied = |v, pkg: &str, name: &str, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, v, pkg, name).expect(name),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let string_ty = applied(view, "java.lang", "String", Box::new([]));
    let base_ty = applied(view, "", "Base", Box::new([]));
    let sub_ty = applied(view, "", "Sub", Box::new([]));
    let unit_ty = Type::new_unit(db);
    let consumer_string = applied(
        view,
        "",
        "Consumer",
        Box::new([vlie_type_model::TypeArg::Invariant(string_ty)]),
    );
    let consumer_extends_base = applied(
        view,
        "",
        "Consumer",
        Box::new([vlie_type_model::TypeArg::Covariant(base_ty)]),
    );
    let generic_sam = applied(view, "", "GenericSam", Box::new([]));
    let broken_sam = applied(view, "", "BrokenSam", Box::new([]));
    let non_functional = applied(view, "", "NonFunctional", Box::new([]));
    let suspend_consumer = applied(kt_view, "", "SuspendConsumer", Box::new([]));

    let receiver_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(string_ty),
            params: Box::new([]),
            ret: unit_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let extra_arity_receiver_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(string_ty),
            params: Box::new([string_ty]),
            ret: unit_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let suspend_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([string_ty]),
            ret: unit_ty,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let generic_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([base_ty]),
            ret: unit_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let sub_fn = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([sub_ty]),
            ret: unit_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );

    assert!(
        has_conversion(
            db,
            source,
            receiver_fn,
            consumer_string,
            CoercionKind::SamConversion
        ),
        "String.() -> void must convert to Consumer<String> via receiver arity"
    );
    assert!(
        !has_conversion(
            db,
            source,
            extra_arity_receiver_fn,
            consumer_string,
            CoercionKind::SamConversion
        ),
        "String.(String) -> void has arity 2 and must not convert to Consumer<String>"
    );
    assert!(
        !has_conversion(
            db,
            source,
            suspend_fn,
            consumer_string,
            CoercionKind::SamConversion
        ),
        "suspend (String) -> void must not convert to non-suspend Consumer<String>"
    );
    assert!(
        has_conversion(
            db,
            kt_source,
            suspend_fn,
            suspend_consumer,
            CoercionKind::SamConversion
        ),
        "suspend (String) -> void must convert to suspend SuspendConsumer"
    );
    assert!(
        !has_conversion(
            db,
            source,
            receiver_fn,
            non_functional,
            CoercionKind::SamConversion
        ),
        "multi-method interface must never record SamConversion"
    );
    assert!(
        has_conversion(
            db,
            source,
            generic_fn,
            consumer_extends_base,
            CoercionKind::SamConversion
        ),
        "(Base) -> void must convert to covariant Consumer<? extends Base>"
    );
    assert!(
        !has_conversion(
            db,
            source,
            sub_fn,
            consumer_extends_base,
            CoercionKind::SamConversion
        ),
        "(Sub) -> void must not convert to covariant Consumer<? extends Base>"
    );
    assert!(
        has_conversion(
            db,
            source,
            generic_fn,
            generic_sam,
            CoercionKind::SamConversion
        ),
        "generic SAM method delegates compatibility to assignability"
    );
    assert!(
        has_conversion(
            db,
            source,
            generic_fn,
            broken_sam,
            CoercionKind::SamConversion
        ),
        "SAM method with unresolved parameter types falls back to assignability"
    );
}

#[test]
fn kotlin_suspend_conversion_preserves_receivers_platform_null_checks_and_ignores_already_suspend()
{
    let (mut db, sf) = TestDb::single_kotlin("class Receiver");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let receiver = Type::new(
        db,
        TypeKind::Applied {
            base: resolve_type_id_in_view(db, view, "", "Receiver").expect("Receiver"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let int_ty = vlie_type_views::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let unit_ty = vlie_type_views::kotlin_view::unit_type(db, view);
    let plain_recv = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(receiver),
            params: Box::new([int_ty]),
            ret: unit_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let suspend_recv = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(receiver),
            params: Box::new([int_ty]),
            ret: unit_ty,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let platform_plain = plain_recv.with_top_nullability(db, Nullability::Unknown);
    let platform_suspend = suspend_recv.with_top_nullability(db, Nullability::Unknown);

    assert!(
        has_conversion(
            db,
            sf,
            plain_recv,
            suspend_recv,
            CoercionKind::SuspendConversion
        ),
        "Receiver.(Int) -> Unit must convert to suspend Receiver.(Int) -> Unit"
    );
    assert!(
        !has_conversion(
            db,
            sf,
            suspend_recv,
            suspend_recv,
            CoercionKind::SuspendConversion
        ),
        "already-suspend function must not record SuspendConversion"
    );

    let mut body = Body::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let kinds_for = |from| {
        let facts = extract(db, sf, SamRule::Kotlin, &body, &[Some(from)], |input| {
            input.valid_conversions.insert(
                expr,
                ValidConversion {
                    target: suspend_recv,
                    constant_narrowing: false,
                },
            );
        });
        facts.coercions_of(expr).map(|c| c.kind).collect::<Vec<_>>()
    };
    assert_eq!(
        kinds_for(platform_plain),
        vec![CoercionKind::NullCheck, CoercionKind::SuspendConversion]
    );
    assert_eq!(kinds_for(platform_suspend), vec![CoercionKind::NullCheck]);
}
