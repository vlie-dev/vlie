// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context};
use vlie_inference_functional::java_getter_mapping::same_type;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

#[test]
fn deeply_nested_applied_and_array_types_preserve_element_identity() {
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let box_id = class(ctx.db, "Box");
    let mut int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let mut long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let mut int_array = int;
    let mut long_array = long;
    for _ in 0..200 {
        int = applied(ctx.db, box_id, vec![TypeArg::Invariant(int)]);
        long = applied(ctx.db, box_id, vec![TypeArg::Invariant(long)]);
        int_array = Type::new(ctx.db, TypeKind::Array(int_array), Nullability::NotNull);
        long_array = Type::new(ctx.db, TypeKind::Array(long_array), Nullability::NotNull);
    }
    assert!(same_type(&ctx, int, int));
    assert!(same_type(&ctx, int_array, int_array));
    assert!(!same_type(&ctx, int, long));
    assert!(!same_type(&ctx, int_array, long_array));
}

#[test]
fn platform_nullability_matches_either_nullness_at_depth() {
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nclass Value\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let box_id = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let nested = |nullability| {
        applied(
            ctx.db,
            box_id,
            vec![TypeArg::Invariant(Type::new(
                ctx.db,
                value.kind(ctx.db).clone(),
                nullability,
            ))],
        )
    };
    assert!(same_type(
        &ctx,
        nested(Nullability::Unknown),
        nested(Nullability::Nullable)
    ));
    assert!(same_type(
        &ctx,
        nested(Nullability::Unknown),
        nested(Nullability::NotNull)
    ));
    assert!(!same_type(
        &ctx,
        nested(Nullability::Nullable),
        nested(Nullability::NotNull)
    ));
    assert!(same_type(&ctx, value, Type::new_error(ctx.db)));
}

#[test]
fn annotation_direct_accessor_is_distinguished_from_bean_getter() {
    use crate::kotlin_override_signatures::candidate;
    use vlie_inference_context::state::JavaPropertyAccessor;
    use vlie_inference_functional::java_getter_mapping::property_for_getter;

    let mut fixture = TestDb::new();
    fixture.add_java(
        "@interface Marker { int value(); } class Bean { public int getValue() { return 1; } }",
    );
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    for (owner_name, method_name, property_name, direct) in [
        ("Marker", "value", "value", true),
        ("Bean", "getValue", "value", false),
    ] {
        let owner = class(ctx.db, owner_name);
        let receiver = applied(ctx.db, owner, vec![]);
        let mut method = candidate(ctx.db, owner, &[]);
        method.method_name = method_name.into();
        let getter = JavaPropertyAccessor {
            member: (owner, 0),
            candidate: method,
            outer: None,
        };
        let result = property_for_getter(&ctx, receiver, property_name, getter);
        assert_eq!(result.receiver, receiver);
        assert_eq!(result.name.as_str(), property_name);
        assert_eq!(result.direct, direct);
        assert_eq!(result.getter.member, (owner, 0));
    }
}

#[test]
fn same_named_ordinary_method_and_unlocated_annotation_are_not_direct_properties() {
    use crate::kotlin_override_signatures::candidate;
    use vlie_inference_context::state::JavaPropertyAccessor;
    use vlie_inference_functional::java_getter_mapping::property_for_getter;
    let mut fixture = TestDb::new();
    fixture.add_java(
        "@interface Marker { int value(); } class Ordinary { public int value() { return 1; } }",
    );
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    for (owner_name, index) in [("Ordinary", 0), ("Marker", 100)] {
        let owner = class(ctx.db, owner_name);
        let receiver = applied(ctx.db, owner, vec![]);
        let mut method = candidate(ctx.db, owner, &[]);
        method.method_name = "value".into();
        let getter = JavaPropertyAccessor {
            member: (owner, index),
            candidate: method,
            outer: None,
        };
        let property = property_for_getter(&ctx, receiver, "value", getter);
        assert!(!property.direct);
        assert_eq!(property.getter.member, (owner, index));
    }
}

#[test]
fn equality_compares_type_argument_variance_and_nested_outer_types() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box<T>\nclass Value\nclass Other\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "Box");
    let value = applied(ctx.db, class(ctx.db, "Value"), vec![]);
    let other = applied(ctx.db, class(ctx.db, "Other"), vec![]);
    let nullable_value = Type::new(ctx.db, value.kind(ctx.db).clone(), Nullability::Nullable);
    let platform_value = Type::new(ctx.db, value.kind(ctx.db).clone(), Nullability::Unknown);
    for (a, b, expected) in [
        (
            TypeArg::Covariant(value),
            TypeArg::Covariant(platform_value),
            true,
        ),
        (
            TypeArg::Contravariant(nullable_value),
            TypeArg::Contravariant(platform_value),
            true,
        ),
        (
            TypeArg::Covariant(value),
            TypeArg::Contravariant(value),
            false,
        ),
        (TypeArg::Invariant(value), TypeArg::Star, false),
        (TypeArg::Invariant(value), TypeArg::Invariant(other), false),
        (TypeArg::Star, TypeArg::Star, true),
    ] {
        assert_eq!(
            same_type(
                &ctx,
                applied(ctx.db, owner, vec![a]),
                applied(ctx.db, owner, vec![b])
            ),
            expected
        );
    }
    let nested = |outer| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base: owner,
                args: Box::new([TypeArg::Star]),
                outer: Some(outer),
            },
            Nullability::NotNull,
        )
    };
    assert!(same_type(&ctx, nested(value), nested(platform_value)));
    assert!(!same_type(&ctx, nested(value), nested(other)));
    assert!(!same_type(
        &ctx,
        applied(ctx.db, owner, vec![]),
        applied(ctx.db, owner, vec![TypeArg::Star])
    ));
}
