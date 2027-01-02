// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation;
use vlie_inference_context::{
    InferenceContext,
    context::Expected,
    state::{Applicability, Candidate, OwnTypeParams},
};
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::setup::{call, class, function, owner, seed, with_body};

fn variable<'db>(ctx: &InferenceContext<'db>, index: u16) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: owner(ctx),
            index,
        },
        Nullability::Unknown,
    )
}

fn array<'db>(ctx: &InferenceContext<'db>, element: Type<'db>) -> Type<'db> {
    Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull)
}

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, arg: Type<'db>) -> Type<'db> {
    let base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: Box::new([TypeArg::Invariant(arg)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn generic<'db>(
    ctx: &InferenceContext<'db>,
    formals: Vec<Type<'db>>,
    ret: Type<'db>,
    names: &[&str],
    varargs: bool,
) -> Candidate<'db> {
    let signature = function(ctx, None, &formals, ret, Nullability::NotNull);
    let mut candidate = function_invoke_candidate(ctx, signature, formals, ret);
    candidate.method_name = "run".into();
    candidate.varargs = varargs;
    candidate.type_params = Some(OwnTypeParams {
        owner: owner(ctx),
        names: names.iter().map(|name| (*name).into()).collect(),
        bounds: vec![Vec::new(); names.len()],
        rigid_params: None,
    });
    candidate
}

fn result_kind<'db>(ctx: &InferenceContext<'db>, result: &InferTy<'db>, expected: Type<'db>) {
    let InferTy::Resolved(actual) = result else {
        panic!("resolved invocation");
    };
    assert_eq!(actual.kind(ctx.db), expected.kind(ctx.db));
}

fn array_result<'db>(ctx: &InferenceContext<'db>, result: Type<'db>, element: Type<'db>) {
    assert!(
        matches!(result.kind(ctx.db), TypeKind::Array(t) if t.kind(ctx.db) == element.kind(ctx.db))
    );
}

#[test]
fn java_review_single_reference_array_binds_whole_vararg_formal() {
    with_body(
        "class A {} class C { void test(A[] items) { run(items); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let received = array(ctx, a);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![array(ctx, t)], t, &["T"], true);
            seed(ctx, args[0], received);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[received],
                &args,
                Applicability::Applies,
            )
            .expect("fixed-arity array pass");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].0, args[0]);
            array_result(ctx, targets[0].1, a);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(received));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_single_scalar_binds_vararg_element_not_array() {
    with_body(
        "class A {} class C { void test(A item) { run(item); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![array(ctx, t)], t, &["T"], true);
            seed(ctx, args[0], a);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("variable-arity scalar pass");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].0, args[0]);
            assert_eq!(targets[0].1.kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_single_primitive_array_is_one_reference_vararg_element() {
    with_body(
        "class C { void test(int[] items) { run(items); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let primitive = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let received = array(ctx, primitive);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![array(ctx, t)], t, &["T"], true);
            seed(ctx, args[0], received);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[received],
                &args,
                Applicability::Applies,
            )
            .expect("primitive array used as one T");
            array_result(ctx, inferred.type_args[0], primitive);
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved invocation result");
            };
            array_result(ctx, ret, primitive);
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].0, args[0]);
            array_result(ctx, targets[0].1, primitive);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(received));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_multiple_reference_arrays_bind_individual_vararg_elements() {
    with_body(
        "class A {} class C { void test(A[] x,A[] y) { run(x,y); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let received = array(ctx, a);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![array(ctx, t)], t, &["T"], true);
            for &arg in &args {
                seed(ctx, arg, received);
            }
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[received, received],
                &args,
                Applicability::Applies,
            )
            .expect("two arrays as separate elements");
            array_result(ctx, inferred.type_args[0], a);
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("array result");
            };
            array_result(ctx, ret, a);
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 2);
            for ((actual_arg, formal), &arg) in targets.iter().zip(&args) {
                assert_eq!(*actual_arg, arg);
                array_result(ctx, *formal, a);
                assert_eq!(ctx.expr_ty(arg), InferTy::Resolved(received));
            }
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_empty_varargs_take_type_argument_from_assignment_target() {
    with_body(
        "class A {} class C { A test() { return run(); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![array(ctx, t)], t, &["T"], true);
            ctx.record_lowering_facts = true;
            ctx.push_expected(Expected::Type(InferTy::Resolved(a)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                Applicability::Applies,
            )
            .expect("zero variable-arity arguments");
            ctx.pop_expected();
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert!(!ctx.call_arg_targets.contains_key(&expr));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

fn seed_lambda<'db>(ctx: &mut InferenceContext<'db>, lambda: ExprId<'db>, result: Type<'db>) {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda operand");
    };
    seed(ctx, body, result);
    let native = function(ctx, None, &[], result, Nullability::NotNull);
    seed(ctx, lambda, native);
}

fn callback_target<'db>(ctx: &InferenceContext<'db>, leaf: ExprId<'db>, result: Type<'db>) {
    let target = ctx.functional_targets[&leaf];
    let TypeKind::Applied { args, .. } = target.kind(ctx.db) else {
        panic!("SAM target");
    };
    assert!(
        matches!(args.as_ref(), [TypeArg::Invariant(t)] if t.kind(ctx.db) == result.kind(ctx.db))
    );
    assert_eq!(ctx.lambda_targets[&leaf].kind(ctx.db), result.kind(ctx.db));
}

#[test]
fn java_review_split_poly_conditional_checks_each_lambda_and_publishes_outer_target() {
    with_body(
        "class A {} interface F<T> { T get(); } class C { void test(boolean flag,A a,A b) \
         { run(flag ? () -> a : () -> b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let conditional = args[0];
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[conditional]
            else {
                panic!("lambda conditional");
            };
            let a = class(ctx, "A");
            seed_lambda(ctx, then_branch, a);
            seed_lambda(ctx, other, a);
            let error = Type::new_error(ctx.db);
            seed(ctx, conditional, error);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![applied(ctx, "F", t)], t, &["T"], false);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("poly conditional argument");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            callback_target(ctx, then_branch, a);
            callback_target(ctx, other, a);
            let InferTy::Resolved(conditional_ty) = ctx.expr_ty(conditional) else {
                panic!("final conditional type");
            };
            let TypeKind::Applied {
                args: type_args, ..
            } = conditional_ty.kind(ctx.db)
            else {
                panic!("conditional uses SAM target");
            };
            assert!(
                matches!(type_args.as_ref(), [TypeArg::Invariant(t)] if t.kind(ctx.db) == a.kind(ctx.db))
            );
            assert_eq!(ctx.call_arg_targets[&expr].len(), 2);
            assert_eq!(ctx.call_arg_targets[&expr][0].0, then_branch);
            assert_eq!(ctx.call_arg_targets[&expr][1].0, other);
            assert!(ctx.sam_conversions.contains_key(&then_branch));
            assert!(ctx.sam_conversions.contains_key(&other));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_split_poly_switch_checks_each_function_operand() {
    with_body(
        "class A {} interface F<T> { T get(); } class C { void test(int n,A a,A b) \
         { run(switch(n){ case 0 -> { yield () -> a; } default -> () -> b; }); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let choice = args[0];
            let Expr::Match {
                ref arms,
                is_expression: true,
                ..
            } = ctx.bwsm.body.exprs[choice]
            else {
                panic!("switch expression");
            };
            let leaves = vlie_inference_context::context::switch_results(&ctx.bwsm.body, arms);
            assert_eq!(leaves.len(), 2);
            let a = class(ctx, "A");
            for &leaf in &leaves {
                seed_lambda(ctx, leaf, a);
            }
            let error = Type::new_error(ctx.db);
            seed(ctx, choice, error);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![applied(ctx, "F", t)], t, &["T"], false);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("poly switch expression argument");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let InferTy::Resolved(choice_ty) = ctx.expr_ty(choice) else {
                panic!("final switch type");
            };
            let TypeKind::Applied {
                args: type_args, ..
            } = choice_ty.kind(ctx.db)
            else {
                panic!("switch uses SAM target");
            };
            assert!(
                matches!(type_args.as_ref(), [TypeArg::Invariant(t)] if t.kind(ctx.db) == a.kind(ctx.db))
            );
            assert_eq!(ctx.call_arg_targets[&expr].len(), 2);
            for (index, leaf) in leaves.into_iter().enumerate() {
                callback_target(ctx, leaf, a);
                assert_eq!(ctx.call_arg_targets[&expr][index].0, leaf);
                assert!(ctx.sam_conversions.contains_key(&leaf));
            }
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_standalone_reference_conditional_constrains_each_operand_without_retyping_join() {
    with_body(
        "class Base {} class A extends Base {} class B extends Base {} \
         class C { void test(boolean p, A a, B b) { run(p ? a : b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let conditional = args[0];
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[conditional]
            else {
                panic!("reference conditional");
            };
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let base = class(ctx, "Base");
            seed(ctx, then_branch, a);
            seed(ctx, other, b);
            seed(ctx, conditional, base);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], t, &["T"], false);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[base],
                &args,
                Applicability::Applies,
            )
            .expect("split proper reference operands");
            result_kind(ctx, &inferred.ty, base);
            assert_eq!(inferred.type_args[0].kind(ctx.db), base.kind(ctx.db));
            assert_eq!(ctx.expr_ty(then_branch), InferTy::Resolved(a));
            assert_eq!(ctx.expr_ty(other), InferTy::Resolved(b));
            assert_eq!(ctx.expr_ty(conditional), InferTy::Resolved(base));
            assert_eq!(ctx.call_arg_targets[&expr].len(), 2);
            assert_eq!(ctx.call_arg_targets[&expr][0].0, then_branch);
            assert_eq!(ctx.call_arg_targets[&expr][1].0, other);
            assert!(
                ctx.call_arg_targets[&expr]
                    .iter()
                    .all(|(_, target)| target.kind(ctx.db) == base.kind(ctx.db))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_numeric_conditional_remains_one_argument_during_final_check() {
    with_body(
        "class A {} class C { void test(boolean p,int i,long l,A a) { run(p ? i : l,a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let conditional = args[0];
            let Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } = ctx.bwsm.body.exprs[conditional]
            else {
                panic!("numeric conditional");
            };
            let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
            let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
            let double = Type::new_primitive(ctx.db, PrimitiveType::Double);
            let a = class(ctx, "A");
            seed(ctx, then_branch, int);
            seed(ctx, other, long);
            seed(ctx, conditional, long);
            seed(ctx, args[1], a);
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![double, t], t, &["T"], false);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[long, a],
                &args,
                Applicability::Applies,
            )
            .expect("numeric conditional is not split");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 2);
            assert_eq!(targets[0], (conditional, double));
            assert_eq!(targets[1].0, args[1]);
            assert_eq!(targets[1].1.kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.expr_ty(then_branch), InferTy::Resolved(int));
            assert_eq!(ctx.expr_ty(other), InferTy::Resolved(long));
            assert_eq!(ctx.expr_ty(conditional), InferTy::Resolved(long));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_single_array_with_too_few_dimensions_passes_as_vararg_element() {
    with_body(
        "class A {} class C { void test(A[] items) { run(items); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let received = array(ctx, a);
            let t = variable(ctx, 0);
            let parameter = array(ctx, array(ctx, t));
            let candidate = generic(ctx, vec![parameter], t, &["T"], true);
            seed(ctx, args[0], received);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[received],
                &args,
                Applicability::Applies,
            )
            .expect("one array element of array-valued varargs");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].0, args[0]);
            array_result(ctx, targets[0].1, a);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(received));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_single_multidimensional_array_binds_whole_matching_vararg() {
    with_body(
        "class A {} class C { void test(A[][] items) { run(items); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let inner = array(ctx, a);
            let received = array(ctx, inner);
            let t = variable(ctx, 0);
            let parameter = array(ctx, array(ctx, t));
            let candidate = generic(ctx, vec![parameter], t, &["T"], true);
            seed(ctx, args[0], received);
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[received],
                &args,
                Applicability::Applies,
            )
            .expect("whole multidimensional array");
            result_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].0, args[0]);
            let TypeKind::Array(element) = targets[0].1.kind(ctx.db) else {
                panic!("array vararg target");
            };
            array_result(ctx, *element, a);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(received));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_fixed_formal_and_vararg_elements_solve_distinct_variables() {
    with_body(
        "class A {} class B {} class C { void test(A a,B b,B c) { run(a,b,c); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let candidate = generic(ctx, vec![t, array(ctx, r)], r, &["T", "R"], true);
            for (arg, ty) in args.iter().zip([a, b, b]) {
                seed(ctx, *arg, ty);
            }
            ctx.record_lowering_facts = true;
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a, b, b],
                &args,
                Applicability::Applies,
            )
            .expect("fixed and expanded varargs");
            result_kind(ctx, &inferred.ty, b);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), b.kind(ctx.db));
            let targets = &ctx.call_arg_targets[&expr];
            assert_eq!(targets.len(), 3);
            for ((actual_arg, formal), (expected_arg, expected_type)) in
                targets.iter().zip(args.iter().zip([a, b, b]))
            {
                assert_eq!(actual_arg, expected_arg);
                assert_eq!(formal.kind(ctx.db), expected_type.kind(ctx.db));
                assert_eq!(ctx.expr_ty(*actual_arg), InferTy::Resolved(expected_type));
            }
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
