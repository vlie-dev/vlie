// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation;
use vlie_inference_context::{
    InferenceContext,
    context::Expected,
    state::{Applicability, Candidate, OwnTypeParams, Site},
};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_receiver_lookup::call_site::{
    function_invoke_candidate, invocation_is_unchecked,
};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, function, owner, seed, with_body};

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

fn generic<'db>(
    ctx: &InferenceContext<'db>,
    formals: Vec<Type<'db>>,
    ret: Type<'db>,
    names: &[&str],
) -> Candidate<'db> {
    let signature = function(ctx, None, &formals, ret, Nullability::NotNull);
    let mut candidate = function_invoke_candidate(ctx, signature, formals, ret);
    candidate.method_name = "run".into();
    candidate.type_params = Some(OwnTypeParams {
        owner: owner(ctx),
        names: names.iter().map(|name| (*name).into()).collect(),
        bounds: vec![Vec::new(); names.len()],
        rigid_params: None,
    });
    candidate
}

fn result_is<'db>(
    ctx: &InferenceContext<'db>,
    result: &InferTy<'db>,
    name: &str,
    args: &[Type<'db>],
) {
    let InferTy::Resolved(result) = result else {
        panic!("resolved invocation result");
    };
    let expected_base = vlie_declaration_index::workspace_type_index(ctx.db).lookup("", name)[0];
    let TypeKind::Applied {
        base, args: actual, ..
    } = result.kind(ctx.db)
    else {
        panic!("applied invocation result");
    };
    assert_eq!(*base, expected_base);
    assert_eq!(actual.len(), args.len());
    for (arg, expected) in actual.iter().zip(args) {
        assert!(matches!(arg, TypeArg::Invariant(t) if t.kind(ctx.db) == expected.kind(ctx.db)));
    }
}

#[test]
fn java_review_invariant_return_target_bound_conflict_reports_call_error() {
    with_body(
        "class A {} class B {} class Box<T> {} \
         class C { Box<B> test(A a) { return run(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let ret = applied(ctx, "Box", &[t]);
            let candidate = generic(ctx, vec![t], ret, &["T"]);
            let expected = applied(ctx, "Box", &[b]);
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("argument-only retry");
            ctx.pop_expected();
            assert_eq!(inferred.ty, ctx.error_ty());
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            let diagnostic = &ctx.in_progress.diagnostics[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::IncompatibleInferenceBounds);
            assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(expr));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(!invocation_is_unchecked(ctx, expr));
        },
    );
}

#[test]
fn java_review_irreducible_return_shape_leaves_assignment_own_diagnostic() {
    with_body(
        "class A {} class B {} class Box<T> {} \
         class C { B test(A a) { return run(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(InferTy::Resolved(b)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("return's outer class cannot meet target");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_unknown_argument_suppresses_target_contradiction_diagnostic() {
    with_body(
        "class A {} class B {} class Box<T> {} \
         class C { Box<B> test(A a) { return run(a, missing); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let extra = variable(ctx, 1);
            let candidate = generic(ctx, vec![t, extra], applied(ctx, "Box", &[t]), &["T", "S"]);
            let expected = applied(ctx, "Box", &[b]);
            seed(ctx, args[0], a);
            let error = Type::new_error(ctx.db);
            seed(ctx, args[1], error);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a, error],
                &args,
                Applicability::Applies,
            )
            .expect("target retry with unknown standalone argument");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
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
fn java_review_error_target_does_not_override_good_plain_argument() {
    with_body(
        "class A {} class Box<T> {} class C { void test(A a) { run(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(ctx.error_ty()));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("error target ignored");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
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
fn java_review_return_target_supplies_type_argument_without_any_value_arguments() {
    with_body(
        "class A {} class Box<T> {} class C { Box<A> test() { return run(); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, Vec::new(), applied(ctx, "Box", &[t]), &["T"]);
            let expected = applied(ctx, "Box", &[a]);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                Applicability::Applies,
            )
            .expect("target supplies sole type evidence");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert_eq!(inferred.denotable, vec![true]);
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_void_expected_result_does_not_constrain_generic_invocation() {
    with_body(
        "class A {} class Box<T> {} interface F { void run(); } \
         class C { void test(A a) { accept(() -> run(a)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            seed(ctx, args[0], a);
            let void = ctx.unit_type();
            ctx.push_expected(Expected::Type(InferTy::Resolved(void)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("discarded generic invocation value");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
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
fn java_review_ordinary_constructor_never_applies_incompatible_assignment_target() {
    with_body(
        "class A {} class B {} class Box { <T> Box(T a) {} } \
         class C { B test(A a) { return new Box(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(expr, data)| match data {
                    Expr::New {
                        args,
                        diamond: false,
                        ..
                    } => Some((expr, args.to_vec())),
                    _ => None,
                })
                .expect("ordinary constructor");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let box_ty = class(ctx, "Box");
            let t = variable(ctx, 0);
            let mut candidate = generic(ctx, vec![t], box_ty, &["T"]);
            candidate.method_name = vlie_item_tree::CONSTRUCTOR_NAME.into();
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(InferTy::Resolved(b)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("ordinary constructor argument inference");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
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
fn java_review_diamond_contradiction_left_to_creation_diagnostic() {
    with_body(
        "class A {} class B {} class Box<T> { Box(T t) {} } \
         class C { Box<B> test(A a) { return new Box<>(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = ctx
                .bwsm
                .body
                .exprs
                .iter()
                .find_map(|(expr, data)| match data {
                    Expr::New {
                        args,
                        diamond: true,
                        ..
                    } => Some((expr, args.to_vec())),
                    _ => None,
                })
                .expect("diamond construction");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let mut candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            candidate.method_name = vlie_item_tree::CONSTRUCTOR_NAME.into();
            let expected = applied(ctx, "Box", &[b]);
            seed(ctx, args[0], a);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("diamond retry");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_recovering_invariant_target_failure_keeps_error_without_second_report() {
    with_body(
        "class A {} class B {} class Box<T> {} \
         class C { Box<B> test(A a) { return run(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            let expected = applied(ctx, "Box", &[b]);
            seed(ctx, args[0], a);
            let prior = vlie_diagnostics::Diagnostic::new(
                DiagnosticKind::ArgumentTypeMismatch,
                ctx.expr_diagnostic_range(expr),
            );
            ctx.in_progress.diagnostics.push(prior.clone());
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::NoneApplies,
            )
            .expect("recovering contradictory target");
            ctx.pop_expected();
            assert_eq!(inferred.ty, ctx.error_ty());
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(ctx.in_progress.diagnostics[0].kind, prior.kind);
            assert_eq!(ctx.in_progress.diagnostics[0].range, prior.range);
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn java_review_target_failure_does_not_replace_preexisting_argument_bound_conflict() {
    with_body(
        "class A {} class B {} class D {} class Box<T> {} \
         class C { Box<D> test(B b) { return run(b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let d = class(ctx, "D");
            let t = variable(ctx, 0);
            let mut candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            candidate.type_params.as_mut().expect("generic call").bounds = vec![vec![a]];
            seed(ctx, args[0], b);
            ctx.push_expected(Expected::Type(InferTy::Resolved(applied(ctx, "Box", &[d]))));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[b],
                &args,
                Applicability::Applies,
            )
            .expect("inherently inconsistent argument and bound");
            ctx.pop_expected();
            assert!(matches!(inferred.ty, InferTy::Resolved(_)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::InferredTypeViolatesBounds,
            );
            assert_eq!(
                ctx.in_progress.diagnostics[0].range,
                ctx.expr_diagnostic_range(expr),
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
        },
    );
}

#[test]
fn java_review_erroneous_second_class_bound_recovers_by_arguments_despite_target() {
    with_body(
        "class A {} class B extends A {} class D {} \
         class C { static <T extends A & B> T run(T x) { return x; } \
         D test(B b) { return run(b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let b = class(ctx, "B");
            let d = class(ctx, "D");
            let c = class(ctx, "C");
            let TypeKind::Applied { base, .. } = *c.kind(ctx.db) else {
                panic!("declaring class");
            };
            let declaration = ctx.type_decl(base);
            let members = declaration.members(ctx.db);
            let member = members
                .iter()
                .find(|member| member.name.as_str() == "run")
                .expect("generic declaration");
            let name = ResolvedName::Member {
                owner: base,
                member_index: member.member_index,
            };
            let candidate = Candidate::of(ctx, &name, Site::Declared).expect("source candidate");
            seed(ctx, args[0], b);
            ctx.push_expected(Expected::Type(InferTy::Resolved(d)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[b],
                &args,
                Applicability::Applies,
            )
            .expect("erroneous Java class bounds recover");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "B", &[]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), b.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            // J14009 belongs to declaration validation, and no new inference
            // error is required for the call's recoverable declared bound.
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_unchecked_argument_prevents_target_from_constraining_return_type() {
    with_body(
        "class A {} class Box<T> {} class C { A test(Box box) { return run(box); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            let t = variable(ctx, 0);
            let ret = applied(ctx, "Box", &[t]);
            let candidate = generic(ctx, vec![ret], ret, &["T"]);
            seed(ctx, args[0], raw);
            ctx.push_expected(Expected::Type(InferTy::Resolved(a)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[raw],
                &args,
                Applicability::Applies,
            )
            .expect("unchecked invocation ignores incompatible target");
            ctx.pop_expected();
            let object_id = vlie_declaration_index::workspace_type_index(ctx.db)
                .lookup("java.lang", "Object")[0];
            assert!(
                matches!(inferred.type_args[0].kind(ctx.db), TypeKind::Applied { base, .. }
                if *base == object_id)
            );
            result_is(ctx, &inferred.ty, "Box", &inferred.type_args);
            assert!(invocation_is_unchecked(ctx, expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_checked_target_with_unknown_argument_still_records_independent_witness() {
    with_body(
        "class A {} class Box<T> {} class C { Box<A> test() { return run(missing); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let t = variable(ctx, 0);
            let ret = applied(ctx, "Box", &[t]);
            let candidate = generic(ctx, vec![t], ret, &["T"]);
            let error = Type::new_error(ctx.db);
            seed(ctx, args[0], error);
            let expected = applied(ctx, "Box", &[a]);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("known return target informs otherwise unknown input");
            ctx.pop_expected();
            result_is(ctx, &inferred.ty, "Box", &[a]);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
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
fn java_review_incompatible_target_after_success_preserves_recovery_type_policy() {
    with_body(
        "class A {} class B {} class Box<T> {} \
         class C { void test(A a) { outer(run(a)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let candidate = generic(ctx, vec![t], applied(ctx, "Box", &[t]), &["T"]);
            seed(ctx, args[0], a);
            let provisional = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::Applies,
            )
            .expect("poly call retained");
            assert!(ctx.nested_calls.contains_key(&expr));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(provisional.type_args[0].kind(ctx.db), a.kind(ctx.db));
            let expected = applied(ctx, "Box", &[b]);
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let final_result = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a],
                &args,
                Applicability::NoneApplies,
            )
            .expect("proper incompatible target checks retained call");
            ctx.pop_expected();
            assert_eq!(final_result.ty, ctx.error_ty());
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
