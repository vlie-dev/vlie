// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{BinaryOp, Expr};
use vlie_inference_operand_attribution::operator_argument_shapes::{
    arithmetic_signature, left_receiver_convention, operand, token_range,
};
use vlie_name_resolution::ConventionName as C;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType as P};

#[test]
fn operator_receiver_direction_follows_the_convention() {
    for (op, convention) in [
        (BinaryOp::Add, Some(C::Plus)),
        (BinaryOp::Sub, Some(C::Minus)),
        (BinaryOp::Mul, Some(C::Times)),
        (BinaryOp::Div, Some(C::Div)),
        (BinaryOp::Mod, Some(C::Rem)),
        (BinaryOp::Lt, Some(C::CompareTo)),
        (BinaryOp::Ge, Some(C::CompareTo)),
        (BinaryOp::In, None),
        (BinaryOp::NotIn, None),
        (BinaryOp::And, None),
        (BinaryOp::Or, None),
    ] {
        assert_eq!(left_receiver_convention(op), convention);
    }
}

#[test]
fn token_lookup_skips_trivia_and_only_matches_requested_operator() {
    let (mut fixture, source) =
        TestDb::single_kotlin("fun use(a: Int, b: Int) = (a) /* plus */ + b");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (id, lhs, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add,
            } => Some((id, *lhs, *rhs)),
            _ => None,
        })
        .unwrap();
    assert_eq!(operand(&ctx, id), Some(lhs));
    assert_eq!(operand(&ctx, lhs), None);
    let range = token_range(&ctx, id, Some(lhs), "+").unwrap();
    assert_eq!(u32::from(range.len()), 1);
    assert_eq!(u32::from(range.start()), 41);
    assert_eq!(token_range(&ctx, id, Some(lhs), "-"), None);
    assert_eq!(token_range(&ctx, id, Some(rhs), "+"), None);
    let int = ctx.value_type(P::Int);
    let long = ctx.value_type(P::Long);
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(long));
    for c in [C::Plus, C::Minus, C::Times, C::Div, C::Rem] {
        assert_eq!(
            arithmetic_signature(&ctx, c, &InferTy::Resolved(int), &[rhs]),
            Some((long, long))
        );
    }
    assert_eq!(
        arithmetic_signature(&ctx, C::CompareTo, &InferTy::Resolved(int), &[rhs]),
        None
    );
    assert_eq!(
        arithmetic_signature(&ctx, C::Plus, &InferTy::Resolved(int), &[]),
        None
    );
}

#[test]
fn ordinary_arguments_are_scheduled_before_the_operator_continuation() {
    use vlie_inference_context::expression_walk::Step;
    use vlie_inference_operand_attribution::operator_argument_shapes::schedule_argument;
    let (mut fixture, source) = TestDb::single_kotlin("fun use(a: Int,b: Int) = a + b");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let (operator, arg) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp { rhs, .. } => Some((id, *rhs)),
            _ => None,
        })
        .unwrap();
    let mut steps = Vec::new();
    schedule_argument(&ctx, &mut steps, operator, arg, false);
    assert!(matches!(steps.pop(),Some(Step::Eval(id)) if id==arg));
    assert!(steps.is_empty());
}

#[test]
fn membership_operator_selects_the_right_operand() {
    let (mut fixture, source) = TestDb::single_kotlin("fun use(a: Int,b: Any) = a !in b");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let (operator, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp {
                rhs,
                op: BinaryOp::NotIn,
                ..
            } => Some((id, *rhs)),
            _ => None,
        })
        .unwrap();
    assert_eq!(operand(&ctx, operator), Some(rhs));
}

#[test]
fn operator_operand_distinguishes_index_compound_and_explicit_call() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "fun use(a: IntArray, b: Int) { a[0]; a[0] += b; a.plus(b); b == b; -b }",
    );
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let mut seen = [false; 5];
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::Index { base, .. } => {
                assert_eq!(operand(&ctx, id), Some(*base));
                seen[0] = true;
            }
            Expr::CompoundAssign { target, .. } => {
                assert_eq!(operand(&ctx, id), Some(*target));
                seen[1] = true;
            }
            Expr::Call {
                method_name,
                receiver,
                ..
            } if method_name.as_str() == "plus" => {
                assert_eq!(operand(&ctx, id), None);
                assert!(receiver.is_some());
                seen[2] = true;
            }
            Expr::BinaryOp {
                op: BinaryOp::Eq, ..
            } => {
                assert_eq!(operand(&ctx, id), None);
                seen[3] = true;
            }
            Expr::UnaryOp { .. } => {
                assert_eq!(operand(&ctx, id), None);
                seen[4] = true;
            }
            _ => {}
        }
    }
    assert_eq!(seen, [true; 5]);
}

#[test]
fn callback_and_compound_call_wait_for_receiver_in_kotlin() {
    use vlie_inference_context::expression_walk::{PostStep, Step};
    use vlie_inference_operand_attribution::operator_argument_shapes::schedule_argument;
    let (mut fixture, source) =
        TestDb::single_kotlin("fun use(a: Any) { a + { 1 }; var b = a; b += call() }");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let pairs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::BinaryOp { rhs, .. }
                if matches!(ctx.bwsm.body.exprs[*rhs], Expr::Lambda { .. }) =>
            {
                Some((id, *rhs))
            }
            Expr::CompoundAssign { value, .. } => Some((id, *value)),
            _ => None,
        })
        .collect();
    assert_eq!(pairs.len(), 2);
    for (id, argument) in pairs {
        let mut stack = Vec::new();
        schedule_argument(&ctx, &mut stack, id, argument, false);
        assert!(
            matches!(stack.pop(), Some(Step::Post(PostStep::OperatorCallback(found))) if found == id)
        );
        assert!(stack.is_empty());
    }
}

#[test]
fn arithmetic_signature_uses_unsigned_result_and_rejects_mixed_signed_operands() {
    use vlie_type_model::{Nullability, Type, TypeKind};
    let (mut fixture, source) = TestDb::single_kotlin("fun use(a: UInt, b: ULong) = a + b");
    fixture.add_kotlin("package kotlin\nclass UInt\nclass ULong");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let (binary, rhs) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::BinaryOp { rhs, .. } => Some((id, *rhs)),
            _ => None,
        })
        .unwrap();
    let view = ctx.view;
    let classifier = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, name)
                    .unwrap(),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let uint = classifier("UInt");
    let ulong = classifier("ULong");
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(ulong));
    for convention in [C::Plus, C::Minus, C::Times, C::Div, C::Rem] {
        assert_eq!(
            arithmetic_signature(&ctx, convention, &InferTy::Resolved(uint), &[rhs]),
            Some((ulong, ulong))
        );
    }
    assert_eq!(
        vlie_inference_operand_attribution::numeric_and_condition_attribution::binary_op_combine(
            &mut ctx,
            binary,
            InferTy::Resolved(uint),
            InferTy::Resolved(ulong),
            BinaryOp::Add
        ),
        InferTy::Resolved(ulong)
    );
    let signed = ctx.value_type(P::Int);
    ctx.in_progress.record_expr(rhs, InferTy::Resolved(signed));
    assert_eq!(
        arithmetic_signature(&ctx, C::Plus, &InferTy::Resolved(uint), &[rhs]),
        None
    );
    assert_eq!(
        arithmetic_signature(&ctx, C::Plus, &InferTy::Resolved(signed), &[rhs, rhs]),
        None
    );
    let char_ty = ctx.value_type(P::Char);
    assert_eq!(
        arithmetic_signature(&ctx, C::Plus, &InferTy::Resolved(char_ty), &[rhs]),
        Some((signed, char_ty))
    );
    assert_eq!(
        arithmetic_signature(&ctx, C::Times, &InferTy::Resolved(char_ty), &[rhs]),
        None
    );
}

#[test]
fn token_range_reads_prefix_and_multitoken_operators() {
    let (mut fixture, source) =
        TestDb::single_kotlin("fun use(a: Int,b: Int) { -a; a <= b; a !in b }");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let mut found = 0;
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let (before, symbol) = match expr {
            Expr::UnaryOp { .. } => (None, "-"),
            Expr::BinaryOp {
                lhs,
                op: BinaryOp::Le,
                ..
            } => (Some(*lhs), "<="),
            Expr::BinaryOp {
                lhs,
                op: BinaryOp::NotIn,
                ..
            } => (Some(*lhs), "!in"),
            _ => continue,
        };
        let range = token_range(&ctx, id, before, symbol).expect("operator token span");
        assert_eq!(u32::from(range.len()), u32::try_from(symbol.len()).unwrap());
        assert!(token_range(&ctx, id, before, "==").is_none());
        found += 1;
    }
    assert_eq!(found, 3);
}
