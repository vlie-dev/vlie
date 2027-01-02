// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    invocation_and_lambda_attribution as attribution, kotlin_call_postponed,
};
use vlie_inference_context::{InferenceContext, PostStep, Step, state::CallCandidates};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb, inference::context_for_function};
use vlie_type_model::{InferTy, Nullability, TypeKind};

use crate::setup::{class, function, seed};

fn with_delegation(
    source: &str,
    test: impl for<'db> FnOnce(&mut InferenceContext<'db>, ExprId<'db>, &str, &[ExprId<'db>]),
) {
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_lang(source, Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let body_owner = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|&func| {
            let body = vlie_hir_queries::function_body(db, func);
            body.body.constructor_delegations.iter().any(|(expr, _)| {
                matches!(&body.body.exprs[*expr], Expr::Call { args, .. }
                    if args.iter().any(|arg| matches!(body.body.exprs[*arg], Expr::Lambda { .. })))
            })
        })
        .expect("delegation with a callback");
    let mut ctx = context_for_function(db, sf, body_owner);
    let (expr, name, args) = ctx
        .bwsm
        .body
        .constructor_delegations
        .iter()
        .find_map(|(expr, _)| match &ctx.bwsm.body.exprs[*expr] {
            Expr::Call {
                method_name, args, ..
            } if args
                .iter()
                .any(|arg| matches!(ctx.bwsm.body.exprs[*arg], Expr::Lambda { .. })) =>
            {
                Some((*expr, method_name.to_string(), args.to_vec()))
            }
            _ => None,
        })
        .expect("delegated call");
    test(&mut ctx, expr, &name, &args);
}

#[test]
fn review_delegation_superclass_generic_parameter_supplies_lambda_target() {
    with_delegation(
        "class A; open class Parent<T>(val callback: (T) -> T); \
         class Child : Parent<A>({ it })",
        |ctx, expr, name, args| {
            let a = class(ctx, "A");
            let parent =
                vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Parent")[0];
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let CallCandidates::Functions(candidates) =
                attribution::call_candidates::<InferenceWalk>(ctx, expr, None, name, args, &[None])
            else {
                panic!("delegated constructor candidates")
            };
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].params, vec![callback]);
            assert!(
                matches!(candidates[0].name, ResolvedName::Member { owner, .. } if owner == parent)
            );
            let targets = attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                name,
                args,
                &[None],
            )
            .expect("constructor callback target");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(callback)));
            assert_eq!(
                attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    name,
                    args,
                    &[None],
                ),
                vec![false],
            );
        },
    );
}

#[test]
fn review_delegation_this_constructor_keeps_declaring_class_type_parameter() {
    with_delegation(
        "class Host<T>(val callback: (T) -> T) { constructor() : this({ it }) }",
        |ctx, expr, name, args| {
            let host = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Host")[0];
            let CallCandidates::Functions(candidates) =
                attribution::call_candidates::<InferenceWalk>(ctx, expr, None, name, args, &[None])
            else {
                panic!("delegated constructor candidates")
            };
            assert_eq!(candidates.len(), 1);
            assert!(
                matches!(candidates[0].name, ResolvedName::Member { owner, .. } if owner == host)
            );
            let targets = attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                name,
                args,
                &[None],
            )
            .expect("constructor callback target");
            let Some(InferTy::Resolved(ty)) = targets.types[0].ty() else {
                panic!("function target")
            };
            let TypeKind::Function { params, ret, .. } = ty.kind(ctx.db) else {
                panic!("function signature")
            };
            assert_eq!(params.as_ref(), [*ret]);
            assert!(
                matches!(ret.kind(ctx.db), TypeKind::TypeParam { owner, index: 0 } if *owner == host)
            );
        },
    );
}

#[test]
fn review_delegation_named_arguments_map_callback_and_plain_formal_in_source_order() {
    with_delegation(
        "class A; open class Parent<T>(val value: T, val callback: (T) -> T); \
         class Child : Parent<A>(callback = { it }, value = A())",
        |ctx, expr, name, args| {
            let a = class(ctx, "A");
            assert!(matches!(ctx.bwsm.body.exprs[args[0]], Expr::Lambda { .. }));
            seed(ctx, args[1], a);
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let targets = attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                name,
                args,
                &[None, Some(a)],
            )
            .expect("mapped constructor targets");
            assert_eq!(targets.types[0].ty(), Some(&InferTy::Resolved(callback)));
            assert_eq!(targets.types[1].ty(), Some(&InferTy::Resolved(a)));
            assert_eq!(
                attribution::positions_candidates_disagree_on::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    name,
                    args,
                    &[None, Some(a)],
                ),
                vec![false, false],
            );
        },
    );
}

#[test]
fn review_delegation_vararg_constructor_supplies_element_target_to_every_callback() {
    with_delegation(
        "class A; open class Parent(vararg f: (A) -> A); \
         class Child : Parent({ it }, { it })",
        |ctx, expr, name, args| {
            let a = class(ctx, "A");
            let callback = function(ctx, None, &[a], a, Nullability::NotNull);
            let targets = attribution::resolve_call_targets::<InferenceWalk>(
                ctx,
                expr,
                None,
                name,
                args,
                &[None, None],
            )
            .expect("both callback targets");
            assert_eq!(targets.types.len(), 2);
            for (position, target) in targets.types.iter().enumerate() {
                assert_eq!(
                    target.ty(),
                    Some(&InferTy::Resolved(callback)),
                    "{position}"
                );
            }
            let mut steps = Vec::new();
            kotlin_call_postponed::complete_kotlin_call::<InferenceWalk>(
                ctx, &mut steps, expr, false,
            );
            assert!(matches!(steps.pop(), Some(Step::PushExpected(expected))
                if expected.ty() == Some(&InferTy::Resolved(callback))));
            assert!(matches!(steps.pop(), Some(Step::Eval(id)) if id == args[0]));
            assert!(matches!(steps.pop(), Some(Step::PopExpected)));
            assert!(
                matches!(steps.pop(), Some(Step::Post(PostStep::CompleteKotlinCall {
                expr: id, resumed: false,
            })) if id == expr)
            );
        },
    );
}

#[test]
fn review_delegation_refuses_constructor_with_unmapped_argument() {
    with_delegation(
        "class A; open class Parent(f: (A) -> A); \
         class Child : Parent({ it }, { it })",
        |ctx, expr, name, args| {
            let CallCandidates::Functions(candidates) = attribution::call_candidates::<InferenceWalk>(
                ctx,
                expr,
                None,
                name,
                args,
                &[None, None],
            ) else {
                panic!("constructor level")
            };
            assert!(candidates.is_empty());
            assert!(
                attribution::resolve_call_targets::<InferenceWalk>(
                    ctx,
                    expr,
                    None,
                    name,
                    args,
                    &[None, None],
                )
                .is_none()
            );
        },
    );
}
