// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn java_returning_function_shape_does_not_constrain_postponed_result() {
    with_body(
        "class C { void test() { f(() -> () -> 1); } }",
        Language::Java,
        |ctx| {
            let (_, args) = call(ctx, "f");
            let lambda = args[0];
            let id = InferVarId::new(0);
            let variable = Type::new(
                ctx.db,
                TypeKind::InferVar {
                    id,
                    flavour: InferVarFlavour::BuilderReceiver,
                },
                Nullability::NotNull,
            );
            let c = class(ctx, "C");
            let callback = function(ctx, None, &[], c, Nullability::NotNull);
            call_result_completion::record_lambda_return_postponed_bindings::<InferenceWalk>(
                ctx, lambda, variable, callback,
            );
            assert!(ctx.pcla.is_empty());
            call_result_completion::record_lambda_return_postponed_bindings::<InferenceWalk>(
                ctx, lambda, variable, c,
            );
            let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
            assert!(matches!(bounds.as_slice(), [bound] if bound.ty == c));
        },
    );
}

#[test]
fn java_non_generic_invocation_is_left_to_ordinary_completion() {
    with_body(
        "class C { void test(C c) { f(c); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let c = class(ctx, "C");
            let signature = function(ctx, None, &[c], c, Nullability::NotNull);
            let candidate = function_invoke_candidate(ctx, signature, vec![c], c);
            let result = java_invocation_completion::infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[c],
                &args,
                Applicability::Applies,
            );
            assert!(result.is_none());
            assert!(!ctx.inferred_invocations.contains(&expr));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_check_phase_retypes_poly_arguments_and_discards_trial_diagnostics() {
    with_body(
        "class A {} class B {} class C { void test() { f(inner()); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let inner = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let nested = nested_identity(ctx, inner);
            ctx.nested_calls.insert(inner, nested);
            ctx.record_lowering_facts = true;
            seed(ctx, inner, a);
            let outer_report = vlie_diagnostics::Diagnostic::new(
                DiagnosticKind::ArgumentTypeMismatch,
                ctx.expr_range(expr),
            );
            ctx.in_progress.diagnostics.push(outer_report);
            InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    assert_eq!(formal, class(ctx, "B"));
                    assert!(matches!(ctx.bwsm.body.exprs[arg], Expr::Call { .. }));
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::new(
                            DiagnosticKind::ArgumentTypeMismatch,
                            ctx.expr_range(arg),
                        ));
                    Some(formal)
                },
                || {
                    let error = Type::new_error(ctx.db);
                    java_invocation_completion::check_against_formal::<InferenceWalk>(
                        ctx, expr, inner, error, true,
                    );
                    assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(a));
                    assert!(!ctx.call_arg_targets.contains_key(&expr));
                    java_invocation_completion::check_against_formal::<InferenceWalk>(
                        ctx, expr, inner, b, true,
                    );
                },
            );
            assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(b));
            assert_eq!(ctx.call_arg_targets.get(&expr), Some(&vec![(inner, b)]));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(ctx.in_progress.diagnostics[0].range, ctx.expr_range(expr));
            // An unsuccessful attribution keeps the existing expression type.
            InferenceWalk::with_retype_poly_argument(
                |_, _, _| None,
                || {
                    java_invocation_completion::check_against_formal::<InferenceWalk>(
                        ctx, expr, inner, a, false,
                    );
                },
            );
            assert_eq!(ctx.expr_ty(inner), InferTy::Resolved(b));
            assert_eq!(ctx.call_arg_targets.get(&expr), Some(&vec![(inner, a)]));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        },
    );
}

#[test]
fn java_check_phase_records_unchecked_conversion_once_for_raw_argument() {
    with_body(
        "class A {} class Box<T> {} class C { void test(Box x) { f(x); } \
        }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let raw = class(ctx, "Box");
            let a = class(ctx, "A");
            let TypeKind::Applied { base, .. } = *raw.kind(ctx.db) else {
                panic!("Box class")
            };
            let formal = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    args: Box::new([TypeArg::Invariant(a)]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            ctx.record_lowering_facts = true;
            seed(ctx, args[0], raw);
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, expr, args[0], raw, false,
            );
            assert!(!ctx.unchecked_checked_args.contains_key(&expr));
            for _ in 0..2 {
                java_invocation_completion::check_against_formal::<InferenceWalk>(
                    ctx, expr, args[0], formal, true,
                );
                assert_eq!(
                    ctx.unchecked_checked_args.get(&expr),
                    Some(&vec![(args[0], formal)])
                );
            }
            assert_eq!(
                ctx.call_arg_targets.get(&expr),
                Some(&vec![(args[0], formal)])
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_check_phase_attributes_nested_zero_parameter_lambda_against_return_sam() {
    with_body(
        "class A {} interface Inner { A get(); } interface Outer { Inner get(); } class C { \
        void test(A a) { f(() -> () -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let outer = args[0];
            let Expr::Lambda { body: inner, .. } = ctx.bwsm.body.exprs[outer] else {
                panic!("outer lambda")
            };
            let Expr::Lambda { body: value, .. } = ctx.bwsm.body.exprs[inner] else {
                panic!("inner lambda")
            };
            let a = class(ctx, "A");
            let inner_target = class(ctx, "Inner");
            let outer_target = class(ctx, "Outer");
            let inner_shape = function(ctx, None, &[], a, Nullability::NotNull);
            let outer_shape = function(ctx, None, &[], inner_shape, Nullability::NotNull);
            seed(ctx, value, a);
            seed(ctx, inner, inner_shape);
            seed(ctx, outer, outer_shape);
            ctx.record_lowering_facts = true;
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx,
                expr,
                outer,
                outer_target,
                true,
            );
            assert_eq!(
                ctx.functional_targets[&outer].kind(ctx.db),
                outer_target.kind(ctx.db)
            );
            assert_eq!(
                ctx.functional_targets[&inner].kind(ctx.db),
                inner_target.kind(ctx.db)
            );
            assert_eq!(ctx.lambda_targets[&inner].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.lambda_inference_sites.get(&outer), Some(&expr));
            assert!(!ctx.lambda_inference_sites.contains_key(&inner));
            assert_eq!(ctx.invocation_lambda_results.get(&inner), Some(&expr));
            assert_eq!(ctx.invocation_lambda_results.get(&value), Some(&expr));
            assert!(ctx.sam_conversions.contains_key(&outer));
            assert!(ctx.sam_conversions.contains_key(&inner));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_check_phase_attributes_array_constructor_reference() {
    with_body(
        "class A {} interface F { A[] make(int n); } class C { void test() { f(A[]::new); } \
        }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "f");
            let target = class(ctx, "F");
            let a = class(ctx, "A");
            let reference = args[0];
            ctx.record_lowering_facts = true;
            java_invocation_completion::check_against_formal::<InferenceWalk>(
                ctx, expr, reference, target, false,
            );
            assert_eq!(
                ctx.call_arg_targets.get(&expr),
                Some(&vec![(reference, target)])
            );
            assert!(
                matches!(ctx.expr_ty(reference), InferTy::Resolved(ty) if matches!(ty.kind(ctx.db), TypeKind::Function { params, ret, .. } if params.len() == 1 && matches!(params[0].kind(ctx.db), TypeKind::Primitive(vlie_type_model::PrimitiveType::Int)) && matches!(ret.kind(ctx.db), TypeKind::Array(elem) if elem.kind(ctx.db) == a.kind(ctx.db))))
            );
            assert!(ctx.intrinsic_signatures.contains_key(&reference));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
