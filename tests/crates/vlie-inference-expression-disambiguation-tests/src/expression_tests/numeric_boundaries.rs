// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, LiteralKind, UnaryOp};
use vlie_inference_context::context::{Expected, LambdaValueExits};
use vlie_inference_expression_disambiguation::{
    branches, integer_literal, operator_argument_types,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use super::{context, expression, function};

#[test]
fn coverage_branch_results_keep_incomplete_if_and_root_block() {
    let (mut db, file) = TestDb::single_kotlin("fun use(flag: Boolean) { if (flag) { 1 }; 2 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let incomplete = expression(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: None,
                ..
            }
        )
    });
    let root = expression(
        &ctx,
        |e| matches!(e, Expr::Block { tail: Some(tail), .. } if matches!(&ctx.bwsm.body.exprs[*tail], Expr::Literal(l) if l.kind == LiteralKind::Int(2))),
    );
    let int = ctx.value_type(PrimitiveType::Int);
    for id in [root, incomplete] {
        ctx.in_progress.record_expr(id, InferTy::Resolved(int));
        assert_eq!(branches::results(&ctx, id), vec![id]);
        assert!(!branches::each_result_fits(&ctx, id, int));
    }
}

#[test]
fn coverage_branch_results_require_all_values_and_accept_bottom_exit() {
    let (mut db, file) =
        TestDb::single_kotlin("fun use(flag: Boolean) { if (flag) return else 127 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let branch = expression(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    let value = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(127)),
    );
    let results = branches::results(&ctx, branch);
    assert_eq!(results.len(), 2);
    let jump = results
        .into_iter()
        .find(|&id| id != value)
        .expect("jump result");
    let byte = ctx.value_type(PrimitiveType::Byte);
    ctx.in_progress.record_expr(value, InferTy::IntLiteral);
    ctx.in_progress.record_expr(jump, InferTy::LongLiteral);
    assert!(!branches::each_result_fits(&ctx, branch, byte));
    ctx.in_progress.record_expr(
        jump,
        InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
    );
    assert!(branches::each_result_fits(&ctx, branch, byte));
    assert_eq!(integer_literal::constant(&ctx, branch), Some(127));
}

#[test]
fn coverage_signed_constant_operator_names_and_unknown_values() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { 1; 2; 1 + 2; !true }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    let two = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2)),
    );
    let sum = expression(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let not = expression(&ctx, |e| {
        matches!(
            e,
            Expr::UnaryOp {
                op: UnaryOp::Not,
                ..
            }
        )
    });
    for id in [one, two, sum] {
        ctx.in_progress.record_expr(id, InferTy::IntLiteral);
    }
    for operator in [
        "plus", "minus", "times", "div", "rem", "and", "or", "xor", "shl", "shr", "ushr",
    ] {
        assert!(
            integer_literal::is_constant_call(&ctx, Some(one), operator, &[two]),
            "{operator}"
        );
    }
    for operator in ["unaryPlus", "unaryMinus", "inv"] {
        assert!(
            integer_literal::is_constant_call(&ctx, Some(one), operator, &[]),
            "{operator}"
        );
    }
    assert_eq!(integer_literal::constant(&ctx, sum), None);
    assert_eq!(integer_literal::constant(&ctx, not), None);
    let InferTy::Resolved(ty) = integer_literal::given_type(&ctx, sum) else {
        panic!("integer literal type");
    };
    assert_eq!(
        ty.kind(ctx.db),
        &TypeKind::IntegerLiteral(IntegerConstant {
            value: None,
            unsigned: false
        })
    );
    for ty in [
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
    ] {
        assert_eq!(integer_literal::operand_type(&ctx, &ty), None);
        ctx.in_progress.record_expr(two, ty.clone());
        assert_eq!(
            operator_argument_types::argument_types(&ctx, &[two]),
            vec![ty]
        );
    }
}

#[test]
fn coverage_unsigned_branches_and_arithmetic_keep_only_untyped_exits() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt");
    let (file, _) = db.add_kotlin("fun use(flag: Boolean, typed: UInt) { if (flag) 255u else 256u; if (flag) 1u else return; if (flag) 2u else typed; 12u + 13u; 14u - 15u; 16u * 17u; 18u / 19u; 20u % 21u }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let uint = vlie_test_mocks::inference::nominal(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "UInt").expect("UInt"),
        Nullability::NotNull,
    );
    let roots: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::If { .. } | Expr::BinaryOp { .. }).then_some(id)
        })
        .collect();
    assert_eq!(roots.len(), 8);
    for id in roots {
        ctx.in_progress.record_expr(id, InferTy::Resolved(uint));
        let expected = match &ctx.bwsm.body.exprs[id] {
            Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                let Expr::Literal(l) = &ctx.bwsm.body.exprs[*then_branch] else {
                    panic!("literal result")
                };
                match l.kind {
                    LiteralKind::UInt(255) => Some(Some(256)),
                    LiteralKind::UInt(1) => {
                        ctx.in_progress.record_expr(
                            *other,
                            InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
                        );
                        Some(Some(1))
                    }
                    LiteralKind::UInt(2) => {
                        ctx.in_progress.record_expr(*other, InferTy::Resolved(uint));
                        None
                    }
                    _ => panic!("unexpected branch"),
                }
            }
            Expr::BinaryOp { .. } => Some(None),
            _ => panic!("unexpected root"),
        };
        let InferTy::Resolved(given) = integer_literal::given_type(&ctx, id) else {
            panic!("resolved type")
        };
        if let Some(value) = expected {
            assert_eq!(
                given.kind(ctx.db),
                &TypeKind::IntegerLiteral(IntegerConstant {
                    value,
                    unsigned: true
                })
            );
        } else {
            assert_eq!(given, uint);
        }
    }
}

#[test]
fn coverage_contextual_recording_skips_unvisited_and_typed_expressions() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { 1; 2 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    let two = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2)),
    );
    let byte = ctx.value_type(PrimitiveType::Byte);
    let long = ctx.value_type(PrimitiveType::Long);
    ctx.push_expected(Expected::Type(InferTy::Resolved(byte)));
    integer_literal::record_contextual_type(&mut ctx, one);
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    ctx.in_progress.record_expr(one, InferTy::IntLiteral);
    integer_literal::record_contextual_type(&mut ctx, one);
    assert_eq!(
        ctx.in_progress.contextual_integer_types.get(&one),
        Some(&byte)
    );
    ctx.in_progress.record_expr(two, InferTy::LongLiteral);
    integer_literal::record_contextual_type(&mut ctx, two);
    assert_eq!(ctx.in_progress.contextual_integer_types.len(), 1);
    ctx.in_progress.record_expr(one, InferTy::Resolved(long));
    integer_literal::record_contextual_type(&mut ctx, one);
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    assert_eq!(ctx.expr_ty(one), InferTy::Resolved(long));
}

#[test]
fn coverage_java_literal_context_keeps_original_literal_type() {
    let (mut db, file) = TestDb::single_java("class C { int use() { return 1; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    let byte = ctx.value_type(PrimitiveType::Byte);
    ctx.push_expected(Expected::Type(InferTy::Resolved(byte)));
    ctx.in_progress.record_expr(one, InferTy::IntLiteral);
    integer_literal::record_contextual_type(&mut ctx, one);
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    assert_eq!(ctx.expr_ty(one), InferTy::IntLiteral);
    assert_eq!(
        integer_literal::literal_type(&ctx, i64::MAX),
        InferTy::IntLiteral
    );
}

#[test]
fn coverage_numeric_lambda_preserves_receiver_parameters_suspend_and_nullability() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { val f = { if (true) 7 else null } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(7)),
    );
    let int = ctx.value_type(PrimitiveType::Int);
    let long = ctx.value_type(PrimitiveType::Long);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let receiver = Some(boolean);
    let params = [boolean, int];
    let actual_ret = int.with_top_nullability(ctx.db, Nullability::Nullable);
    let target_ret = long.with_top_nullability(ctx.db, Nullability::Nullable);
    let actual = function(&ctx, receiver, &params, actual_ret, true)
        .with_top_nullability(ctx.db, Nullability::Nullable);
    let formal = function(&ctx, receiver, &params, target_ret, true);
    let expected = formal.with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.in_progress.record_expr(seven, InferTy::IntLiteral);
    let null = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Null),
    );
    ctx.in_progress.record_expr(
        null,
        InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable)),
    );
    ctx.lambda_value_exits.insert(
        lambda,
        LambdaValueExits {
            returns: vec![seven],
            tails: vec![null],
            frame_target: None,
        },
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, formal, actual),
        Some(expected)
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, formal, int),
        None
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, int, actual),
        None
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, formal, expected),
        None
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(
            &ctx,
            lambda,
            function(&ctx, receiver, &params, long, true),
            actual
        ),
        None
    );
    let wrong = function(&ctx, receiver, &params, boolean, true);
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, formal, wrong),
        None
    );
    assert_eq!(ctx.expr_ty(seven), InferTy::IntLiteral);
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
}

#[test]
fn coverage_annotated_integer_values_keep_their_literal_kind() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt");
    let (file, _) = db.add_kotlin(
        "annotation class A\nfun use() { val signed = @A -128; val unsigned = @A 256u }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let signed = expression(
        &ctx,
        |e| matches!(e, Expr::Annotated { expr, .. } if matches!(&ctx.bwsm.body.exprs[*expr], Expr::UnaryOp { .. })),
    );
    let unsigned = expression(
        &ctx,
        |e| matches!(e, Expr::Annotated { expr, .. } if matches!(&ctx.bwsm.body.exprs[*expr], Expr::Literal(l) if l.kind == LiteralKind::UInt(256))),
    );
    let uint = vlie_test_mocks::inference::nominal(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "UInt").expect("UInt"),
        Nullability::NotNull,
    );
    ctx.in_progress.record_expr(signed, InferTy::IntLiteral);
    ctx.in_progress
        .record_expr(unsigned, InferTy::Resolved(uint));
    for (id, value, unsigned) in [(signed, -128, false), (unsigned, 256, true)] {
        let InferTy::Resolved(ty) = integer_literal::given_type(&ctx, id) else {
            panic!("integer literal")
        };
        assert_eq!(
            ty.kind(ctx.db),
            &TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(value),
                unsigned
            })
        );
    }
}

#[test]
fn coverage_unsigned_context_records_only_fitting_nondefault_target() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt\nclass UByte");
    let (file, _) = db.add_kotlin("fun use(typed: UInt) { 255u; 256u; typed }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let nominal = |name| {
        vlie_test_mocks::inference::nominal(
            ctx.db,
            vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", name).expect("unsigned type"),
            Nullability::NotNull,
        )
    };
    let uint = nominal("UInt");
    let ubyte = nominal("UByte");
    let fits = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(255)),
    );
    let overflow = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(256)),
    );
    let typed = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "typed"),
    );
    for id in [fits, overflow, typed] {
        ctx.in_progress.record_expr(id, InferTy::Resolved(uint));
        ctx.push_expected(Expected::Type(InferTy::Resolved(ubyte)));
        integer_literal::record_contextual_type(&mut ctx, id);
        assert_eq!(
            ctx.in_progress.contextual_integer_types.get(&id),
            (id == fits).then_some(&ubyte)
        );
        ctx.pop_expected();
        ctx.push_expected(Expected::Type(InferTy::Resolved(uint)));
        integer_literal::record_contextual_type(&mut ctx, id);
        assert!(!ctx.in_progress.contextual_integer_types.contains_key(&id));
        ctx.pop_expected();
        assert_eq!(ctx.expr_ty(id), InferTy::Resolved(uint));
    }
}

#[test]
fn coverage_numeric_completion_commits_only_literal_exits_of_selected_callback() {
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_expression_disambiguation::qualified_call_candidates;
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        "@kotlin.OverloadResolutionByLambdaReturnType fun choose(f: () -> Long?): Long? = f()\nfun use() { choose { if (true) 7 else null } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let branch = expression(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(7)),
    );
    let null = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Null),
    );
    let call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "choose"),
    );
    let int = ctx.value_type(PrimitiveType::Int).or_null(ctx.db);
    let long = ctx.value_type(PrimitiveType::Long);
    let nullable_long = long.or_null(ctx.db);
    let formal = function(&ctx, None, &[], nullable_long, false);
    let actual = function(&ctx, None, &[], int, false);
    let candidate = Candidate::of(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file.file_id(ctx.db),
            item_index: 0,
        },
        Site::ImplicitSelf,
    )
    .expect("annotated candidate");
    ctx.lambda_value_exits.insert(
        lambda,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![branch, seven, null],
            frame_target: None,
        },
    );
    ctx.in_progress.record_expr(seven, InferTy::IntLiteral);
    ctx.in_progress.record_expr(branch, InferTy::Resolved(int));
    let null_ty = InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable));
    ctx.in_progress.record_expr(null, null_ty.clone());
    ctx.in_progress.record_expr(lambda, InferTy::IntLiteral);
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx,
        call,
        &candidate,
        &[lambda],
        Some(&[formal]),
        None,
    );
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    assert_eq!(ctx.expr_ty(lambda), InferTy::IntLiteral);
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(actual));
    let nonnull_formal = function(&ctx, None, &[], long, false);
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx,
        call,
        &candidate,
        &[lambda],
        Some(&[nonnull_formal]),
        None,
    );
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(actual));
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx,
        call,
        &candidate,
        &[lambda],
        Some(&[formal]),
        None,
    );
    assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(formal));
    assert_eq!(ctx.expr_ty(seven), InferTy::Resolved(long));
    assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(nullable_long));
    assert_eq!(ctx.expr_ty(null), null_ty);
    assert_eq!(
        ctx.in_progress.contextual_integer_types.get(&seven),
        Some(&long)
    );
    assert!(!ctx.in_progress.contextual_integer_types.contains_key(&null));
    assert_eq!(ctx.lambda_targets.get(&lambda), Some(&nullable_long));
}

#[test]
fn coverage_unsigned_nullable_callback_preserves_null_exit() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt\nclass ULong");
    let (file, _) = db.add_kotlin("fun use() { val f = { if (true) 7u else null } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let nominal = |name| {
        vlie_test_mocks::inference::nominal(
            ctx.db,
            vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", name).expect("unsigned type"),
            Nullability::NotNull,
        )
    };
    let uint = nominal("UInt");
    let ulong = nominal("ULong");
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let branch = expression(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(7)),
    );
    let null = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Null),
    );
    let actual = function(&ctx, None, &[], uint.or_null(ctx.db), false);
    let target = function(&ctx, None, &[], ulong.or_null(ctx.db), false);
    let nonnull = function(&ctx, None, &[], ulong, false);
    ctx.in_progress.record_expr(seven, InferTy::Resolved(uint));
    let joined = InferTy::Resolved(uint.or_null(ctx.db));
    ctx.in_progress.record_expr(branch, joined.clone());
    let null_ty = InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable));
    ctx.in_progress.record_expr(null, null_ty.clone());
    ctx.lambda_value_exits.insert(
        lambda,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![branch, seven, null],
            frame_target: None,
        },
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
        Some(target)
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, nonnull, actual),
        None
    );
    assert_eq!(ctx.expr_ty(seven), InferTy::Resolved(uint));
    assert_eq!(integer_literal::given_type(&ctx, branch), joined);
    assert_eq!(ctx.expr_ty(null), null_ty);
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
}

#[test]
fn review_annotated_numeric_exits_preserve_wrapper_and_leaf_types() {
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_expression_disambiguation::qualified_call_candidates;
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
    use vlie_inference_receiver_lookup::callback_signatures::collect_normal_exit_exprs;
    use vlie_name_resolution::ResolvedName;

    for (body, explicit_return) in [
        (
            r#"@Suppress("UNUSED_EXPRESSION") if (flag) 7 else null"#,
            false,
        ),
        (
            r#"if (flag) @Suppress("UNUSED_EXPRESSION") (if (inner) 7 else null) else 5"#,
            false,
        ),
        (
            r#"return@choose @Suppress("UNUSED_EXPRESSION") (if (flag) 7 else null)"#,
            true,
        ),
    ] {
        let source = format!(
            "@kotlin.OverloadResolutionByLambdaReturnType fun choose(f: () -> Long?): Long? = f()\nfun use(flag: Boolean, inner: Boolean) {{ choose {{ {body} }} }}"
        );
        let (mut db, file) = TestDb::single_kotlin(&source);
        db.seal_workspace();
        let mut ctx = context(&db, file, 1);
        let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda body");
        };
        let wrapper = expression(&ctx, |e| matches!(e, Expr::Annotated { .. }));
        let Expr::Annotated { expr: wrapped, .. } = ctx.bwsm.body.exprs[wrapper] else {
            panic!("annotated expression");
        };
        assert!(matches!(ctx.bwsm.body.exprs[wrapped], Expr::If { .. }));
        let call = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "choose"),
        );
        let int = ctx.value_type(PrimitiveType::Int).or_null(ctx.db);
        let long = ctx.value_type(PrimitiveType::Long);
        let nullable_long = long.or_null(ctx.db);
        let actual = function(&ctx, None, &[], int, false);
        let formal = function(&ctx, None, &[], nullable_long, false);
        let branches: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| {
                matches!(expr, Expr::If { .. } | Expr::Annotated { .. }).then_some(id)
            })
            .collect();
        let literals: Vec<_> = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, expr)| {
                matches!(expr, Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(5 | 7)))
                    .then_some(id)
            })
            .collect();
        let null = expression(
            &ctx,
            |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Null),
        );
        let null_ty = InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable));
        ctx.in_progress.record_expr(null, null_ty.clone());
        for &id in &branches {
            ctx.in_progress.record_expr(id, InferTy::Resolved(int));
        }
        for &id in &literals {
            ctx.in_progress.record_expr(id, InferTy::IntLiteral);
        }
        let mut tails = Vec::new();
        collect_normal_exit_exprs(&ctx.bwsm.body, body, &mut tails);
        let body_expected;
        let returns = if explicit_return {
            let ret = expression(&ctx, |e| matches!(e, Expr::Return { value: Some(_), .. }));
            let Expr::Return {
                value: Some(value), ..
            } = ctx.bwsm.body.exprs[ret]
            else {
                panic!("return value");
            };
            assert_eq!(wrapper, value);
            let bottom = InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull));
            ctx.in_progress.record_expr(ret, bottom.clone());
            ctx.in_progress.record_expr(body, bottom.clone());
            body_expected = bottom;
            vec![value]
        } else {
            assert!(tails.contains(&wrapper), "normal exit retains its wrapper");
            ctx.in_progress.record_expr(body, InferTy::Resolved(int));
            body_expected = InferTy::Resolved(nullable_long);
            Vec::new()
        };
        ctx.lambda_value_exits.insert(
            lambda,
            LambdaValueExits {
                returns,
                tails,
                frame_target: None,
            },
        );
        ctx.in_progress
            .record_expr(lambda, InferTy::Resolved(actual));

        let nonnull_formal = function(&ctx, None, &[], long, false);
        assert_eq!(
            integer_literal::contextual_lambda_type(&ctx, lambda, nonnull_formal, actual),
            None
        );
        assert_eq!(
            integer_literal::contextual_lambda_type(&ctx, lambda, formal, actual),
            Some(formal)
        );
        assert_eq!(ctx.expr_ty(wrapper), InferTy::Resolved(int));
        assert!(ctx.in_progress.contextual_integer_types.is_empty());
        let name = ResolvedName::TopLevelFn {
            file: file.file_id(ctx.db),
            item_index: 0,
        };
        let candidate =
            Candidate::of(&ctx, &name, Site::ImplicitSelf).expect("annotated candidate");
        qualified_call_candidates::record_kotlin_invocation_facts(
            &mut ctx,
            call,
            &candidate,
            &[lambda],
            Some(&[formal]),
            None,
        );

        assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(formal));
        assert_eq!(
            ctx.expr_ty(body),
            body_expected,
            "block follows its normal tail"
        );
        for id in branches {
            assert_eq!(ctx.expr_ty(id), InferTy::Resolved(nullable_long));
            assert!(!ctx.in_progress.contextual_integer_types.contains_key(&id));
        }
        for id in literals {
            assert_eq!(ctx.expr_ty(id), InferTy::Resolved(long));
            assert_eq!(
                ctx.in_progress.contextual_integer_types.get(&id),
                Some(&long)
            );
        }
        assert_eq!(ctx.expr_ty(null), null_ty);
        assert_eq!(ctx.lambda_targets.get(&lambda), Some(&nullable_long));
    }
}

#[test]
fn review_unsigned_constant_traversal_distinguishes_named_bottom_from_null() {
    use vlie_inference_expression_disambiguation::qualified_call_candidates;

    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt\nclass Nothing");
    let (file, _) = db.add_kotlin("fun use(flag: Boolean) { if (flag) 7u else bottom() }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let nominal = |name| {
        vlie_test_mocks::inference::nominal(
            ctx.db,
            vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", name).expect("builtin type"),
            Nullability::NotNull,
        )
    };
    let uint = nominal("UInt");
    let nothing = nominal("Nothing");
    let branch = expression(&ctx, |e| {
        matches!(
            e,
            Expr::If {
                else_branch: Some(_),
                ..
            }
        )
    });
    let bottom = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "bottom"),
    );
    ctx.in_progress.record_expr(branch, InferTy::Resolved(uint));
    ctx.in_progress
        .record_expr(bottom, InferTy::Resolved(nothing));
    let InferTy::Resolved(given) = integer_literal::given_type(&ctx, branch) else {
        panic!("unsigned literal evidence");
    };
    assert_eq!(
        given.kind(ctx.db),
        &TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(7),
            unsigned: true
        })
    );
    assert_eq!(
        operator_argument_types::argument_types(&ctx, &[branch]),
        vec![InferTy::Resolved(given)]
    );
    assert_eq!(
        qualified_call_candidates::argument_types(&ctx, &[branch]),
        vec![InferTy::Resolved(given)]
    );

    // Even when the provisional join is non-null, a nullable bottom leaf
    // contributes a value, so traversal must refuse integer literal evidence.
    for nullable_bottom in [
        nothing.or_null(ctx.db),
        Type::new_never(ctx.db, Nullability::Nullable),
    ] {
        ctx.in_progress
            .record_expr(bottom, InferTy::Resolved(nullable_bottom));
        assert_eq!(
            integer_literal::given_type(&ctx, branch),
            InferTy::Resolved(uint)
        );
    }
    let nullable_uint = InferTy::Resolved(uint.or_null(ctx.db));
    ctx.in_progress.record_expr(branch, nullable_uint.clone());
    assert_eq!(
        operator_argument_types::argument_types(&ctx, &[branch]),
        vec![nullable_uint.clone()]
    );
    assert_eq!(
        qualified_call_candidates::argument_types(&ctx, &[branch]),
        vec![nullable_uint]
    );
}

#[test]
fn review_unsigned_nullable_branch_joins_keep_provisional_constant_width() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt\nclass ULong\nclass UByte\nclass Nothing");
    let (file, _) = db.add_kotlin("fun use(flag: Boolean, typed: ULong) { if (flag) 7u else bottom(); if (flag) 256u else null; if (flag) typed else null }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let nominal = |name| {
        vlie_test_mocks::inference::nominal(
            ctx.db,
            vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", name).expect("builtin type"),
            Nullability::NotNull,
        )
    };
    let uint = nominal("UInt");
    let ulong = nominal("ULong");
    let ubyte = nominal("UByte");
    let nothing = nominal("Nothing");
    let nullable_uint = uint.or_null(ctx.db);
    let nullable_ulong = ulong.or_null(ctx.db);
    let nullable_ubyte = ubyte.or_null(ctx.db);
    let bottom = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "bottom"),
    );
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(7)),
    );
    let overflow = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(256)),
    );
    let typed = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "typed"),
    );
    let branch_for = |value| {
        expression(
            &ctx,
            |e| matches!(e, Expr::If { then_branch, .. } if *then_branch == value),
        )
    };
    let branch = branch_for(seven);
    let wide_branch = branch_for(overflow);
    let typed_branch = branch_for(typed);
    for expr in [seven, overflow, typed] {
        ctx.in_progress.record_expr(expr, InferTy::Resolved(ulong));
    }
    let nulls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| {
            matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Null).then_some(id)
        })
        .collect();
    for expr in nulls {
        ctx.in_progress.record_expr(
            expr,
            InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable)),
        );
    }
    assert_eq!(
        integer_literal::unsigned_nullable_branch_type(&ctx, branch, nullable_ulong),
        None
    );
    for nullable_bottom in [
        nothing.or_null(ctx.db),
        Type::new_never(ctx.db, Nullability::Nullable),
    ] {
        ctx.in_progress
            .record_expr(bottom, InferTy::Resolved(nullable_bottom));
        for (target, expected) in [
            (ulong, nullable_uint),
            (nullable_ulong, nullable_ulong),
            (nullable_ubyte, nullable_ubyte),
        ] {
            ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
            assert_eq!(
                integer_literal::unsigned_nullable_branch_type(&ctx, branch, nullable_ulong),
                Some(expected)
            );
            ctx.pop_expected();
        }
    }
    ctx.push_expected(Expected::Type(InferTy::Resolved(nullable_ubyte)));
    assert_eq!(
        integer_literal::unsigned_nullable_branch_type(&ctx, wide_branch, nullable_ulong),
        Some(nullable_uint)
    );
    assert_eq!(
        integer_literal::unsigned_nullable_branch_type(&ctx, typed_branch, nullable_ulong),
        None
    );
    ctx.pop_expected();
    ctx.in_progress
        .record_expr(bottom, InferTy::Resolved(nothing));
    assert_eq!(
        integer_literal::unsigned_nullable_branch_type(&ctx, branch, ulong),
        None
    );
    assert_eq!(
        ctx.expr_ty(seven),
        InferTy::Resolved(ulong),
        "leaf keeps its attributed context"
    );
}

#[test]
fn review_unsigned_width_uses_only_completing_intermediate_results() {
    for (alternative, diverges, typed) in [
        ("try { wide } finally { fail() }", true, true),
        ("try { wide } finally {}", false, true),
        ("try { 256u } finally { fail() }", true, false),
        ("try { 256u } finally {}", false, false),
        ("{ fail(); wide }", true, true),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin("package kotlin\nclass UInt\nclass ULong\nclass UByte\nclass Nothing");
        let (file, _) = db.add_kotlin(&format!(
            "fun use(first: Boolean, second: Boolean, wide: ULong) {{
                when {{
                    first -> 7u
                    second -> null
                    else -> {alternative}
                }}
            }}"
        ));
        db.seal_workspace();
        let mut ctx = context(&db, file, 0);
        let nominal = |name| {
            vlie_test_mocks::inference::nominal(
                ctx.db,
                vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", name)
                    .expect("builtin type"),
                Nullability::NotNull,
            )
        };
        let uint = nominal("UInt");
        let ulong = nominal("ULong");
        let ubyte = nominal("UByte");
        let nothing = nominal("Nothing");
        let branch = expression(&ctx, |e| matches!(e, Expr::Match { .. }));
        let Expr::Match { arms, .. } = &ctx.bwsm.body.exprs[branch] else {
            panic!("when with three results");
        };
        assert_eq!(arms.len(), 3);
        let [seven, null, intermediate] = [arms[0].body, arms[1].body, arms[2].body];
        let value = expression(&ctx, |e| {
            matches!(e, Expr::Path(p) if p.segments[0] == "wide")
                || matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(256))
        });
        ctx.in_progress
            .record_expr(null, InferTy::Resolved(nothing.or_null(ctx.db)));
        ctx.in_progress.record_expr(value, InferTy::Resolved(ulong));
        if let Expr::Try { body, .. } = ctx.bwsm.body.exprs[intermediate] {
            ctx.in_progress.record_expr(body, InferTy::Resolved(ulong));
        }
        let intermediate_ty = if diverges { nothing } else { ulong };
        ctx.in_progress
            .record_expr(intermediate, InferTy::Resolved(intermediate_ty));

        for (target, joined, fitting) in [
            (ulong, ulong.or_null(ctx.db), uint.or_null(ctx.db)),
            (
                ubyte.or_null(ctx.db),
                ubyte.or_null(ctx.db),
                ubyte.or_null(ctx.db),
            ),
        ] {
            let expected = if diverges {
                Some(fitting)
            } else if typed {
                None
            } else {
                Some(uint.or_null(ctx.db))
            };
            ctx.in_progress.record_expr(
                seven,
                InferTy::Resolved(target.with_top_nullability(ctx.db, Nullability::NotNull)),
            );
            ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
            assert_eq!(
                integer_literal::unsigned_nullable_branch_type(&ctx, branch, joined),
                expected,
                "{alternative} against {target:?}",
            );
            ctx.pop_expected();
        }
        assert_eq!(
            ctx.expr_ty(intermediate),
            InferTy::Resolved(intermediate_ty)
        );
        assert_eq!(ctx.expr_ty(value), InferTy::Resolved(ulong));
    }
}

#[test]
fn review_unsigned_argument_evidence_preserves_intermediate_bottom_and_null() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt\nclass Nothing");
    let (file, _) = db.add_kotlin(
        "fun use(flag: Boolean, wide: UInt) {
            if (flag) 7u else try { wide } finally { fail() }
        }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let uint = vlie_test_mocks::inference::nominal(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "UInt").expect("UInt"),
        Nullability::NotNull,
    );
    let branch = expression(&ctx, |e| matches!(e, Expr::If { .. }));
    let intermediate = expression(&ctx, |e| matches!(e, Expr::Try { .. }));
    let value = expression(
        &ctx,
        |e| matches!(e, Expr::Path(p) if p.segments[0] == "wide"),
    );
    ctx.in_progress.record_expr(branch, InferTy::Resolved(uint));
    ctx.in_progress.record_expr(value, InferTy::Resolved(uint));
    ctx.in_progress.record_expr(
        intermediate,
        InferTy::Resolved(Type::new_never(ctx.db, Nullability::NotNull)),
    );
    let InferTy::Resolved(given) = integer_literal::given_type(&ctx, branch) else {
        panic!("unsigned literal evidence");
    };
    assert_eq!(
        given.kind(ctx.db),
        &TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(7),
            unsigned: true
        }),
    );
    ctx.in_progress.record_expr(
        intermediate,
        InferTy::Resolved(Type::new_never(ctx.db, Nullability::Nullable)),
    );
    assert_eq!(
        integer_literal::given_type(&ctx, branch),
        InferTy::Resolved(uint)
    );
}

#[test]
fn review_annotation_preserves_ordinary_value_but_exposes_branch_results() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"fun use(flag: Boolean) {
            @Suppress("UNUSED_EXPRESSION") 3
            @Suppress("UNUSED_EXPRESSION") if (flag) 5 else 7
        }"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let ordinary = expression(
        &ctx,
        |e| matches!(e, Expr::Annotated { expr, .. } if matches!(&ctx.bwsm.body.exprs[*expr], Expr::Literal(l) if l.kind == LiteralKind::Int(3))),
    );
    let branching = expression(
        &ctx,
        |e| matches!(e, Expr::Annotated { expr, .. } if matches!(ctx.bwsm.body.exprs[*expr], Expr::If { .. })),
    );
    let five = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(5)),
    );
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(7)),
    );
    ctx.in_progress.record_expr(ordinary, InferTy::IntLiteral);
    for id in [five, seven] {
        ctx.in_progress.record_expr(id, InferTy::IntLiteral);
    }
    let byte = ctx.value_type(PrimitiveType::Byte);
    assert_eq!(branches::results(&ctx, ordinary), vec![ordinary]);
    assert!(!branches::each_result_fits(&ctx, ordinary, byte));
    assert_eq!(branches::results(&ctx, branching), vec![seven, five]);
    assert!(branches::each_result_fits(&ctx, branching, byte));
}
