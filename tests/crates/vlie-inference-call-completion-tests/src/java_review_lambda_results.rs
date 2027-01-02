// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::java_invocation_completion::check_against_formal;
use vlie_inference_context::{InferenceContext, state::NestedCall};
use vlie_inference_receiver_lookup::call_site::invocation_is_unchecked;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::setup::{call, class, function, owner, seed, with_body};

fn lambda_body<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda argument");
    };
    body
}

fn native_lambda<'db>(ctx: &mut InferenceContext<'db>, lambda: ExprId<'db>, result: Type<'db>) {
    let native = function(ctx, None, &[], result, Nullability::NotNull);
    seed(ctx, lambda, native);
}

fn native_result<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>, expected: Type<'db>) {
    let InferTy::Resolved(ty) = ctx.expr_ty(lambda) else {
        panic!("resolved native lambda");
    };
    let TypeKind::Function { params, ret, .. } = ty.kind(ctx.db) else {
        panic!("native function shape");
    };
    assert!(params.is_empty());
    assert_eq!(ret.kind(ctx.db), expected.kind(ctx.db));
}

fn leaf_kind<'db>(ctx: &InferenceContext<'db>, leaf: ExprId<'db>, expected: Type<'db>) {
    let InferTy::Resolved(ty) = ctx.expr_ty(leaf) else {
        panic!("resolved leaf");
    };
    assert_eq!(ty.kind(ctx.db), expected.kind(ctx.db));
}

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[Type<'db>]) -> Type<'db> {
    let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: args.iter().copied().map(TypeArg::Invariant).collect(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn java_review_reference_conditional_lambda_result_gets_final_sam_target() {
    with_body(
        "class Base {} class A extends Base {} class B extends Base {} \
         interface F { Base get(); } class C { void test(boolean p, A a, B b) \
         { run(() -> p ? a : b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let result = lambda_body(ctx, lambda);
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[result]
            else {
                panic!("reference conditional");
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let base = class(ctx, "Base");
            let target = class(ctx, "F");
            seed(ctx, then_branch, a);
            seed(ctx, other, b);
            seed(ctx, result, a);
            native_lambda(ctx, lambda, a);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            leaf_kind(ctx, result, base);
            leaf_kind(ctx, then_branch, a);
            leaf_kind(ctx, other, b);
            native_result(ctx, lambda, base);
            assert_eq!(ctx.invocation_lambda_results[&result], expr);
            assert_eq!(ctx.invocation_lambda_results[&then_branch], expr);
            assert_eq!(ctx.invocation_lambda_results[&other], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert_eq!(ctx.lambda_targets[&lambda].kind(ctx.db), base.kind(ctx.db));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(lambda, target)]);
            assert!(ctx.sam_conversions.contains_key(&lambda));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_numeric_conditional_result_preserves_promoted_primitive_type() {
    with_body(
        "interface F { double get(); } class C { void test(boolean p, int a, long b) \
         { run(() -> p ? a : b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let result = lambda_body(ctx, lambda);
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[result]
            else {
                panic!("numeric conditional");
            };
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
            let double = Type::new_primitive(ctx.db, PrimitiveType::Double);
            let target = class(ctx, "F");
            seed(ctx, then_branch, int);
            seed(ctx, other, long);
            seed(ctx, result, long);
            native_lambda(ctx, lambda, long);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, false);
            leaf_kind(ctx, result, long);
            leaf_kind(ctx, then_branch, int);
            leaf_kind(ctx, other, long);
            native_result(ctx, lambda, double);
            assert_eq!(ctx.invocation_lambda_results[&result], expr);
            assert!(!ctx.invocation_lambda_results.contains_key(&then_branch));
            assert!(!ctx.invocation_lambda_results.contains_key(&other));
            assert!(!ctx.lambda_inference_sites.contains_key(&lambda));
            assert_eq!(
                ctx.lambda_targets[&lambda].kind(ctx.db),
                double.kind(ctx.db)
            );
            assert!(ctx.sam_conversions.contains_key(&lambda));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_unknown_conditional_operand_prevents_target_rewrite_of_result() {
    with_body(
        "class A {} interface F { A get(); } class C { void test(boolean p, A a) \
         { run(() -> p ? a : missing); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let result = lambda_body(ctx, lambda);
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[result]
            else {
                panic!("conditional");
            };
            let a = class(ctx, "A");
            let target = class(ctx, "F");
            let error = Type::new_error(ctx.db);
            seed(ctx, then_branch, a);
            seed(ctx, other, error);
            seed(ctx, result, error);
            native_lambda(ctx, lambda, error);
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, false);
            leaf_kind(ctx, result, error);
            leaf_kind(ctx, then_branch, a);
            leaf_kind(ctx, other, error);
            native_result(ctx, lambda, a);
            assert_eq!(ctx.invocation_lambda_results[&result], expr);
            assert_eq!(ctx.invocation_lambda_results[&then_branch], expr);
            assert_eq!(ctx.invocation_lambda_results[&other], expr);
            assert!(ctx.call_arg_targets.is_empty());
            assert!(ctx.sam_conversions.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_switch_expression_lambda_result_records_final_target_and_each_yield() {
    with_body(
        "class Base {} class A extends Base {} class B extends Base {} \
         interface F { Base get(); } class C { void test(int n, A a, B b) \
         { run(() -> switch(n) { case 0 -> { yield a; } default -> b; }); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let result = lambda_body(ctx, lambda);
            let Expr::Match {
                ref arms,
                is_expression: true,
                ..
            } = ctx.bwsm.body.exprs[result]
            else {
                panic!("switch expression");
            };
            let leaves = vlie_inference_context::context::switch_results(&ctx.bwsm.body, arms);
            assert_eq!(leaves.len(), 2);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let base = class(ctx, "Base");
            let target = class(ctx, "F");
            seed(ctx, leaves[0], a);
            seed(ctx, leaves[1], b);
            seed(ctx, result, a);
            native_lambda(ctx, lambda, a);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            leaf_kind(ctx, result, base);
            leaf_kind(ctx, leaves[0], a);
            leaf_kind(ctx, leaves[1], b);
            native_result(ctx, lambda, base);
            assert_eq!(ctx.invocation_lambda_results[&result], expr);
            assert_eq!(ctx.invocation_lambda_results[&leaves[0]], expr);
            assert_eq!(ctx.invocation_lambda_results[&leaves[1]], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert_eq!(ctx.lambda_targets[&lambda].kind(ctx.db), base.kind(ctx.db));
            assert_eq!(ctx.call_arg_targets[&expr], vec![(lambda, target)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_switch_throw_arm_adds_no_lambda_result_fact() {
    with_body(
        "class Base {} class A extends Base {} interface F { Base get(); } \
         class C { void test(int n, A a, RuntimeException e) \
         { run(() -> switch(n) { case 0 -> a; default -> throw e; }); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let result = lambda_body(ctx, lambda);
            let Expr::Match {
                ref arms,
                is_expression: true,
                ..
            } = ctx.bwsm.body.exprs[result]
            else {
                panic!("switch expression");
            };
            let branch = arms[1].body;
            assert!(matches!(ctx.bwsm.body.exprs[branch], Expr::Throw(_)));
            let leaves = vlie_inference_context::context::switch_results(&ctx.bwsm.body, arms);
            assert_eq!(leaves.len(), 1);
            let base = class(ctx, "Base");
            let a = class(ctx, "A");
            let target = class(ctx, "F");
            seed(ctx, leaves[0], a);
            seed(ctx, result, a);
            let never = Type::new_never(ctx.db, Nullability::NotNull);
            seed(ctx, branch, never);
            native_lambda(ctx, lambda, a);
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, false);
            leaf_kind(ctx, result, base);
            leaf_kind(ctx, leaves[0], a);
            leaf_kind(ctx, branch, never);
            assert_eq!(ctx.invocation_lambda_results[&leaves[0]], expr);
            assert!(!ctx.invocation_lambda_results.contains_key(&branch));
            assert_eq!(ctx.lambda_targets[&lambda].kind(ctx.db), base.kind(ctx.db));
            assert!(!invocation_is_unchecked(ctx, expr));
        },
    );
}

#[test]
fn java_review_standalone_raw_lambda_result_marks_invocation_not_argument() {
    with_body(
        "class A {} class Box<T> {} interface F { Box<A> get(); } \
         class C { void test(Box box) { run(() -> box); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let leaf = lambda_body(ctx, lambda);
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            let target = class(ctx, "F");
            seed(ctx, leaf, raw);
            native_lambda(ctx, lambda, raw);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            assert!(invocation_is_unchecked(ctx, expr));
            assert!(!ctx.unchecked_checked_args.contains_key(&expr));
            assert_eq!(ctx.invocation_lambda_results[&leaf], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            leaf_kind(ctx, leaf, raw);
            let TypeKind::Applied { args, .. } = ctx.lambda_targets[&lambda].kind(ctx.db) else {
                panic!("instantiated return");
            };
            assert!(
                matches!(args.as_ref(), [TypeArg::Invariant(t)] if t.kind(ctx.db) == a.kind(ctx.db))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_propagated_lambda_raw_value_preserves_target_without_unchecked_flag() {
    with_body(
        "class A {} class Box<T> {} interface F { Box<A> get(); } \
         class C { void test(Box box) { run(() -> box); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let leaf = lambda_body(ctx, lambda);
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            let target = class(ctx, "F");
            seed(ctx, leaf, raw);
            native_lambda(ctx, lambda, raw);
            ctx.propagated_invocations.insert(expr);
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(ctx.invocation_lambda_results[&leaf], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            leaf_kind(ctx, leaf, raw);
            assert!(matches!(ctx.lambda_targets[&lambda].kind(ctx.db),
                TypeKind::Applied { args, .. } if matches!(args.as_ref(),
                    [TypeArg::Invariant(t)] if t.kind(ctx.db) == a.kind(ctx.db))));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_method_reference_lambda_result_checks_nested_sam_and_raw_return() {
    with_body(
        "class A {} class Box<T> {} interface Inner { Box<A> get(); } \
         interface Outer { Inner get(); } class C { static Box raw() { return null; } \
         void test() { run(() -> C::raw); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let leaf = lambda_body(ctx, lambda);
            let Expr::MethodRef { receiver, .. } = ctx.bwsm.body.exprs[leaf] else {
                panic!("reference result");
            };
            let c = class(ctx, "C");
            if let Some(receiver) = receiver {
                let TypeKind::Applied { base, .. } = *c.kind(ctx.db) else {
                    panic!("class qualifier");
                };
                seed(ctx, receiver, c);
                ctx.in_progress.record_type_name(receiver, base);
            }
            let target = class(ctx, "Outer");
            let inner = class(ctx, "Inner");
            let raw = class(ctx, "Box");
            native_lambda(ctx, lambda, inner);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            assert!(invocation_is_unchecked(ctx, expr));
            assert_eq!(ctx.invocation_lambda_results[&leaf], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(leaf)
                    .is_some_and(Option::is_some)
            );
            assert_eq!(
                ctx.functional_targets[&leaf].kind(ctx.db),
                inner.kind(ctx.db)
            );
            let signature = ctx.intrinsic_signatures[&leaf];
            assert!(
                matches!(signature.kind(ctx.db), TypeKind::Function { params, ret, .. }
                if params.is_empty() && ret.kind(ctx.db) == raw.kind(ctx.db))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_propagated_lambda_reference_does_not_repeat_unchecked_reduction() {
    with_body(
        "class A {} class Box<T> {} interface Inner { Box<A> get(); } \
         interface Outer { Inner get(); } class C { static Box raw() { return null; } \
         void test() { run(() -> C::raw); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let leaf = lambda_body(ctx, lambda);
            let Expr::MethodRef { receiver, .. } = ctx.bwsm.body.exprs[leaf] else {
                panic!("reference result");
            };
            let c = class(ctx, "C");
            if let Some(receiver) = receiver {
                let TypeKind::Applied { base, .. } = *c.kind(ctx.db) else {
                    panic!("class qualifier");
                };
                seed(ctx, receiver, c);
                ctx.in_progress.record_type_name(receiver, base);
            }
            let target = class(ctx, "Outer");
            let inner = class(ctx, "Inner");
            native_lambda(ctx, lambda, inner);
            ctx.propagated_invocations.insert(expr);
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(ctx.invocation_lambda_results[&leaf], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(leaf)
                    .is_some_and(Option::is_some)
            );
            assert_eq!(
                ctx.functional_targets[&leaf].kind(ctx.db),
                inner.kind(ctx.db)
            );
            assert!(ctx.intrinsic_signatures.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_void_lambda_result_never_retypes_nested_poly_call() {
    with_body(
        "class A {} interface F { void run(); } class C { void test() \
         { run(() -> inner()); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let (leaf, _) = call(ctx, "inner");
            assert_eq!(lambda_body(ctx, lambda), leaf);
            let a = class(ctx, "A");
            let target = class(ctx, "F");
            let ret = ctx.unit_type();
            let retained = NestedCall {
                call: leaf,
                owner: owner(ctx),
                declared_bounds: Vec::new(),
                pairs: Vec::new(),
                joined: Vec::new(),
                ret: a,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            };
            ctx.nested_calls.insert(leaf, retained);
            seed(ctx, leaf, a);
            native_lambda(ctx, lambda, a);
            check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true);
            assert!(ctx.nested_calls.contains_key(&leaf));
            leaf_kind(ctx, leaf, a);
            native_result(ctx, lambda, ret);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert!(!ctx.invocation_lambda_results.contains_key(&leaf));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_poly_lambda_result_retype_marks_its_erased_return_unchecked() {
    with_body(
        "class A {} class Box<T> {} interface F { Box<A> get(); } \
         class C { void test() { run(() -> inner()); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let lambda = args[0];
            let (leaf, _) = call(ctx, "inner");
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            let target = class(ctx, "F");
            let resolved = applied(ctx, "Box", &[a]);
            let retained = NestedCall {
                call: leaf,
                owner: owner(ctx),
                declared_bounds: Vec::new(),
                pairs: Vec::new(),
                joined: Vec::new(),
                ret: raw,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            };
            ctx.nested_calls.insert(leaf, retained);
            seed(ctx, leaf, Type::new_error(ctx.db));
            native_lambda(ctx, lambda, raw);
            InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (leaf, _) = call(ctx, "inner");
                    assert_eq!(arg, leaf);
                    let a = class(ctx, "A");
                    let TypeKind::Applied { args, .. } = formal.kind(ctx.db) else {
                        panic!("instantiated lambda result");
                    };
                    assert!(matches!(args.as_ref(), [TypeArg::Invariant(t)]
                        if t.kind(ctx.db) == a.kind(ctx.db)));
                    assert!(ctx.nested_calls.remove(&leaf).is_some());
                    ctx.in_progress.diagnostics.push(Diagnostic::new(
                        DiagnosticKind::ArgumentTypeMismatch,
                        ctx.expr_diagnostic_range(arg),
                    ));
                    Some(class(ctx, "Box"))
                },
                || check_against_formal::<InferenceWalk>(ctx, expr, lambda, target, true),
            );
            assert!(!ctx.nested_calls.contains_key(&leaf));
            leaf_kind(ctx, leaf, raw);
            // The body supplies a raw value, but the contextual lambda has
            // the instantiated result and the invocation owns the unchecked fact.
            assert!(matches!(ctx.lambda_targets[&lambda].kind(ctx.db),
                TypeKind::Applied { args, .. } if matches!(args.as_ref(),
                    [TypeArg::Invariant(t)] if t.kind(ctx.db) == a.kind(ctx.db))));
            let InferTy::Resolved(native) = ctx.expr_ty(lambda) else {
                panic!("native lambda");
            };
            let TypeKind::Function { ret, .. } = native.kind(ctx.db) else {
                panic!("native lambda result");
            };
            assert!(matches!(ret.kind(ctx.db), TypeKind::Applied { base, .. }
                if matches!(resolved.kind(ctx.db), TypeKind::Applied { base: expected, .. }
                    if expected == base)));
            assert!(invocation_is_unchecked(ctx, expr));
            assert_eq!(ctx.invocation_lambda_results[&leaf], expr);
            assert_eq!(ctx.lambda_inference_sites[&lambda], expr);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
