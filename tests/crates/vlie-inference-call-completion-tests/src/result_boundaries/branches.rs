// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn branch_join_reads_leaves_of_unknown_nested_branch() {
    kotlin(
        "class A; fun test(p: Boolean, q: Boolean, a: A) = if (p) if (q) a else a else \
        a",
        |ctx| {
            let branches: Vec<_> = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .filter_map(|(id, expr)| match expr {
                    Expr::If {
                        then_branch,
                        else_branch: Some(other),
                        ..
                    } => Some((id, *then_branch, *other)),
                    _ => None,
                })
                .collect();
            let (outer, inner, other) = branches
                .iter()
                .copied()
                .find(|(_, yes, _)| matches!(ctx.bwsm.body.exprs[*yes], Expr::If { .. }))
                .expect("nested conditional");
            let (_, yes, no) = branches
                .iter()
                .copied()
                .find(|(id, _, _)| *id == inner)
                .expect("inner leaves");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, inner, error);
            seed(ctx, yes, a.or_null(ctx.db));
            seed(ctx, no, a);
            seed(ctx, other, a);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, outer, [inner, other]),
                InferTy::Resolved(a.or_null(ctx.db))
            );
            // A known nested expression contributes its published result directly.
            seed(ctx, inner, a);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, outer, [inner, other]),
                InferTy::Resolved(a)
            );
        },
    );
}

#[test]
fn branch_join_completes_standalone_call_but_preserves_lambda_and_branch_contexts() {
    kotlin(
        "class A; fun test(b: Boolean, a: A) = if (b) make() else a",
        |ctx| {
            let (make, _) = call(ctx, "make");
            let (expr, other) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::If {
                        else_branch: Some(other),
                        ..
                    } => Some((id, *other)),
                    _ => None,
                })
                .expect("conditional");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, make, error);
            seed(ctx, other, a);
            let nested = nested_identity(ctx, make);
            ctx.nested_calls.insert(make, nested.clone());
            ctx.lambda_results.insert(expr);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, expr, [make, other]),
                InferTy::Resolved(a)
            );
            assert!(ctx.nested_calls.contains_key(&make));
            assert!(!ctx.in_progress.method_type_args.contains_key(&make));
            ctx.lambda_results.remove(&expr);
            ctx.kotlin_branch_results.insert(expr);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, expr, [make, other]),
                InferTy::Resolved(a)
            );
            assert!(ctx.nested_calls.contains_key(&make));
            ctx.kotlin_branch_results.remove(&expr);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, expr, [make, other]),
                InferTy::Resolved(a)
            );
            assert!(!ctx.nested_calls.contains_key(&make));
            assert_eq!(
                ctx.in_progress.method_type_args.get(&make),
                Some(&(nested.owner, vec![a]))
            );
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(a));
            assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(a));
        },
    );
}

#[test]
fn branch_join_informs_the_nested_arguments_of_a_completed_call() {
    kotlin(
        "class A; class Box<T>; fun test(b: Boolean) = if (b) wrap(make()) else known()",
        |ctx| {
            let (wrap, args) = call(ctx, "wrap");
            let (known, _) = call(ctx, "known");
            let make = args[0];
            let a = class(ctx, "A");
            let TypeKind::Applied { base, .. } = *class(ctx, "Box").kind(ctx.db) else {
                panic!("Box class")
            };
            let applied = |arg| {
                Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([TypeArg::Invariant(arg)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            };
            let error = Type::new_error(ctx.db);
            seed(ctx, wrap, applied(error));
            seed(ctx, known, a);
            for expr in [wrap, make, known] {
                ctx.kotlin_nested_no_information
                    .insert(expr, vec![(0, "T".into())]);
            }
            let variable = ctx.table.fresh_var();
            branch_join::inform_calls(ctx, [wrap], &variable);
            assert_eq!(ctx.kotlin_nested_no_information.len(), 3);
            branch_join::inform_calls(ctx, [wrap, known], &InferTy::Resolved(applied(a)));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&wrap));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&make));
            assert!(ctx.kotlin_nested_no_information.contains_key(&known));
        },
    );
}

#[test]
fn nested_completion_repeats_vararg_element_and_leaves_unmapped_arguments_open() {
    kotlin(
        "class A; class B; fun test() = outer(first(), second(), third())",
        |ctx| {
            let (_, args) = call(ctx, "outer");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let array = Type::new(ctx.db, TypeKind::Array(b), Nullability::NotNull);
            for &arg in &args {
                let nested = nested_identity(ctx, arg);
                ctx.nested_calls.insert(arg, nested);
            }
            call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &args,
            );
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
            assert_eq!(ctx.nested_calls.len(), 2);
            assert!(ctx.nested_calls.contains_key(&args[1]));
            assert!(ctx.nested_calls.contains_key(&args[2]));
            // Recreate the first retained invocation so the vararg pass must solve
            // the fixed formal as well as each repeated element.
            ctx.in_progress.method_type_args.remove(&args[0]);
            ctx.nested_calls
                .insert(args[0], nested_identity(ctx, args[0]));
            let error = Type::new_error(ctx.db);
            seed(ctx, args[0], error);
            call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a, array],
                true,
                &args,
            );
            for &arg in &args[1..] {
                assert_eq!(ctx.expr_ty(arg), InferTy::Resolved(b));
                assert_eq!(ctx.in_progress.method_type_args[&arg].1, vec![b]);
            }
            assert!(ctx.nested_calls.is_empty());
            assert_eq!(ctx.in_progress.method_type_args[&args[0]].1, vec![a]);
        },
    );
}

#[test]
fn nested_completion_retains_contradictory_constraints_for_another_target() {
    kotlin("class A; class B; fun test() = outer(inner())", |ctx| {
        let (_, args) = call(ctx, "outer");
        let inner = args[0];
        let a = class(ctx, "A");
        let b = class(ctx, "B");
        let mut nested = nested_identity(ctx, inner);
        nested.exact.push((0, a));
        ctx.nested_calls.insert(inner, nested);
        let error = Type::new_error(ctx.db);
        seed(ctx, inner, error);
        call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
            ctx,
            &[b],
            false,
            &args,
        );
        assert!(ctx.nested_calls.contains_key(&inner));
        assert!(!ctx.in_progress.method_type_args.contains_key(&inner));
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(error));
        call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
            ctx,
            &[a],
            false,
            &args,
        );
        assert!(!ctx.nested_calls.contains_key(&inner));
        assert_eq!(ctx.in_progress.method_type_args[&inner].1, vec![a]);
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
    });
}

#[test]
fn standalone_branch_retains_nullability_of_open_right_result() {
    kotlin(
        "class A; fun test(b: Boolean, a: A) = if (b) a else make()",
        |ctx| {
            let (make, _) = call(ctx, "make");
            let (expr, other) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::If { then_branch, .. } => Some((id, *then_branch)),
                    _ => None,
                })
                .expect("conditional");
            let a = class(ctx, "A");
            let nullable = a.or_null(ctx.db);
            let mut nested = nested_identity(ctx, make);
            nested.ret = nested.ret.or_null(ctx.db);
            ctx.nested_calls.insert(make, nested);
            seed(ctx, make, Type::new_error(ctx.db));
            seed(ctx, other, a);
            assert_eq!(
                branch_join::of_branches::<InferenceWalk>(ctx, expr, [other, make]),
                InferTy::Resolved(nullable)
            );
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(nullable));
            assert!(!ctx.nested_calls.contains_key(&make));
        },
    );
}

#[test]
fn branch_completion_uses_new_join_when_nested_constraints_cannot_complete() {
    kotlin(
        "class A; class B; fun test(p: Boolean, a: A) = if (p) make() else a",
        |ctx| {
            let (make, _) = call(ctx, "make");
            let expr = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| matches!(expr, Expr::If { .. }).then_some(id))
                .expect("branch");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            seed(ctx, expr, b);
            let mut nested = nested_identity(ctx, make);
            nested.exact.push((0, b));
            ctx.nested_calls.insert(make, nested);
            assert_eq!(
                branch_join::complete_nested::<InferenceWalk>(ctx, expr, InferTy::Resolved(a),),
                InferTy::Resolved(a)
            );
            assert!(ctx.nested_calls.contains_key(&make));
            assert!(!ctx.in_progress.method_type_args.contains_key(&make));
        },
    );
}

#[test]
fn nested_completion_approximates_captures_at_the_call_boundary() {
    kotlin("class A; fun test() = outer(inner())", |ctx| {
        let (_, args) = call(ctx, "outer");
        let inner = args[0];
        let a = class(ctx, "A");
        let mut nested = nested_identity(ctx, inner);
        let capture = Type::new(
            ctx.db,
            TypeKind::Captured {
                owner: nested.owner,
                index: 0,
                upper: a,
                lower: None,
                site: vlie_type_model::CaptureSite::Argument(0),
                siblings: Box::default(),
            },
            Nullability::NotNull,
        );
        nested.exact.push((0, capture));
        ctx.nested_calls.insert(inner, nested);
        let completed = call_result_completion::finalize_nested_kotlin_args_against_params::<
            InferenceWalk,
        >(ctx, &[a], false, &args);
        assert!(completed);
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
        assert_eq!(ctx.in_progress.method_type_args[&inner].1, vec![a]);
        assert!(!ctx.nested_calls.contains_key(&inner));
    });
}

#[test]
fn kotlin_nested_solution_refreshes_lambda_result_without_rewalking() {
    kotlin("class A; fun test() = outer(root { inner() })", |ctx| {
        let (_, outer_args) = call(ctx, "outer");
        let (root, root_args) = call(ctx, "root");
        let (inner, _) = call(ctx, "inner");
        let lambda = root_args[0];
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            panic!("lambda")
        };
        let a = class(ctx, "A");
        let error = Type::new_error(ctx.db);
        let mut retained_root = nested_identity(ctx, root);
        let retained_inner = nested_identity(ctx, inner);
        retained_root.pairs.push((a, a));
        retained_root
            .joined
            .push(vlie_inference_context::state::Joined {
                pair: 0,
                kind: vlie_inference_context::state::JoinedKind::Call(Box::new(
                    retained_inner.clone(),
                )),
            });
        ctx.nested_calls.insert(root, retained_root);
        ctx.nested_calls.insert(inner, retained_inner);
        ctx.kotlin_joined_lambda_results
            .insert(lambda, vec![Some(inner)]);
        seed(
            ctx,
            lambda,
            function(ctx, None, &[], error, Nullability::NotNull),
        );
        seed(ctx, body, error);
        seed(ctx, inner, error);
        assert!(
            call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                ctx,
                &[a],
                false,
                &outer_args,
            )
        );
        assert_eq!(ctx.expr_ty(root), InferTy::Resolved(a));
        assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
        assert_eq!(ctx.expr_ty(body), InferTy::Resolved(a));
        assert_eq!(
            ctx.expr_ty(lambda),
            InferTy::Resolved(function(ctx, None, &[], a, Nullability::NotNull)),
        );
    });
}

#[test]
fn standalone_elvis_completes_nullable_left_without_widening_join() {
    kotlin("class A; fun test(a: A) = make() ?: a", |ctx| {
        let (make, _) = call(ctx, "make");
        let (expr, fallback) = ctx
            .bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| match expr {
                Expr::Elvis { fallback, .. } => Some((id, *fallback)),
                _ => None,
            })
            .expect("Elvis expression");
        let a = class(ctx, "A");
        let mut nested = nested_identity(ctx, make);
        nested.ret = nested.ret.or_null(ctx.db);
        ctx.nested_calls.insert(make, nested);
        seed(ctx, make, Type::new_error(ctx.db));
        seed(ctx, fallback, a);
        let result = branch_join::complete_nested::<InferenceWalk>(ctx, expr, InferTy::Resolved(a));
        assert_eq!(result, InferTy::Resolved(a));
        assert_eq!(ctx.expr_ty(make), InferTy::Resolved(a.or_null(ctx.db)));
        assert_eq!(ctx.expr_ty(expr), InferTy::Resolved(a));
        assert!(!ctx.nested_calls.contains_key(&make));
    });
}
