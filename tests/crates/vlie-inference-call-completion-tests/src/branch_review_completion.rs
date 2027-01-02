// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_call_completion::{branch_join, call_result_completion};
use vlie_inference_context::{
    InferenceContext,
    state::{Joined, JoinedKind},
};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::lambda_review_results::open_call;
use crate::setup::{call, class, function, kotlin, seed};

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, ty: Type<'db>) -> Type<'db> {
    let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([TypeArg::Invariant(ty)]),
        },
        Nullability::NotNull,
    )
}

#[test]
fn review_branch_informed_subtype_reads_parameterized_base_of_join() {
    kotlin(
        "class A; open class Base<T>; class Sub<T> : Base<T>(); class Other<T>; \
         fun test(b: Boolean) = if (b) open(inner()) else unrelated()",
        |ctx| {
            let (open, args) = call(ctx, "open");
            let (unrelated, _) = call(ctx, "unrelated");
            let inner = args[0];
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            let sub = applied(ctx, "Sub", error);
            let other = applied(ctx, "Other", error);
            seed(ctx, open, sub);
            seed(ctx, unrelated, other);
            seed(ctx, inner, error);
            for expr in [open, inner, unrelated] {
                ctx.kotlin_nested_no_information
                    .insert(expr, vec![(0, "T".into())]);
            }
            let target = applied(ctx, "Base", a);
            branch_join::inform_calls(ctx, [open, unrelated], &InferTy::Resolved(target));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&open));
            assert!(!ctx.kotlin_nested_no_information.contains_key(&inner));
            assert!(ctx.kotlin_nested_no_information.contains_key(&unrelated));
            assert_eq!(ctx.expr_ty(open), InferTy::Resolved(sub));
            assert_eq!(ctx.expr_ty(unrelated), InferTy::Resolved(other));
        },
    );
}

#[test]
fn review_branch_when_and_try_complete_calls_inside_value_wrappers() {
    for source in [
        "class A; fun test(b: Boolean) = when { b -> { make() }; else -> known() }",
        "class A; class E; fun test() = try { make() } catch (e: E) { known() }",
    ] {
        kotlin(source, |ctx| {
            let (make, _) = call(ctx, "make");
            let (known, _) = call(ctx, "known");
            let branch = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, expr)| {
                    matches!(expr, Expr::Match { .. } | Expr::Try { .. }).then_some(id)
                })
                .expect("branch expression");
            let a = class(ctx, "A");
            let error = Type::new_error(ctx.db);
            seed(ctx, make, error);
            seed(ctx, known, a);
            seed(ctx, branch, error);
            let retained = open_call(ctx, make);
            let owner = retained.owner;
            ctx.nested_calls.insert(make, retained);
            let result =
                branch_join::complete_nested::<InferenceWalk>(ctx, branch, InferTy::Resolved(a));
            assert_eq!(result, InferTy::Resolved(a), "{source}");
            assert_eq!(ctx.expr_ty(make), InferTy::Resolved(a), "{source}");
            assert_eq!(ctx.expr_ty(known), InferTy::Resolved(a), "{source}");
            assert_eq!(ctx.expr_ty(branch), InferTy::Resolved(a), "{source}");
            assert_eq!(
                ctx.in_progress.method_type_args[&make],
                (owner, vec![a]),
                "{source}"
            );
            assert!(!ctx.nested_calls.contains_key(&make), "{source}");
        });
    }
}

#[test]
fn review_branch_refresh_preserves_explicit_unit_and_fixed_sam_result_types() {
    for case in ["explicit", "unit", "sam_fixed", "sam_open", "function_open"] {
        let source = if case == "explicit" {
            "open class A; class B : A(); fun interface Sam<T> { fun get(): T }; \
             fun test() = outer(root(fun(): A = inner()))"
        } else {
            "open class A; class B : A(); fun interface Sam<T> { fun get(): T }; \
             fun test() = outer(root { inner() })"
        };
        kotlin(source, |ctx| {
            let outer_args = call(ctx, "outer").1;
            let (root, root_args) = call(ctx, "root");
            let (inner, _) = call(ctx, "inner");
            let lambda = root_args[0];
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
                panic!("lambda")
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let error = Type::new_error(ctx.db);
            let unit = ctx.unit_type();
            let fn_ty = |result| function(ctx, None, &[], result, Nullability::NotNull);
            let (initial, expected) = match case {
                "explicit" => (fn_ty(a), fn_ty(a)),
                "unit" => (fn_ty(unit), fn_ty(unit)),
                "sam_fixed" => (applied(ctx, "Sam", a), applied(ctx, "Sam", a)),
                "sam_open" => (applied(ctx, "Sam", error), applied(ctx, "Sam", b)),
                "function_open" => (fn_ty(error), fn_ty(b)),
                _ => unreachable!("fixture variant"),
            };
            let retained_inner = open_call(ctx, inner);
            let mut retained_root = open_call(ctx, root);
            retained_root.pairs.push((b, b));
            retained_root.joined.push(Joined {
                pair: 0,
                kind: JoinedKind::Call(Box::new(retained_inner.clone())),
            });
            ctx.nested_calls.insert(root, retained_root);
            ctx.nested_calls.insert(inner, retained_inner);
            ctx.kotlin_joined_lambda_results
                .insert(lambda, vec![Some(inner)]);
            seed(ctx, lambda, initial);
            seed(ctx, inner, error);
            seed(ctx, body, error);
            assert!(
                call_result_completion::finalize_nested_kotlin_args_against_params::<InferenceWalk>(
                    ctx,
                    &[b],
                    false,
                    &outer_args,
                ),
                "{case}",
            );
            assert_eq!(ctx.expr_ty(root), InferTy::Resolved(b), "{case}");
            assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(b), "{case}");
            assert_eq!(ctx.expr_ty(body), InferTy::Resolved(b), "{case}");
            assert_eq!(ctx.expr_ty(lambda), InferTy::Resolved(expected), "{case}");
            assert!(
                ctx.in_progress.method_type_args.contains_key(&inner),
                "{case}"
            );
        });
    }
}
