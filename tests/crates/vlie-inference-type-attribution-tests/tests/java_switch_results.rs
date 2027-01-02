// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public type attribution algorithm tests.
//!
//! Standalone Java result classification independently of the source walk.

use vlie_declaration_index::ClassViewKey;
use vlie_inference_type_attribution::operand_attribution::java_standalone_result_type;
use vlie_salsa::TestDb;
use vlie_test_support as _;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind, constant::Constant};
use vlie_type_relations::{SubtypeChecker, subtype_checker::primitives::boxed_type};

#[test]
fn null_and_numeric_switch_results_join_as_references_in_every_order() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class Number extends Object {}");
    db.add_java("package java.lang; public final class Integer extends Number {}");
    db.add_java("package java.lang; public final class Long extends Number {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let null = Type::new_never(db, Nullability::Nullable);
    let integer = boxed_type(PrimitiveType::Int, db, view);
    let long = boxed_type(PrimitiveType::Long, db, view);
    let expected = SubtypeChecker::new(db, view).jls_lub(&[null, integer, long]);
    assert!(!matches!(expected.kind(db), TypeKind::Primitive(_)));
    let types = [
        InferTy::Resolved(null),
        InferTy::IntLiteral,
        InferTy::LongLiteral,
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let values = order.map(|idx| (types[idx].clone(), None));
        assert_eq!(
            java_standalone_result_type(db, view, &values),
            InferTy::Resolved(expected),
            "{order:?}"
        );
    }
}

#[test]
fn switch_classification_keeps_uniform_wrappers_and_promotes_only_wholly_primitive_families() {
    let mut db = TestDb::new();
    let (_, file) = db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class Boolean extends Object {}");
    db.add_java("package java.lang; public final class Byte extends Object {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let primitive = |p| InferTy::Resolved(Type::new_primitive(db, p));
    let boolean = InferTy::Resolved(boxed_type(PrimitiveType::Boolean, db, view));
    let byte = InferTy::Resolved(boxed_type(PrimitiveType::Byte, db, view));
    for (values, expected) in [
        (vec![boolean.clone(), boolean.clone()], boolean.clone()),
        (
            vec![boolean, primitive(PrimitiveType::Boolean)],
            primitive(PrimitiveType::Boolean),
        ),
        (
            vec![byte.clone(), InferTy::IntLiteral, InferTy::LongLiteral],
            primitive(PrimitiveType::Long),
        ),
        (vec![InferTy::IntLiteral], primitive(PrimitiveType::Int)),
    ] {
        let values = values.into_iter().map(|ty| (ty, None)).collect::<Vec<_>>();
        assert_eq!(java_standalone_result_type(db, view, &values), expected);
    }
    let fits = [
        (byte.clone(), None),
        (InferTy::IntLiteral, Some(Constant::Int(1))),
        (InferTy::IntLiteral, Some(Constant::Int(2))),
    ];
    assert_eq!(
        java_standalone_result_type(db, view, &fits),
        primitive(PrimitiveType::Byte)
    );
    let overflows = [
        (byte, None),
        (InferTy::IntLiteral, Some(Constant::Int(1))),
        (InferTy::IntLiteral, Some(Constant::Int(128))),
    ];
    assert_eq!(
        java_standalone_result_type(db, view, &overflows),
        primitive(PrimitiveType::Int)
    );
}
