// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn intrinsic_unary_operator_selection_obeys_operand_kind_and_nullability() {
    use attribution::intrinsic_operator_attribution::is_built_in;
    use vlie_name_resolution::ConventionName as C;
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {} ");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    for (primitive, numeric, increment, logical) in [
        (P::Int, true, true, false),
        (P::Double, true, true, false),
        (P::Char, false, true, false),
        (P::Boolean, false, false, true),
    ] {
        let ty = Type::new_primitive(ctx.db, primitive);
        let receiver = InferTy::Resolved(ty);
        for convention in [C::UnaryPlus, C::UnaryMinus] {
            assert_eq!(is_built_in(&ctx, convention, &receiver, &[]), numeric);
        }
        for convention in [C::Inc, C::Dec] {
            assert_eq!(is_built_in(&ctx, convention, &receiver, &[]), increment);
        }
        assert_eq!(is_built_in(&ctx, C::Not, &receiver, &[]), logical);
        let nullable = InferTy::Resolved(Type::null_type(ctx.db));
        for convention in [C::UnaryPlus, C::Inc, C::Not] {
            assert!(!is_built_in(&ctx, convention, &nullable, &[]));
        }
    }
}

#[test]
fn index_target_rejects_non_index_expressions() {
    use attribution::intrinsic_operator_attribution::index_target;
    let (mut fixture, file) = TestDb::single_kotlin("fun f(a: IntArray) { a[0] }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let loc = expression(&ctx, |e| matches!(e, Expr::Index { .. }));
    let Expr::Index { base, index } = ctx.bwsm.body.exprs[loc] else {
        panic!("index expression")
    };
    assert_eq!(index_target(&ctx, loc), Some((base, vec![index])));
    assert_eq!(index_target(&ctx, index), None);
}

#[test]
fn numeric_literal_arithmetic_preserves_java_promotion_order() {
    use attribution::operand_attribution::{
        is_integral_operand, is_primitive_narrowing, java_operand, literal_arithmetic,
    };
    use vlie_type_model::constant::Operand;
    let fixture = TestDb::new();
    let db = fixture.db();
    let literals = [
        (InferTy::IntLiteral, P::Int),
        (InferTy::LongLiteral, P::Long),
        (InferTy::FloatLiteral, P::Float),
        (InferTy::DoubleLiteral, P::Double),
    ];
    for (i, (a, p)) in literals.iter().enumerate() {
        assert_eq!(java_operand(db, a), Some(Operand::Primitive(*p)));
        assert_eq!(is_integral_operand(db, a), i < 2);
        for (j, (b, _)) in literals.iter().enumerate() {
            assert_eq!(literal_arithmetic(a, b), Some(literals[i.max(j)].0.clone()));
        }
    }
    assert_eq!(
        literal_arithmetic(&InferTy::IntLiteral, &InferTy::Resolved(int(db))),
        None
    );
    let byte = Type::new_primitive(db, P::Byte);
    let boolean = Type::new_primitive(db, P::Boolean);
    assert!(is_primitive_narrowing(db, int(db), byte));
    assert!(!is_primitive_narrowing(db, byte, int(db)));
    assert!(!is_primitive_narrowing(db, int(db), int(db)));
    assert!(!is_primitive_narrowing(db, int(db), boolean));
    assert_eq!(
        java_operand(db, &InferTy::Resolved(Type::new_error(db))),
        None
    );
    assert_eq!(
        java_operand(
            db,
            &InferTy::Resolved(Type::new(db, TypeKind::Array(byte), Nullability::Unknown))
        ),
        Some(Operand::Reference)
    );
}

#[test]
fn class_fact_schedule_places_declarations_between_statements() {
    use attribution::class_facts::schedule_statements;
    use vlie_inference_context::expression_walk::Step;
    let (mut fixture, file) =
        TestDb::single_kotlin("fun f() { val a = 1; class Local; val b = 2 }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let block = expression(
        &ctx,
        |e| matches!(e,Expr::Block{stmts,..} if stmts.len() == 2),
    );
    let Expr::Block { stmts, .. } = &ctx.bwsm.body.exprs[block] else {
        panic!("block")
    };
    let mut stack = Vec::new();
    schedule_statements(&ctx, &mut stack, block, stmts);
    assert!(matches!(stack.pop(),Some(Step::EvalStmt(s)) if s==stmts[0]));
    assert!(matches!(
        stack.pop(),
        Some(Step::DeclareClass(vlie_hir_queries::InnerClass::Local(0)))
    ));
    assert!(matches!(stack.pop(),Some(Step::EvalStmt(s)) if s==stmts[1]));
    assert!(stack.is_empty());
}

#[test]
fn reference_conditionals_report_leaf_types_in_source_order() {
    use attribution::invocation_types::{conditional_operand_types, reference_conditional_arms};
    let (mut fixture, file) = TestDb::single_java(
        "class A { void f(boolean b) { Object first=b ? new A() : null; int second=b ? 1 : 2; } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
    let class = applied(ctx.db, owner, vec![]);
    let branches: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => Some((id, *then_branch, *other)),
            _ => None,
        })
        .collect();
    assert_eq!(branches.len(), 2);
    let (arg, left, right) = branches[0];
    assert!(conditional_operand_types(&ctx, arg).is_none());
    let null = Type::java_null_type(ctx.db);
    ctx.in_progress.record_expr(left, InferTy::Resolved(class));
    ctx.in_progress.record_expr(right, InferTy::Resolved(null));
    assert_eq!(
        conditional_operand_types(&ctx, arg),
        Some(vec![(left, class), (right, null)])
    );
    assert_eq!(
        reference_conditional_arms(&mut ctx, arg),
        Some(vec![(left, class), (right, null)])
    );
    assert!(conditional_operand_types(&ctx, left).is_none());
    let (arg, left, right) = branches[1];
    ctx.in_progress.record_expr(left, InferTy::IntLiteral);
    ctx.in_progress.record_expr(right, InferTy::IntLiteral);
    assert!(conditional_operand_types(&ctx, arg).is_none());
    assert!(reference_conditional_arms(&mut ctx, arg).is_none());
}
