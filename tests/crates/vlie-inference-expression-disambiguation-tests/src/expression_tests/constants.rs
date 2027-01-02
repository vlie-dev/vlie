// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, LiteralKind, UnaryOp};
use vlie_inference_context::context::Expected;
use vlie_inference_expression_disambiguation::{
    branches, integer_literal, operator_argument_types,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, IntegerConstant, PrimitiveType, Type, TypeKind};

use super::{context, expression};

#[test]
fn signed_literal_boundary_is_inclusive() {
    let (mut db, file) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    for value in [i64::from(i32::MIN), -1, 0, i64::from(i32::MAX)] {
        assert_eq!(
            integer_literal::literal_type(&ctx, value),
            InferTy::IntLiteral,
            "{value}"
        );
    }
    let long = InferTy::Resolved(ctx.value_type(PrimitiveType::Long));
    for value in [
        i64::MIN,
        i64::from(i32::MIN) - 1,
        i64::from(i32::MAX) + 1,
        i64::MAX,
    ] {
        assert_eq!(integer_literal::literal_type(&ctx, value), long, "{value}");
    }
}

#[test]
fn negated_minimum_uses_int_but_positive_boundary_uses_long() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { -2147483648; -2147483649; 1 }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let boundary = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2147483648)),
    );
    assert_eq!(
        integer_literal::negated_minimum(&ctx, boundary),
        Some(InferTy::IntLiteral)
    );
    let too_large = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2147483649)),
    );
    assert_eq!(integer_literal::negated_minimum(&ctx, too_large), None);
    let negated = expression(
        &ctx,
        |e| matches!(e, Expr::UnaryOp { op: UnaryOp::Neg, expr } if *expr == boundary),
    );
    assert_eq!(
        integer_literal::constant(&ctx, negated),
        Some(i64::from(i32::MIN))
    );
    assert_eq!(integer_literal::constant(&ctx, boundary), None);
}

#[test]
fn constant_extracts_value_from_null_elvis() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { val x = null ?: 1 }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let elvis = expression(&ctx, |e| matches!(e, Expr::Elvis { .. }));
    assert_eq!(integer_literal::constant(&ctx, elvis), Some(1));
}

#[test]
fn constant_keeps_value_for_identical_branch_results() {
    let (mut db, file) = TestDb::single_kotlin("fun f(b: Boolean) { if (b) { 4 } else { +4 } }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let if_expr = expression(&ctx, |e| matches!(e, Expr::If { .. }));
    assert_eq!(integer_literal::constant(&ctx, if_expr), Some(4));
}

#[test]
fn constant_preserves_more_restrictive_branch_result() {
    let (mut db, file) = TestDb::single_kotlin("fun f(b: Boolean) { if (b) 4 else 260 }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let if_expr = expression(&ctx, |e| matches!(e, Expr::If { .. }));
    assert_eq!(integer_literal::constant(&ctx, if_expr), Some(260));
}

#[test]
fn unsigned_constant_accepts_zero_arg_inv() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt");
    let (file, _) = db.add_kotlin("fun f() { 1u.inv() }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let inv_call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "inv"),
    );
    let uint = unsigned_integer_type(&ctx);
    ctx.in_progress
        .record_expr(inv_call, InferTy::Resolved(uint));
    let InferTy::Resolved(actual) = integer_literal::given_type(&ctx, inv_call) else {
        panic!("resolved constant")
    };
    assert_eq!(
        actual.kind(ctx.db),
        &TypeKind::IntegerLiteral(IntegerConstant {
            value: None,
            unsigned: true
        })
    );
}

fn unsigned_integer_type<'db>(ctx: &vlie_inference_context::InferenceContext<'db>) -> Type<'db> {
    let base = vlie_declaration_index::resolve_type_id(ctx.db, "kotlin", "UInt")
        .expect("UInt declared in fixture");
    vlie_test_mocks::inference::nominal(ctx.db, base, vlie_type_model::Nullability::NotNull)
}

#[test]
fn unsigned_constant_checks_range_and_operation() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt");
    let (file, _) = db.add_kotlin("fun f() { 4294967295u; 4294967296u; 1u.plus(2u); 1u.foo() }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let uint = unsigned_integer_type(&ctx);
    let max = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::UInt(4294967295)),
    );
    let overflow = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if matches!(l.kind, LiteralKind::UInt(4294967296))),
    );
    let plus = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "plus"),
    );
    let other = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "foo"),
    );
    for id in [max, overflow, plus, other] {
        ctx.in_progress.record_expr(id, InferTy::Resolved(uint));
    }
    for (id, value) in [(max, Some(4294967295)), (plus, None)] {
        let InferTy::Resolved(actual) = integer_literal::given_type(&ctx, id) else {
            panic!("resolved constant")
        };
        assert_eq!(
            actual.kind(ctx.db),
            &TypeKind::IntegerLiteral(IntegerConstant {
                value,
                unsigned: true
            })
        );
    }
    for id in [overflow, other] {
        assert_eq!(
            integer_literal::given_type(&ctx, id),
            InferTy::Resolved(uint)
        );
    }
}

#[test]
fn constant_call_requires_a_known_operator_and_untyped_operands() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { 1.plus(2); 3 }");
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
    let three = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(3)),
    );
    ctx.in_progress.record_expr(one, InferTy::IntLiteral);
    ctx.in_progress.record_expr(two, InferTy::IntLiteral);
    assert!(integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "plus",
        &[two]
    ));
    assert!(integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "inv",
        &[]
    ));
    assert!(!integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "other",
        &[two]
    ));
    assert!(!integer_literal::is_constant_call(
        &ctx,
        None,
        "plus",
        &[two]
    ));
    assert!(!integer_literal::is_constant_call(
        &ctx,
        Some(three),
        "plus",
        &[two]
    ));
    assert!(!integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "plus",
        &[three]
    ));
    assert!(!integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "plus",
        &[two, two]
    ));
}

#[test]
fn integer_argument_types_preserve_value_and_order() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { 1; 42; true }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    let forty_two = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(42)),
    );
    let truth = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Bool(true)),
    );
    for id in [one, forty_two] {
        ctx.in_progress.record_expr(id, InferTy::IntLiteral);
    }
    let bool_ty = InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean));
    ctx.in_progress.record_expr(truth, bool_ty.clone());
    let args = operator_argument_types::argument_types(&ctx, &[forty_two, truth, one]);
    assert_eq!(args[1], bool_ty);
    for (index, value) in [(0, 42), (2, 1)] {
        let InferTy::Resolved(ty) = args[index] else {
            panic!("expected literal type")
        };
        assert_eq!(
            ty.kind(ctx.db),
            &TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(value),
                unsigned: false
            })
        );
    }
    assert!(operator_argument_types::argument_types(&ctx, &[]).is_empty());
}

#[test]
fn java_argument_types_do_not_turn_integer_literals_into_kotlin_constants() {
    let (mut db, file) = TestDb::single_java("class C { int f() { return 1; } }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    ctx.in_progress.record_expr(one, InferTy::IntLiteral);
    assert_eq!(integer_literal::given_type(&ctx, one), InferTy::IntLiteral);
    assert!(!integer_literal::is_constant_call(
        &ctx,
        Some(one),
        "inv",
        &[]
    ));
}

#[test]
fn operand_type_preserves_resolved_and_untyped_values() {
    let (mut db, file) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let ty = Type::new_primitive(ctx.db, PrimitiveType::Boolean);
    assert_eq!(
        integer_literal::operand_type(&ctx, &InferTy::Resolved(ty)),
        Some(ty)
    );
    let literal = integer_literal::operand_type(&ctx, &InferTy::IntLiteral)
        .expect("untyped integral operand");
    assert_eq!(
        literal.kind(ctx.db),
        &TypeKind::IntegerLiteral(IntegerConstant {
            value: None,
            unsigned: false
        })
    );
}

#[test]
fn empty_when_returns_false_from_each_result_fits() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { when {} }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let when = expression(&ctx, |e| matches!(e, Expr::Match { .. }));
    assert!(branches::results(&ctx, when).is_empty());
    assert!(!branches::each_result_fits(&ctx, when, ctx.unit_type()));
}

#[test]
fn nested_branches_fit_only_if_each_exit_fits() {
    let (mut db, file) =
        TestDb::single_kotlin("fun f(b:Boolean,c:Boolean) { if(b){if(c) 1 else 2}else{3} }");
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
    let three = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(3)),
    );
    let outer = expression(
        &ctx,
        |e| matches!(e, Expr::If { else_branch: Some(else_), .. } if matches!(ctx.bwsm.body.exprs[*else_], Expr::Block{..})),
    );
    let actual = branches::results(&ctx, outer);
    assert_eq!(actual.len(), 3);
    let target = ctx.value_type(PrimitiveType::Int);
    for expected in [one, two, three] {
        assert!(actual.contains(&expected));
        ctx.in_progress
            .record_expr(expected, InferTy::Resolved(target));
    }
    assert!(branches::each_result_fits(&ctx, outer, target));
    assert!(!branches::each_result_fits(&ctx, one, target));
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    ctx.in_progress.record_expr(two, InferTy::Resolved(bool_ty));
    assert!(!branches::each_result_fits(&ctx, outer, target));
}

#[test]
fn contextual_recording_clears_previous_literal_target() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { 1 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let one = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(1)),
    );
    let byte = ctx.value_type(PrimitiveType::Byte);
    ctx.in_progress.record_expr(one, InferTy::IntLiteral);
    ctx.push_expected(Expected::Type(InferTy::Resolved(byte)));
    integer_literal::record_contextual_type(&mut ctx, one);
    assert_eq!(
        ctx.in_progress.contextual_integer_types.get(&one),
        Some(&byte)
    );
    ctx.pop_expected();
    integer_literal::record_contextual_type(&mut ctx, one);
    assert!(!ctx.in_progress.contextual_integer_types.contains_key(&one));
    assert_eq!(ctx.expr_ty(one), InferTy::IntLiteral);
}

#[test]
fn numeric_lambda_candidate_probes_do_not_publish_types_until_completion() {
    use super::function;
    use vlie_inference_context::{
        context::LambdaValueExits,
        state::{Candidate, Site},
    };
    use vlie_inference_expression_disambiguation::qualified_call_candidates;
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        "@kotlin.OverloadResolutionByLambdaReturnType fun choose(f: () -> Byte): Byte = f()\nfun use() { choose { 7 } }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let seven = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(7)),
    );
    let int = ctx.value_type(PrimitiveType::Int);
    let byte = ctx.value_type(PrimitiveType::Byte);
    let actual = function(&ctx, None, &[], int, false);
    let target = function(&ctx, None, &[], byte, false);
    ctx.in_progress.record_expr(seven, InferTy::IntLiteral);
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(actual));
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
        None
    );
    ctx.lambda_value_exits.insert(
        lambda,
        LambdaValueExits {
            returns: Vec::new(),
            tails: vec![seven],
            frame_target: None,
        },
    );
    assert_eq!(
        integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
        Some(target)
    );
    assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(actual));
    assert!(ctx.in_progress.contextual_integer_types.is_empty());
    let call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "choose"),
    );
    let name = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 0,
    };
    let candidate = Candidate::of(&ctx, &name, Site::ImplicitSelf).expect("annotated candidate");
    qualified_call_candidates::record_kotlin_invocation_facts(
        &mut ctx,
        call,
        &candidate,
        &[lambda],
        Some(&[target]),
        None,
    );
    assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(target));
    assert_eq!(ctx.expr_ty(seven), InferTy::Resolved(byte));
    assert_eq!(
        ctx.in_progress.contextual_integer_types.get(&seven),
        Some(&byte)
    );
    assert_eq!(ctx.lambda_targets.get(&lambda), Some(&byte));
}

#[test]
fn unsigned_operator_matrix_distinguishes_signed_shift_counts_and_typed_operands() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass UInt");
    let (file, _) = db.add_kotlin(
        r#"
fun f(count:Int, typed:UInt) {
    1u.plus(2u)
    1u.minus(2u)
    1u.times(2u)
    1u.div(2u)
    1u.rem(2u)
    1u.and(2u)
    1u.or(2u)
    1u.xor(2u)
    1u.inv()
    1u.shl(3)
    1u.shr(4)
    1u.shl(count)
    1u.shr(typed)
    1u.plus(typed)
    1u.inv(2u)
    1u.plus()
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let uint = unsigned_integer_type(&ctx);
    let int = ctx.value_type(PrimitiveType::Int);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call {
                receiver: Some(_),
                method_name,
                args,
                ..
            } => Some((id, method_name.clone(), args.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 16);
    for (id, name, args) in calls {
        ctx.in_progress.record_expr(id, InferTy::Resolved(uint));
        let typed_operand = args
            .iter()
            .any(|arg| matches!(ctx.bwsm.body.exprs[*arg], Expr::Path(_)));
        let shift = ["shl", "shr"].contains(&name.as_str());
        for arg in args.iter().copied() {
            if shift {
                let ty = match &ctx.bwsm.body.exprs[arg] {
                    Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(_)) => {
                        InferTy::IntLiteral
                    }
                    Expr::Path(path) if path.segments[0] == "count" => InferTy::Resolved(int),
                    _ => InferTy::Resolved(uint),
                };
                ctx.in_progress.record_expr(arg, ty);
            }
        }
        let fits = !typed_operand
            && if name == "inv" {
                args.is_empty()
            } else {
                args.len() == 1
            };
        let actual = integer_literal::given_type(&ctx, id);
        if fits {
            let InferTy::Resolved(actual) = actual else {
                panic!("resolved unsigned constant")
            };
            assert_eq!(
                actual.kind(ctx.db),
                &TypeKind::IntegerLiteral(IntegerConstant {
                    value: None,
                    unsigned: true
                }),
                "{name}"
            );
        } else {
            assert_eq!(actual, InferTy::Resolved(uint), "{name}");
        }
    }
}

#[test]
fn constant_approximation_and_branch_results_include_when_and_catch_but_not_finally() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Failure
fun use(flag:Boolean) {
    try {
        when(flag) { true -> 4; else -> 5 }
    } catch (e:Failure) {
        260
    } finally {
        9999
    }
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let trial = expression(&ctx, |e| matches!(e, Expr::Try { .. }));
    let when = expression(&ctx, |e| matches!(e, Expr::Match { .. }));
    let int = ctx.value_type(PrimitiveType::Int);
    let short = ctx.value_type(PrimitiveType::Short);
    let byte = ctx.value_type(PrimitiveType::Byte);
    let four = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(4)),
    );
    let five = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(5)),
    );
    let catch = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(260)),
    );
    let finally = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(9999)),
    );
    for expr in [four, five, catch] {
        ctx.in_progress.record_expr(expr, InferTy::IntLiteral);
    }
    ctx.in_progress.record_expr(finally, InferTy::Resolved(int));
    assert_eq!(integer_literal::constant(&ctx, when), Some(5));
    assert_eq!(integer_literal::constant(&ctx, trial), Some(260));
    let results = branches::results(&ctx, trial);
    assert_eq!(results.len(), 3);
    for expr in [four, five, catch] {
        assert!(results.contains(&expr));
    }
    assert!(!results.contains(&finally));
    assert!(branches::each_result_fits(&ctx, trial, short));
    assert!(!branches::each_result_fits(&ctx, trial, byte));
    assert!(branches::each_result_fits(&ctx, when, byte));
    ctx.in_progress.record_expr(
        catch,
        InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
    );
    assert!(!branches::each_result_fits(&ctx, trial, int));
}

#[test]
fn integer_contextual_type_rejects_default_non_numeric_and_overflow_but_accepts_nullable_narrowing()
{
    use vlie_type_model::Nullability;

    let (mut db, file) = TestDb::single_kotlin("fun f() { 127; 128; -128; -129 }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let byte = ctx.value_type(PrimitiveType::Byte);
    let int = ctx.value_type(PrimitiveType::Int);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let nullable_byte = byte.with_top_nullability(ctx.db, Nullability::Nullable);
    let negations: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::UnaryOp {
                op: UnaryOp::Neg,
                expr,
            } => Some((id, *expr)),
            _ => None,
        })
        .collect();
    let positive = |value| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| {
                (matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(value))
                    && !negations.iter().any(|(_, operand)| *operand == id))
                .then_some(id)
            })
            .expect("positive branch")
    };
    let roots = [positive(127), positive(128), negations[0].0, negations[1].0];
    for (expr, fits) in roots.into_iter().zip([true, false, true, false]) {
        ctx.in_progress.record_expr(expr, InferTy::IntLiteral);
        ctx.push_expected(Expected::Type(InferTy::Resolved(nullable_byte)));
        integer_literal::record_contextual_type(&mut ctx, expr);
        assert_eq!(
            ctx.in_progress.contextual_integer_types.get(&expr),
            fits.then_some(&byte)
        );
        ctx.pop_expected();
        for no_context in [int, boolean] {
            ctx.push_expected(Expected::Type(InferTy::Resolved(no_context)));
            integer_literal::record_contextual_type(&mut ctx, expr);
            assert!(!ctx.in_progress.contextual_integer_types.contains_key(&expr));
            ctx.pop_expected();
        }
        assert_eq!(ctx.expr_ty(expr), InferTy::IntLiteral);
    }
}

#[test]
fn numeric_lambda_candidate_rejects_fixed_return_nonliteral_and_overflowing_exit() {
    use super::function;
    use vlie_inference_context::context::LambdaValueExits;

    let (mut db, file) = TestDb::single_kotlin(
        "fun use() { val f = { 7 }; val overflow = { 260 }; val explicit = fun(): Int = 7 }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let byte = ctx.value_type(PrimitiveType::Byte);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let actual = function(&ctx, None, &[], int, false);
    let target = function(&ctx, None, &[], byte, false);
    let lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Lambda { body, .. } => Some((id, *body)),
            _ => None,
        })
        .collect();
    assert_eq!(lambdas.len(), 3);
    for (lambda, body) in lambdas {
        let root = match ctx.bwsm.body.exprs[body] {
            Expr::Block {
                tail: Some(tail), ..
            } => tail,
            _ => body,
        };
        let explicit = ctx.bwsm.is_function_expression(lambda);
        let overflow = matches!(&ctx.bwsm.body.exprs[root], Expr::Literal(l) if l.kind == LiteralKind::Int(260));
        ctx.in_progress.record_expr(root, InferTy::IntLiteral);
        ctx.in_progress
            .record_expr(lambda, InferTy::Resolved(actual));
        ctx.lambda_value_exits.insert(
            lambda,
            LambdaValueExits {
                returns: Vec::new(),
                tails: vec![root],
                frame_target: None,
            },
        );
        assert_eq!(
            integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
            (!explicit && !overflow).then_some(target)
        );
        ctx.lambda_value_exits
            .get_mut(&lambda)
            .expect("exits")
            .frame_target = Some(InferTy::Resolved(int));
        assert_eq!(
            integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
            None
        );
        ctx.lambda_value_exits
            .get_mut(&lambda)
            .expect("exits")
            .frame_target = None;
        assert_eq!(
            integer_literal::contextual_lambda_type(
                &ctx,
                lambda,
                function(&ctx, None, &[], bool_ty, false),
                actual
            ),
            None
        );
        ctx.in_progress.record_expr(root, InferTy::Resolved(byte));
        assert_eq!(
            integer_literal::contextual_lambda_type(&ctx, lambda, target, actual),
            None,
            "no untyped literal exit"
        );
        assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(actual));
        assert!(ctx.in_progress.contextual_integer_types.is_empty());
    }
}
