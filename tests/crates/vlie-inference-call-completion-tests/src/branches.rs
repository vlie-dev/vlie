// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_call_completion::{branch_join, call_result_completion};
use vlie_inference_context::state::{Joined, JoinedKind, NestedCall};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, kotlin, owner, seed};

#[test]
fn branch_join_ignores_error_but_not_nullability_in_either_order() {
    kotlin(
        "class A; fun test(b: Boolean, x: A, y: A?) = if (b) x else y",
        |ctx| {
            let (expr, yes, no) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, e)| match e {
                    Expr::If {
                        then_branch,
                        else_branch: Some(other),
                        ..
                    } => Some((id, *then_branch, *other)),
                    _ => None,
                })
                .expect("branch");
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            let error = Type::new_error(ctx.db);
            for (lhs, rhs, expected) in [
                (error, a, a),
                (a, error, a),
                (error, error, error),
                (a, nullable, nullable),
                (nullable, a, nullable),
            ] {
                seed(ctx, yes, lhs);
                seed(ctx, no, rhs);
                assert_eq!(
                    branch_join::of_branches::<InferenceWalk>(ctx, expr, [yes, no]),
                    InferTy::Resolved(expected),
                    "{lhs:?} and {rhs:?}"
                );
            }
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, expr, []),
                InferTy::Resolved(error)
            );
        },
    );
}

#[test]
fn standalone_join_keeps_open_variable_and_does_not_consume_enclosing_argument() {
    kotlin(
        "class A; fun test(b: Boolean, x: A) { outer(if (b) inner() else x) }",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let expr = args[0];
            let (inner, _) = call(ctx, "inner");
            let a = class(ctx, "A");
            let open = ctx.table.fresh_var();
            let owner = owner(ctx);
            ctx.nested_calls.insert(
                inner,
                NestedCall {
                    call: inner,
                    owner,
                    declared_bounds: Vec::new(),
                    pairs: Vec::new(),
                    joined: Vec::new(),
                    ret: a,
                    throws: Vec::new(),
                    exact: Vec::new(),
                    recorded: Vec::new(),
                    pending: Vec::new(),
                },
            );
            assert_eq!(
                branch_join::complete_nested::<InferenceWalk>(ctx, expr, open.clone()),
                open
            );
            assert_eq!(
                branch_join::complete_nested::<InferenceWalk>(ctx, expr, InferTy::Resolved(a)),
                InferTy::Resolved(a)
            );
            assert!(ctx.nested_calls.contains_key(&inner));
        },
    );
}

#[test]
fn joined_type_clears_only_completed_generic_call_information() {
    kotlin(
        "class Box<T>; class A; fun test(b: Boolean) = if (b) make() else known()",
        |ctx| {
            let (make, _) = call(ctx, "make");
            let (known, _) = call(ctx, "known");
            let a = class(ctx, "A");
            let box_id = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", "Box")[0];
            let applied = |arg| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: box_id,
                        args: Box::new([TypeArg::Invariant(arg)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let open = applied(Type::new_error(ctx.db));
            let joined = applied(a);
            seed(ctx, make, open);
            seed(ctx, known, a);
            for call in [make, known] {
                ctx.kotlin_nested_no_information
                    .insert(call, vec![(0, "T".into())]);
            }
            branch_join::inform_calls(ctx, [make, known], &InferTy::Resolved(open));
            assert!(ctx.kotlin_nested_no_information.contains_key(&make));
            branch_join::inform_calls(ctx, [make, known], &InferTy::Resolved(joined));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&make));
            assert!(ctx.kotlin_nested_no_information.contains_key(&known));
        },
    );
}

#[test]
fn elvis_refresh_removes_only_left_nullability() {
    kotlin(
        "class A; fun test(x: A?, y: A?) = outer(root(child(), x ?: y))",
        |ctx| {
            let (_, outer_args) = call(ctx, "outer");
            let (root, root_args) = call(ctx, "root");
            let child = root_args[0];
            let expr = root_args[1];
            let Expr::Elvis {
                expr: lhs,
                fallback: rhs,
            } = ctx.bwsm.body.exprs[expr]
            else {
                panic!("Elvis argument")
            };
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            let error = Type::new_error(ctx.db);
            let owner = owner(ctx);
            let variable = Type::new(
                ctx.db,
                TypeKind::TypeParam { owner, index: 0 },
                Nullability::NotNull,
            );
            let nested = |call| NestedCall {
                call,
                owner,
                declared_bounds: vec![Vec::new()],
                pairs: Vec::new(),
                joined: Vec::new(),
                ret: variable,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            };
            for (left, right, expected) in [
                (nullable, a, a),
                (nullable, nullable, nullable),
                (nullable, error, a),
                (error, error, nullable),
            ] {
                seed(ctx, lhs, left);
                seed(ctx, rhs, right);
                seed(ctx, expr, nullable);
                let child_call = nested(child);
                ctx.nested_calls.insert(child, child_call.clone());
                ctx.nested_calls.insert(
                    root,
                    NestedCall {
                        pairs: vec![(a, a), (nullable, nullable)],
                        joined: vec![Joined {
                            pair: 0,
                            kind: JoinedKind::Call(Box::new(child_call)),
                        }],
                        ..nested(root)
                    },
                );
                call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[a],
                    false,
                    &outer_args,
                );
                assert_eq!(ctx.expr_ty(root), InferTy::Resolved(a));
                assert_eq!(ctx.expr_ty(child), InferTy::Resolved(a));
                assert_eq!(
                    ctx.expr_ty(expr),
                    InferTy::Resolved(expected),
                    "{left:?} and {right:?}"
                );
            }
        },
    );
}

#[test]
fn nested_lambda_results_bind_only_after_incomplete_calls_are_removed() {
    kotlin("fun test() { g() }", |ctx| {
        let (result, _) = call(ctx, "g");
        let lambda = ctx.bwsm.body.body_expr.expect("body");
        let id = InferVarId::new(7);
        let expected = Type::new(
            ctx.db,
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let actual = Type::new_unit(ctx.db);
        ctx.kotlin_joined_lambda_results
            .insert(lambda, vec![None, Some(result)]);
        let owner = owner(ctx);
        ctx.nested_calls.insert(
            result,
            NestedCall {
                call: result,
                owner,
                declared_bounds: Vec::new(),
                pairs: Vec::new(),
                joined: Vec::new(),
                ret: actual,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            },
        );
        call_result_completion::record_lambda_return_postponed_bindings::<InferenceWalk>(
            ctx, lambda, expected, actual,
        );
        assert!(ctx.pcla.is_empty());
        ctx.nested_calls.remove(&result);
        call_result_completion::record_lambda_return_postponed_bindings::<InferenceWalk>(
            ctx, lambda, expected, actual,
        );
        let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
        assert!(
            matches!(bounds.as_slice(), [only] if only.ty == actual),
            "{bounds:?}"
        );
    });
}

#[test]
fn nested_argument_completes_against_its_enclosing_formal() {
    kotlin("class A; fun test() = outer(inner())", |ctx| {
        let (inner, _) = call(ctx, "inner");
        let (_, args) = call(ctx, "outer");
        let owner = owner(ctx);
        let variable = Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let a = class(ctx, "A");
        ctx.nested_calls.insert(
            inner,
            NestedCall {
                call: inner,
                owner,
                declared_bounds: vec![Vec::new()],
                pairs: Vec::new(),
                joined: Vec::new(),
                ret: variable,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            },
        );
        call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
            ctx,
            &[],
            false,
            &args,
        );
        assert!(ctx.nested_calls.contains_key(&inner));
        assert!(!ctx.in_progress.method_type_args.contains_key(&inner));
        call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
            ctx,
            &[a],
            false,
            &args,
        );
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
        assert_eq!(
            ctx.in_progress.method_type_args.get(&inner),
            Some(&(owner, vec![a]))
        );
        assert!(!ctx.nested_calls.contains_key(&inner));
    });
}
