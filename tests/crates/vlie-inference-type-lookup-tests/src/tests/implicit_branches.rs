// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use std::sync::Arc;
use vlie_hir_queries::ParameterlessLambda;
use vlie_inference_context::context::CallbackInputs;
use vlie_inference_context::state::ImplicitIt;
use vlie_type_model::InferVarFlavour;

fn find_expr<'db>(
    ctx: &InferenceContext<'db>,
    pred: impl Fn(&Expr<'db>) -> bool,
) -> vlie_hir_queries::ExprId<'db> {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .expect("modeled expression")
}

#[test]
fn branch_implicit_asks_nothing_distinguishes_unresolved_callback_and_postponed_targets() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { run { it } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let postponed = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: ctx.pcla.variable(call, 0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    ctx.push_expected(Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: None,
        params: Box::new([ty]),
        suspend: false,
    })));
    assert!(!implicit::asks_nothing(&ctx));
    ctx.pop_expected();
    ctx.push_expected(Expected::Type(InferTy::IntLiteral));
    assert!(!implicit::asks_nothing(&ctx));
    ctx.pop_expected();
    ctx.push_expected(Expected::Type(InferTy::Resolved(postponed)));
    assert!(!implicit::asks_nothing(&ctx));
    ctx.open_calls.insert(call);
    assert!(implicit::asks_nothing(&ctx));
}

#[test]
fn branch_implicit_uninformed_type_parameter_requires_only_parameterless_lambda_or_unrelated_types()
{
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box<T>\nfun f() { run({ it }, { x -> x }, 3) }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box");
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let call = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let args = args.to_vec();
    assert_eq!(args.len(), 3);
    assert!(implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(parameter)].into_iter(),
        &args[..1]
    ));
    assert!(!implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(parameter)].into_iter(),
        &args[1..2]
    ));
    assert!(!implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(parameter)].into_iter(),
        &args[2..]
    ));
    assert!(implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(int)].into_iter(),
        &args[2..]
    ));
    assert!(!implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [None].into_iter(),
        &args[..1]
    ));
    let nested = applied(ctx.db, owner, vec![TypeArg::Invariant(parameter)]);
    assert!(!implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(nested)].into_iter(),
        &args[..1]
    ));
    assert!(implicit::is_uninformed(
        &ctx,
        owner,
        1,
        [Some(parameter)].into_iter(),
        &args[2..]
    ));
    ctx.push_expected(Expected::Unknown);
    assert!(!implicit::is_uninformed(
        &ctx,
        owner,
        0,
        [Some(int)].into_iter(),
        &args[2..]
    ));
}

#[test]
fn branch_implicit_named_it_distinguishes_outer_shadow_inside_shadow_and_absent_target() {
    let (mut fixture, file) =
        TestDb::single_kotlin("fun f() { val it=1; consume { it }; consume { val it=2; it } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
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
    assert_eq!(lambdas.len(), 2);
    let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
    for (lambda, _) in &lambdas {
        ctx.implicit_its.insert(
            *lambda,
            Some(ImplicitIt {
                lambda: ParameterlessLambda::Own(*lambda),
                ty: Some(ty),
            }),
        );
    }
    let first = lambdas[0].0;
    let second = lambdas[1].0;
    let mut reads: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Path(path) if path.segments.len() == 1 && path.segments[0] == "it" => Some(id),
            _ => None,
        })
        .collect();
    reads.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(reads.len(), 2);
    let first_scope = ctx.bwsm.scopes.scope_of(reads[0]);
    let second_scope = ctx.bwsm.scopes.scope_of(reads[1]);
    assert!(implicit::named_in(&ctx, ParameterlessLambda::Own(first), first_scope).is_some());
    assert!(implicit::named_in(&ctx, ParameterlessLambda::Own(second), second_scope).is_none());
    let actual = implicit::implicit_it(&ctx, reads[0]).expect("unshadowed implicit it site");
    assert_eq!(actual.lambda, ParameterlessLambda::Own(first));
    assert_eq!(actual.ty, Some(ty));
    assert!(implicit::implicit_it(&ctx, reads[1]).is_none());
    assert!(implicit::implicit_it(&ctx, lambdas[0].0).is_none());
    ctx.implicit_its.insert(
        first,
        Some(ImplicitIt {
            lambda: ParameterlessLambda::Own(first),
            ty: None,
        }),
    );
    assert!(implicit::named_in(&ctx, ParameterlessLambda::Own(first), first_scope).is_none());
    ctx.implicit_its.insert(first, None);
    assert!(implicit::named_in(&ctx, ParameterlessLambda::Own(first), first_scope).is_none());
}

#[test]
fn branch_implicit_branching_frames_cover_elvis_match_try_and_nonbranch_results() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun f(x: Int?, flag: Boolean) { x ?: 1; null ?: 2; when(flag) { true -> x; else -> 1 }; when(flag) { true -> 2; else -> 3 }; try { x } catch(e: Exception) { 1 }; try { 2 } catch(e: Exception) { 3 }; if(flag) x; x }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let branches: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Elvis { .. } => Some((id, 0)),
            Expr::Match { .. } => Some((id, 1)),
            Expr::Try { .. } => Some((id, 2)),
            Expr::If {
                else_branch: None, ..
            } => Some((id, 3)),
            _ => None,
        })
        .collect();
    let mut counts = [0; 4];
    for (id, kind) in branches {
        let count = counts[kind];
        counts[kind] += 1;
        let expected = kind != 3 && count == 0;
        assert_eq!(
            implicit::informed_frame(&mut ctx, id).is_some(),
            expected,
            "kind {kind}, case {count}"
        );
    }
    assert_eq!(counts, [2, 2, 2, 1]);
    let nonbranch = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(implicit::informed_frame(&mut ctx, nonbranch).is_none());
    let (mut java, file) = TestDb::single_java("class A { int f(boolean b){ return b ? 1 : 2; } }");
    java.seal_workspace();
    let mut ctx = context(&java, file, 0);
    let if_expr = find_expr(&ctx, |e| matches!(e, Expr::If { .. }));
    assert!(implicit::informed_frame(&mut ctx, if_expr).is_none());
}
