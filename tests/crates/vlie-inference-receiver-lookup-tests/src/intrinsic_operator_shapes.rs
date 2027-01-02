// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin};
use vlie_hir_queries::{Expr, UnaryOp};
use vlie_inference_receiver_lookup::intrinsic_operator_shapes::*;
use vlie_name_resolution::ConventionName;
use vlie_type_model::{InferTy, PrimitiveType};

#[test]
fn unary_operator_names_are_language_conventions() {
    assert_eq!(
        unary_convention(UnaryOp::Plus),
        Some(ConventionName::UnaryPlus)
    );
    assert_eq!(
        unary_convention(UnaryOp::Neg),
        Some(ConventionName::UnaryMinus)
    );
    assert_eq!(unary_convention(UnaryOp::Not), Some(ConventionName::Not));
    assert_eq!(unary_convention(UnaryOp::BitNot), None);
}

#[test]
fn sign_promotion_widens_byte_and_short_but_not_long() {
    let (fixture, file) = kotlin("fun f() {}");
    let ctx = context(fixture.db(), file, 0, 0);
    for (input, expected) in [
        (PrimitiveType::Byte, PrimitiveType::Int),
        (PrimitiveType::Short, PrimitiveType::Int),
        (PrimitiveType::Long, PrimitiveType::Long),
    ] {
        assert_eq!(
            built_in_sign(&ctx, InferTy::Resolved(ctx.value_type(input))),
            InferTy::Resolved(ctx.value_type(expected))
        );
    }
}

#[test]
fn integer_sign_folding_stops_at_non_sign_expression() {
    let (fixture, file) = kotlin("fun f() { -(-1); !true; -2.0 }");
    let ctx = context(fixture.db(), file, 0, 0);
    let outcomes: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::UnaryOp { .. }))
        .map(|(id, _)| folded_integer_sign(&ctx, id))
        .collect();
    assert!(outcomes.contains(&true));
    assert!(outcomes.contains(&false));
}

#[test]
fn unsigned_classes_are_recognized_by_fully_qualified_name() {
    use crate::fixture::{applied, nominal};
    let fixture = vlie_test_mocks::TestDb::new();
    let db = fixture.db();
    for name in ["UByte", "UShort", "UInt", "ULong"] {
        assert!(is_unsigned(
            db,
            &InferTy::Resolved(applied(db, nominal(db, "kotlin", name), &[]))
        ));
        assert!(!is_unsigned(
            db,
            &InferTy::Resolved(applied(db, nominal(db, "custom", name), &[]))
        ));
    }
    assert!(!is_unsigned(db, &InferTy::IntLiteral));
    assert!(!is_unsigned(
        db,
        &InferTy::Resolved(vlie_type_model::Type::new_error(db))
    ));
}

#[test]
fn lowered_convention_reads_operator_syntax_not_explicit_method_calls() {
    let (fixture, file) = kotlin("fun f(a: A) { a[1, 2]; a.get(1, 2); 1..2 }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    let operators: Vec<_> = calls
        .iter()
        .filter_map(|id| lowered_convention(&ctx, *id))
        .collect();
    assert!(operators.contains(&ConventionName::Get));
    assert!(operators.contains(&ConventionName::RangeTo));
    assert!(
        calls
            .iter()
            .any(|id| lowered_convention(&ctx, *id).is_none())
    );
    let literal = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    assert_eq!(lowered_convention(&ctx, literal), None);
    let param = ctx.value_type(PrimitiveType::Int);
    let result = ctx.value_type(PrimitiveType::Long);
    record_intrinsic_signature(&mut ctx, calls[0], Box::new([param]), result);
    let signature = ctx.intrinsic_signatures[&calls[0]];
    assert!(
        matches!(signature.kind(db), vlie_type_model::TypeKind::Function { receiver: None, params, ret, suspend: false } if **params == [param] && *ret == result)
    );
}
