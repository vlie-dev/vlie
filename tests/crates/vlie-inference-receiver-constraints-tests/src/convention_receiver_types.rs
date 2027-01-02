// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_receiver_constraints::convention_receiver_types::{
    can_be_null, resolved_class_receiver,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

#[test]
fn convention_receiver_requires_a_class_bound_and_keeps_occurrence_nullability() {
    let (mut fixture, source) = TestDb::single_kotlin("class A\nfun use() = 0");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let base = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
    let a = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let nullable = a.or_null(db);
    for ty in [a, nullable] {
        assert_eq!(
            resolved_class_receiver(&ctx, &InferTy::Resolved(ty)),
            Some(ty)
        );
    }
    assert!(!can_be_null(&ctx, a));
    assert!(can_be_null(&ctx, nullable));
    assert_eq!(resolved_class_receiver(&ctx, &InferTy::IntLiteral), None);
    assert_eq!(
        resolved_class_receiver(&ctx, &InferTy::Resolved(Type::new_error(db))),
        None
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, nullable])),
        Nullability::NotNull,
    );
    assert_eq!(
        resolved_class_receiver(&ctx, &InferTy::Resolved(intersection)),
        Some(intersection)
    );
    assert!(!can_be_null(&ctx, intersection));
}

#[test]
fn convention_receiver_peels_capture_and_flexible_bounds_and_maps_kotlin_primitive() {
    use vlie_type_model::{CaptureBounds, CaptureSite, PrimitiveType};
    let (mut fixture, source) = TestDb::single_kotlin("class A\nclass Box<T>\nfun use() = 0");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let a_base = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
    let box_base = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Box").unwrap();
    let a = Type::new(
        db,
        TypeKind::Applied {
            base: a_base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let nullable = a.or_null(db);
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: a,
            upper: nullable,
        },
        Nullability::Unknown,
    );
    let captured = Type::capture_group(
        db,
        box_base,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: nullable,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    assert_eq!(
        resolved_class_receiver(&ctx, &InferTy::Resolved(flexible)),
        Some(flexible)
    );
    assert_eq!(
        resolved_class_receiver(&ctx, &InferTy::Resolved(captured)),
        Some(captured)
    );
    assert!(!can_be_null(&ctx, flexible));
    assert!(can_be_null(&ctx, captured));
    let primitive = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(
        resolved_class_receiver(&ctx, &InferTy::Resolved(primitive)),
        Some(primitive)
    );
    let (mut java_fixture, java_source) = TestDb::single_java("class A { void use() {} }");
    java_fixture.seal_workspace();
    let java = crate::context(java_fixture.db(), java_source);
    let java_primitive = Type::new_primitive(java.db, PrimitiveType::Int);
    assert_eq!(
        resolved_class_receiver(&java, &InferTy::Resolved(java_primitive)),
        None
    );
}
