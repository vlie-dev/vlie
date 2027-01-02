// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::java_invocation_completion::{
    check_against_formal, infer_generic_invocation,
};
use vlie_inference_context::{
    InferenceContext,
    context::Expected,
    state::{Applicability, Candidate, OwnTypeParams},
};
use vlie_inference_receiver_lookup::call_site::{
    function_invoke_candidate, invocation_is_unchecked,
};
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

fn output<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: owner(ctx),
            index: 0,
        },
        Nullability::Unknown,
    )
}

fn generic<'db>(
    ctx: &InferenceContext<'db>,
    formals: Vec<Type<'db>>,
    ret: Type<'db>,
) -> Candidate<'db> {
    let signature = function(ctx, None, &formals, ret, Nullability::NotNull);
    let mut candidate = function_invoke_candidate(ctx, signature, formals, ret);
    candidate.method_name = "run".into();
    candidate.type_params = Some(OwnTypeParams {
        owner: owner(ctx),
        names: Box::new(["R".into()]),
        bounds: vec![Vec::new()],
        rigid_params: None,
    });
    candidate
}

fn reference_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    reference: ExprId<'db>,
    ty: Type<'db>,
    bound: bool,
) {
    let Expr::MethodRef { receiver, .. } = ctx.bwsm.body.exprs[reference] else {
        panic!("method reference");
    };
    if let Some(receiver) = receiver {
        seed(ctx, receiver, ty);
        if !bound {
            let TypeKind::Applied { base, .. } = *ty.kind(ctx.db) else {
                panic!("class qualifier");
            };
            ctx.in_progress.record_type_name(receiver, base);
        }
    }
}

fn return_kind<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>, expected: Type<'db>) {
    let InferTy::Resolved(ty) = ty else {
        panic!("resolved invocation result");
    };
    assert_eq!(ty.kind(ctx.db), expected.kind(ctx.db));
}

fn referent_signature<'db>(
    ctx: &InferenceContext<'db>,
    reference: ExprId<'db>,
    inputs: &[Type<'db>],
    result: Type<'db>,
) {
    let actual = ctx.intrinsic_signatures[&reference];
    let TypeKind::Function { params, ret, .. } = actual.kind(ctx.db) else {
        panic!("referent signature");
    };
    assert_eq!(params.len(), inputs.len());
    for (param, expected) in params.iter().zip(inputs) {
        assert_eq!(param.kind(ctx.db), expected.kind(ctx.db));
    }
    assert_eq!(ret.kind(ctx.db), result.kind(ctx.db));
}

#[test]
fn java_review_inexact_static_reference_contributes_selected_signature() {
    with_body(
        "class A {} class B {} class D {} interface Fn<X,Y> { Y apply(X x); } \
         class C { static B choose(A a) { return null; } \
         static D choose(B b) { return null; } void test() { run(C::choose); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            let formal = applied(ctx, "Fn", &[a, output(ctx)]);
            let candidate = generic(ctx, vec![formal], output(ctx));
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("inexact reference infers its output");
            return_kind(ctx, &inferred.ty, b);
            assert_eq!(inferred.type_args[0].kind(ctx.db), b.kind(ctx.db));
            let selected = ctx
                .in_progress
                .method_ref_resolutions
                .get(reference)
                .expect("selected declaration")
                .expect("member identity");
            let TypeKind::Applied { base, .. } = *c.kind(ctx.db) else {
                panic!("C declaration");
            };
            assert_eq!(selected.0, base);
            referent_signature(ctx, reference, &[a], b);
            assert!(!ctx.nested_method_refs.contains_key(&reference));
            assert!(ctx.functional_targets.contains_key(&reference));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(!invocation_is_unchecked(ctx, expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_inexact_bound_reference_uses_receiver_and_selected_overload() {
    with_body(
        "class A {} class B {} class D {} interface Fn<X,Y> { Y apply(X x); } \
         class C { B choose(A a) { return null; } D choose(B b) { return null; } \
         void test(C c) { run(c::choose); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            reference_receiver(ctx, reference, c, true);
            ctx.record_lowering_facts = true;
            let candidate = generic(
                ctx,
                vec![applied(ctx, "Fn", &[a, output(ctx)])],
                output(ctx),
            );
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("bound reference infers selected result");
            return_kind(ctx, &inferred.ty, b);
            referent_signature(ctx, reference, &[a], b);
            assert_eq!(inferred.type_args[0].kind(ctx.db), b.kind(ctx.db));
            assert!(ctx.reference_sites[&reference].bound);
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(reference)
                    .is_some_and(Option::is_some)
            );
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_inexact_unbound_reference_does_not_count_receiver_as_referent_parameter() {
    with_body(
        "class A {} class B {} class D {} \
         interface Bi<X,Y,Z> { Z apply(X x,Y y); } \
         class C { B choose(A a) { return null; } D choose(B b) { return null; } \
         void test() { run(C::choose); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let c = class(ctx, "C");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            let formal = applied(ctx, "Bi", &[c, a, output(ctx)]);
            let candidate = generic(ctx, vec![formal], output(ctx));
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("unbound reference");
            return_kind(ctx, &inferred.ty, b);
            assert_eq!(inferred.type_args[0].kind(ctx.db), b.kind(ctx.db));
            referent_signature(ctx, reference, &[a], b);
            assert!(!ctx.reference_sites[&reference].bound);
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(reference)
                    .is_some_and(Option::is_some)
            );
            let target = ctx.functional_targets[&reference];
            let TypeKind::Applied { args, .. } = target.kind(ctx.db) else {
                panic!("instantiated callback target");
            };
            assert_eq!(args.len(), 3);
            assert!(matches!(args[0], TypeArg::Invariant(t) if t.kind(ctx.db) == c.kind(ctx.db)));
            assert!(matches!(args[1], TypeArg::Invariant(t) if t.kind(ctx.db) == a.kind(ctx.db)));
            assert!(matches!(args[2], TypeArg::Invariant(t) if t.kind(ctx.db) == b.kind(ctx.db)));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_generic_reference_joins_method_variables_with_invocation_output() {
    with_body(
        "class A {} interface Fn<X,Y> { Y apply(X x); } \
         class C { static <T> T id(T t) { return t; } \
         void test() { run(C::id); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let c = class(ctx, "C");
            reference_receiver(ctx, reference, c, false);
            ctx.call_arguments.insert(reference);
            ctx.record_lowering_facts = true;
            let candidate = generic(
                ctx,
                vec![applied(ctx, "Fn", &[a, output(ctx)])],
                output(ctx),
            );
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("joined generic reference");
            return_kind(ctx, &inferred.ty, a);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(!ctx.reference_sites[&reference].bound);
            assert!(ctx.reference_sites[&reference].exact.is_none());
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(reference)
                    .is_some_and(Option::is_some)
            );
            let TypeKind::Applied { args, .. } = ctx.functional_targets[&reference].kind(ctx.db)
            else {
                panic!("generic reference finalized target");
            };
            assert!(
                matches!(args.as_ref(), [TypeArg::Invariant(x), TypeArg::Invariant(y)]
                if x.kind(ctx.db) == a.kind(ctx.db) && y.kind(ctx.db) == a.kind(ctx.db))
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_raw_generic_constructor_reference_joins_its_class_variables() {
    with_body(
        "class A {} class Box<T> { Box(T t) {} } interface Fn<X,Y> { Y apply(X x); } \
         class C { void test() { run(Box::new); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            reference_receiver(ctx, reference, raw, false);
            ctx.record_lowering_facts = true;
            let candidate = generic(
                ctx,
                vec![applied(ctx, "Fn", &[a, output(ctx)])],
                output(ctx),
            );
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("generic constructor reference");
            let TypeKind::Applied { base, .. } = *raw.kind(ctx.db) else {
                panic!("raw box");
            };
            let TypeKind::Applied {
                base: actual,
                args: actual_args,
                ..
            } = inferred.type_args[0].kind(ctx.db)
            else {
                panic!("constructed type");
            };
            assert_eq!(*actual, base);
            assert!(matches!(actual_args.as_ref(), [TypeArg::Invariant(t)]
                if t.kind(ctx.db) == a.kind(ctx.db)));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(ctx.reference_sites[&reference].exact.is_none());
            assert!(
                matches!(ctx.in_progress.method_ref_resolutions.get(reference),
                Some(Some((owner, _))) if *owner == base)
            );
            assert!(ctx.intrinsic_signatures.contains_key(&reference));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_raw_zero_arg_constructor_reference_gets_class_type_from_outer_target() {
    with_body(
        "class A {} class Box<T> { Box() {} } interface Supply<X> { X get(); } \
         class C { void test() { run(Box::new); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let raw = class(ctx, "Box");
            reference_receiver(ctx, reference, raw, false);
            let expected = applied(ctx, "Box", &[a]);
            let formal = applied(ctx, "Supply", &[output(ctx)]);
            let candidate = generic(ctx, vec![formal], output(ctx));
            ctx.push_expected(Expected::Type(InferTy::Resolved(expected)));
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("constructor reference receives enclosing target");
            ctx.pop_expected();
            let TypeKind::Applied { base, .. } = *raw.kind(ctx.db) else {
                panic!("raw box");
            };
            let TypeKind::Applied {
                base: actual,
                args: actual_args,
                ..
            } = inferred.type_args[0].kind(ctx.db)
            else {
                panic!("inferred box");
            };
            assert_eq!(*actual, base);
            assert!(matches!(actual_args.as_ref(), [TypeArg::Invariant(t)]
                if t.kind(ctx.db) == a.kind(ctx.db)));
            assert!(
                matches!(ctx.in_progress.method_ref_resolutions.get(reference),
                Some(Some((owner, _))) if *owner == base)
            );
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_parameterized_overloaded_constructor_keeps_written_result() {
    with_body(
        "class A {} class B {} class Box<T> { Box(A a) {} Box(B b) {} } \
         interface Fn<X,Y> { Y apply(X x); } \
         class C { void test() { run(Box<B>::new); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let expected = applied(ctx, "Box", &[b]);
            reference_receiver(ctx, reference, expected, false);
            let formal = applied(ctx, "Fn", &[a, output(ctx)]);
            let candidate = generic(ctx, vec![formal], output(ctx));
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error],
                &args,
                Applicability::Applies,
            )
            .expect("explicitly parameterized constructor reference");
            let TypeKind::Applied { base, .. } = *expected.kind(ctx.db) else {
                panic!("parameterized box");
            };
            let TypeKind::Applied {
                base: actual,
                args: actual_args,
                ..
            } = inferred.type_args[0].kind(ctx.db)
            else {
                panic!("constructed type");
            };
            assert_eq!(*actual, base);
            assert!(matches!(actual_args.as_ref(), [TypeArg::Invariant(t)]
                if t.kind(ctx.db) == b.kind(ctx.db)));
            assert!(
                matches!(ctx.in_progress.method_ref_resolutions.get(reference),
                Some(Some((owner, _))) if *owner == base)
            );
            assert!(ctx.reference_sites[&reference].exact.is_none());
            assert!(!ctx.nested_method_refs.contains_key(&reference));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_exact_raw_return_reference_marks_call_unchecked() {
    with_body(
        "class A {} class Box<T> {} interface F { Box<A> get(); } \
         class C { static Box raw() { return null; } void test() { run(C::raw); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let c = class(ctx, "C");
            let target = class(ctx, "F");
            let raw = class(ctx, "Box");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, reference, target, false);
            assert!(invocation_is_unchecked(ctx, expr));
            referent_signature(ctx, reference, &[], raw);
            assert_eq!(
                ctx.functional_targets[&reference].kind(ctx.db),
                target.kind(ctx.db)
            );
            assert_eq!(ctx.call_arg_targets[&expr], vec![(reference, target)]);
            assert!(ctx.reference_sites[&reference].exact.is_some());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_propagated_exact_raw_reference_does_not_mark_outer_call_again() {
    with_body(
        "class A {} class Box<T> {} interface F { Box<A> get(); } \
         class C { static Box raw() { return null; } void test() { run(C::raw); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let c = class(ctx, "C");
            let target = class(ctx, "F");
            let raw = class(ctx, "Box");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            ctx.propagated_invocations.insert(expr);
            check_against_formal::<InferenceWalk>(ctx, expr, reference, target, false);
            assert!(!invocation_is_unchecked(ctx, expr));
            referent_signature(ctx, reference, &[], raw);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(reference, target)]);
            assert!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(reference)
                    .is_some_and(Option::is_some)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_void_reference_does_not_mark_discarded_raw_result_unchecked() {
    with_body(
        "class Box<T> {} interface F { void run(); } \
         class C { static Box raw() { return null; } void test() { run(C::raw); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let c = class(ctx, "C");
            let target = class(ctx, "F");
            let raw = class(ctx, "Box");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, reference, target, false);
            assert!(!invocation_is_unchecked(ctx, expr));
            referent_signature(ctx, reference, &[], raw);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(reference, target)]);
            assert_eq!(
                ctx.functional_targets[&reference].kind(ctx.db),
                target.kind(ctx.db)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_error_formal_does_not_retype_method_reference_or_record_target() {
    with_body(
        "class A {} interface F { A get(); } \
         class C { static A make() { return null; } void test() { run(C::make); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let reference = args[0];
            let c = class(ctx, "C");
            let target = class(ctx, "F");
            let a = class(ctx, "A");
            reference_receiver(ctx, reference, c, false);
            ctx.record_lowering_facts = true;
            check_against_formal::<InferenceWalk>(ctx, expr, reference, target, false);
            let before = ctx
                .in_progress
                .method_ref_resolutions
                .get(reference)
                .copied();
            let typed = ctx.expr_ty(reference);
            let signature = ctx.intrinsic_signatures[&reference];
            check_against_formal::<InferenceWalk>(
                ctx,
                expr,
                reference,
                Type::new_error(ctx.db),
                false,
            );
            assert_eq!(
                ctx.in_progress
                    .method_ref_resolutions
                    .get(reference)
                    .copied(),
                before
            );
            assert_eq!(ctx.expr_ty(reference), typed);
            assert_eq!(ctx.intrinsic_signatures[&reference], signature);
            referent_signature(ctx, reference, &[], a);
            assert_eq!(ctx.call_arg_targets[&expr], vec![(reference, target)]);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
