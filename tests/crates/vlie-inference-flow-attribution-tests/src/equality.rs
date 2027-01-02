// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::Narrowing;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type};

use crate::fixture::{context, expr, local, named, record};

#[test]
fn equal_non_null_operand_narrows_nullable_string_to_non_null() {
    for op in ["==", "==="] {
        let source = format!("fun f(s: String?, a: Any) = s {op} a");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let nullable_string = named(&ctx, "kotlin", "String", Nullability::Nullable);
        let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, nullable_string);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert!(yes.contains(&(local(&ctx, "a"), Narrowing::IsType(string))));
        assert!(no.is_empty());
    }
}

#[test]
fn structural_equality_of_open_classes_does_not_infer_operand_types() {
    for (op, identity) in [("==", false), ("===", true)] {
        let source = format!("open class A\nclass B: A()\nfun f(a: A, b: B) = a {op} b");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 2);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let a = named(&ctx, "", "A", Nullability::NotNull);
        let b = named(&ctx, "", "B", Nullability::NotNull);
        record(&mut ctx, lhs, a);
        record(&mut ctx, rhs, b);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = identity
            .then_some((local(&ctx, "a"), Narrowing::IsType(b)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected);
        assert!(no.is_empty());
    }
}

#[test]
fn nullable_pairs_literal_comparisons_and_unresolved_types_prove_no_equal_type() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: String?, b: Any?) = a === b");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let a = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let b = named(&ctx, "kotlin", "Any", Nullability::Nullable);
    record(&mut ctx, lhs, a);
    record(&mut ctx, rhs, b);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty() && no.is_empty());
    record(&mut ctx, lhs, Type::new_error(db));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty() && no.is_empty());

    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: Boolean?) = a == true");
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(
        !yes.iter()
            .chain(&no)
            .any(|(_, fact)| matches!(fact, Narrowing::IsType(_)))
    );
}
