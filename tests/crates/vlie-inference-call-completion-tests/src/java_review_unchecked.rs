// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation;
use vlie_inference_context::{
    InferenceContext,
    state::{Applicability, Candidate, Joined, JoinedKind, NestedCall, OwnTypeParams},
};
use vlie_inference_receiver_lookup::call_site::{
    function_invoke_candidate, invocation_is_unchecked,
};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, owner, seed, with_body};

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

fn variable<'db>(ctx: &InferenceContext<'db>, declaring: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: declaring,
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

fn nested_raw<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>, name: &str) -> NestedCall<'db> {
    let declaring = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("test", &[name]),
    );
    let t = variable(ctx, declaring, 0);
    let box_t = applied(ctx, "Box", &[t]);
    NestedCall {
        call: expr,
        owner: declaring,
        declared_bounds: vec![Vec::new()],
        pairs: vec![(box_t, class(ctx, "Box"))],
        joined: Vec::new(),
        ret: box_t,
        throws: Vec::new(),
        exact: Vec::new(),
        recorded: Vec::new(),
        pending: Vec::new(),
    }
}

fn object<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let base =
        vlie_declaration_index::workspace_type_index(ctx.db).lookup("java.lang", "Object")[0];
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    )
}

fn resolved_kind<'db>(ctx: &InferenceContext<'db>, result: &InferTy<'db>, expected: Type<'db>) {
    let InferTy::Resolved(ty) = result else {
        panic!("resolved invocation");
    };
    assert_eq!(ty.kind(ctx.db), expected.kind(ctx.db));
}

#[test]
fn java_review_unchecked_applicability_retry_finishes_waiting_lambda_without_target() {
    with_body(
        "class A {} class Box<T> {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(Box box, A a) { outer(run(box, x -> a)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let raw = class(ctx, "Box");
            let a = class(ctx, "A");
            let t = variable(ctx, owner(ctx), 0);
            let r = variable(ctx, owner(ctx), 1);
            let formals = vec![applied(ctx, "Box", &[t]), applied(ctx, "Fn", &[t, r])];
            let candidate = generic(ctx, formals, r, &["T", "R"]);
            seed(ctx, args[0], raw);
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[1]] else {
                panic!("waiting lambda");
            };
            seed(ctx, body, a);
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[raw, error],
                &args,
                Applicability::Applies,
            )
            .expect("unchecked fallback with waiting lambda");
            assert!(invocation_is_unchecked(ctx, expr));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert_eq!(inferred.type_args[0].kind(ctx.db), object(ctx).kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), a.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, a);
            assert!(ctx.attributed_lambdas.contains_key(&args[1]));
            assert!(matches!(ctx.binding_types.get(&binding(ctx, "x")),
                Some(InferTy::Resolved(ty)) if ty.kind(ctx.db) == object(ctx).kind(ctx.db)));
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_nested_unchecked_call_retries_with_erased_result_in_outer_solve() {
    with_body(
        "class Box<T> {} class C { void test(Box box) { run(inner(box)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (nested, nested_args) = call(ctx, "inner");
            let raw = class(ctx, "Box");
            seed(ctx, nested_args[0], raw);
            let retained = nested_raw(ctx, nested, "inner");
            ctx.nested_calls.insert(nested, retained);
            seed(ctx, nested, Type::new_error(ctx.db));
            let t = variable(ctx, owner(ctx), 0);
            let candidate = generic(ctx, vec![t], t, &["T"]);
            let error = Type::new_error(ctx.db);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    assert_eq!(arg, inner);
                    assert!(invocation_is_unchecked(ctx, inner));
                    assert!(!ctx.nested_calls.contains_key(&inner));
                    let raw = class(ctx, "Box");
                    assert!(formal.has_error(ctx.db) || formal.kind(ctx.db) == raw.kind(ctx.db));
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[error],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("retry with erased nested return");
            assert!(invocation_is_unchecked(ctx, nested));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert!(!ctx.propagated_invocations.contains(&nested));
            assert_eq!(inferred.type_args[0].kind(ctx.db), raw.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, raw);
            resolved_kind(ctx, &ctx.expr_ty(nested), raw);
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_nested_unchecked_retry_precedes_waiting_outer_lambda_binding() {
    with_body(
        "class A {} class Box<T> {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(Box box,A a) { run(inner(box), x -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (nested, nested_args) = call(ctx, "inner");
            let raw = class(ctx, "Box");
            let a = class(ctx, "A");
            seed(ctx, nested_args[0], raw);
            seed(ctx, nested, Type::new_error(ctx.db));
            let retained = nested_raw(ctx, nested, "inner");
            ctx.nested_calls.insert(nested, retained);
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[1]] else {
                panic!("waiting callback");
            };
            seed(ctx, body, a);
            let t = variable(ctx, owner(ctx), 0);
            let r = variable(ctx, owner(ctx), 1);
            let candidate = generic(ctx, vec![t, applied(ctx, "Fn", &[t, r])], r, &["T", "R"]);
            let error = Type::new_error(ctx.db);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    assert_eq!(arg, inner);
                    assert!(invocation_is_unchecked(ctx, inner));
                    let raw = class(ctx, "Box");
                    if formal.has_error(ctx.db) {
                        assert!(!ctx.binding_types.contains_key(&binding(ctx, "x")));
                    } else {
                        assert_eq!(formal.kind(ctx.db), raw.kind(ctx.db));
                    }
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[error, error],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("outer callback follows the unchecked nested retry");
            assert!(invocation_is_unchecked(ctx, nested));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(inferred.type_args[0].kind(ctx.db), raw.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), a.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, a);
            assert!(matches!(ctx.binding_types.get(&binding(ctx, "x")),
                Some(InferTy::Resolved(ty)) if ty.kind(ctx.db) == raw.kind(ctx.db)));
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), a.kind(ctx.db));
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert!(ctx.attributed_lambdas.contains_key(&args[1]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_nested_unchecked_call_in_lambda_result_replaces_joined_type() {
    with_body(
        "class Box<T> {} interface F<T> { T get(); } \
         class C { void test(Box box) { run(() -> inner(box)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (nested, nested_args) = call(ctx, "inner");
            let lambda = args[0];
            let raw = class(ctx, "Box");
            seed(ctx, nested_args[0], raw);
            seed(ctx, nested, raw);
            let native = function(ctx, None, &[], raw, Nullability::NotNull);
            seed(ctx, lambda, native);
            let retained = nested_raw(ctx, nested, "inner");
            ctx.nested_calls.insert(nested, retained);
            let t = variable(ctx, owner(ctx), 0);
            let candidate = generic(ctx, vec![applied(ctx, "F", &[t])], t, &["T"]);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    assert_eq!(arg, inner);
                    assert!(invocation_is_unchecked(ctx, inner));
                    assert!(!ctx.nested_calls.contains_key(&inner));
                    let raw = class(ctx, "Box");
                    assert!(formal.has_error(ctx.db) || formal.kind(ctx.db) == raw.kind(ctx.db));
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[native],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("joined lambda result is erased");
            assert!(invocation_is_unchecked(ctx, nested));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(ctx.invocation_lambda_results[&nested], expr);
            assert_eq!(inferred.type_args[0].kind(ctx.db), raw.kind(ctx.db));
            assert_eq!(ctx.lambda_targets[&lambda].kind(ctx.db), raw.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, raw);
            resolved_kind(ctx, &ctx.expr_ty(nested), raw);
            assert!(!ctx.propagated_invocations.contains(&nested));
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_two_unchecked_nested_calls_both_retry_without_target() {
    with_body(
        "class Box<T> {} class C { void test(Box box) { run(first(box), second(box)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let raw = class(ctx, "Box");
            let (first, first_args) = call(ctx, "first");
            let (second, second_args) = call(ctx, "second");
            for (nested, argument, name) in [
                (first, first_args[0], "first"),
                (second, second_args[0], "second"),
            ] {
                seed(ctx, argument, raw);
                seed(ctx, nested, Type::new_error(ctx.db));
                let retained = nested_raw(ctx, nested, name);
                ctx.nested_calls.insert(nested, retained);
            }
            let t = variable(ctx, owner(ctx), 0);
            let candidate = generic(ctx, vec![t, t], t, &["T"]);
            let error = Type::new_error(ctx.db);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    assert!(invocation_is_unchecked(ctx, arg));
                    assert!(!ctx.nested_calls.contains_key(&arg));
                    let raw = class(ctx, "Box");
                    assert!(formal.has_error(ctx.db) || formal.kind(ctx.db) == raw.kind(ctx.db));
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[error, error],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("both nested calls are erased");
            assert_eq!(inferred.type_args[0].kind(ctx.db), raw.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, raw);
            for nested in args {
                assert!(invocation_is_unchecked(ctx, nested));
                assert!(!ctx.nested_calls.contains_key(&nested));
                assert!(!ctx.propagated_invocations.contains(&nested));
                resolved_kind(ctx, &ctx.expr_ty(nested), raw);
            }
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_unchecked_full_retry_handles_new_nested_call_in_waiting_callback_result() {
    with_body(
        "class Box<T> {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(Box box) { outer(run(box, x -> inner(box))); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (nested, nested_args) = call(ctx, "inner");
            let raw = class(ctx, "Box");
            seed(ctx, args[0], raw);
            seed(ctx, nested_args[0], raw);
            seed(ctx, nested, raw);
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[1]] else {
                panic!("waiting lambda");
            };
            assert_eq!(body, nested);
            let retained = nested_raw(ctx, nested, "inner");
            ctx.nested_calls.insert(nested, retained);
            let t = variable(ctx, owner(ctx), 0);
            let r = variable(ctx, owner(ctx), 1);
            let candidate = generic(
                ctx,
                vec![applied(ctx, "Box", &[t]), applied(ctx, "Fn", &[t, r])],
                r,
                &["T", "R"],
            );
            let error = Type::new_error(ctx.db);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    let (_, run_args) = call(ctx, "run");
                    assert_eq!(arg, inner);
                    assert!(ctx.attributed_lambdas.contains_key(&run_args[1]));
                    assert!(invocation_is_unchecked(ctx, inner));
                    assert!(!ctx.nested_calls.contains_key(&inner));
                    let raw = class(ctx, "Box");
                    assert!(formal.has_error(ctx.db) || formal.kind(ctx.db) == raw.kind(ctx.db));
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[raw, error],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("unchecked full retry discovers the nested call in attributed result");
            assert!(invocation_is_unchecked(ctx, expr));
            assert!(invocation_is_unchecked(ctx, nested));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert!(!ctx.propagated_invocations.contains(&nested));
            assert_eq!(inferred.type_args[0].kind(ctx.db), object(ctx).kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), raw.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, raw);
            resolved_kind(ctx, &ctx.expr_ty(nested), raw);
            assert_eq!(ctx.invocation_lambda_results[&nested], expr);
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), raw.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_unchecked_nested_under_checked_wrap_replaces_only_the_inner_problem() {
    with_body(
        "class Box<T> {} class C { void test(Box box) { run(wrap(inner(box))); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (wrap, _) = call(ctx, "wrap");
            let (inner, inner_args) = call(ctx, "inner");
            let raw = class(ctx, "Box");
            seed(ctx, inner_args[0], raw);
            let unchecked = nested_raw(ctx, inner, "inner");
            ctx.nested_calls.insert(inner, unchecked.clone());
            let declaring = TypeId::new(
                ctx.db,
                DeclOrigin::Error,
                FqName::from_segments("test", &["wrap"]),
            );
            let w = variable(ctx, declaring, 0);
            let error = Type::new_error(ctx.db);
            let wrap_problem = NestedCall {
                call: wrap,
                owner: declaring,
                declared_bounds: vec![Vec::new()],
                pairs: vec![(w, error)],
                joined: vec![Joined {
                    pair: 0,
                    kind: JoinedKind::Call(Box::new(unchecked)),
                }],
                ret: w,
                throws: Vec::new(),
                exact: Vec::new(),
                recorded: Vec::new(),
                pending: Vec::new(),
            };
            ctx.nested_calls.insert(wrap, wrap_problem);
            seed(ctx, wrap, error);
            seed(ctx, inner, error);
            let t = variable(ctx, owner(ctx), 0);
            let candidate = generic(ctx, vec![t], t, &["T"]);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    let (wrap, _) = call(ctx, "wrap");
                    let raw = class(ctx, "Box");
                    if arg == inner {
                        assert!(formal.has_error(ctx.db));
                        assert!(invocation_is_unchecked(ctx, inner));
                        assert!(!ctx.nested_calls.contains_key(&inner));
                    } else {
                        assert_eq!(arg, wrap);
                        assert_eq!(formal.kind(ctx.db), raw.kind(ctx.db));
                        assert!(!invocation_is_unchecked(ctx, wrap));
                        assert!(ctx.propagated_invocations.contains(&wrap));
                        assert!(ctx.nested_calls.remove(&wrap).is_some());
                    }
                    Some(raw)
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[error],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("deep nested unchecked completion");
            assert!(invocation_is_unchecked(ctx, inner));
            assert!(!invocation_is_unchecked(ctx, wrap));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert!(ctx.propagated_invocations.contains(&wrap));
            assert!(!ctx.propagated_invocations.contains(&inner));
            assert!(!ctx.nested_calls.contains_key(&wrap));
            assert!(!ctx.nested_calls.contains_key(&inner));
            assert_eq!(inferred.type_args[0].kind(ctx.db), raw.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, raw);
            resolved_kind(ctx, &ctx.expr_ty(wrap), raw);
            resolved_kind(ctx, &ctx.expr_ty(inner), raw);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_failed_nested_unchecked_retry_does_not_invent_a_retyped_leaf() {
    with_body(
        "class A {} class Box<T> {} class C { void test(Box box,A a) \
         { run(inner(box), a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let (nested, nested_args) = call(ctx, "inner");
            let raw = class(ctx, "Box");
            let a = class(ctx, "A");
            seed(ctx, nested_args[0], raw);
            seed(ctx, args[1], a);
            let error = Type::new_error(ctx.db);
            seed(ctx, nested, error);
            let retained = nested_raw(ctx, nested, "inner");
            ctx.nested_calls.insert(nested, retained);
            let t = variable(ctx, owner(ctx), 0);
            let candidate = generic(ctx, vec![applied(ctx, "Box", &[t]), t], t, &["T"]);
            let inferred = InferenceWalk::with_retype_poly_argument(
                |ctx, arg, formal| {
                    let (inner, _) = call(ctx, "inner");
                    assert_eq!(arg, inner);
                    assert!(invocation_is_unchecked(ctx, inner));
                    assert!(!ctx.nested_calls.contains_key(&inner));
                    if !formal.has_error(ctx.db) {
                        let raw = class(ctx, "Box");
                        assert!(matches!(formal.kind(ctx.db), TypeKind::Applied { base, .. }
                            if matches!(raw.kind(ctx.db), TypeKind::Applied { base: expected, .. }
                                if expected == base)));
                    }
                    None
                },
                || {
                    infer_generic_invocation::<InferenceWalk>(
                        ctx,
                        expr,
                        &candidate,
                        &[error, a],
                        &args,
                        Applicability::Applies,
                    )
                },
            )
            .expect("missing result during nested unchecked retype");
            assert!(invocation_is_unchecked(ctx, nested));
            assert!(!ctx.nested_calls.contains_key(&nested));
            assert_eq!(ctx.expr_ty(nested), InferTy::Resolved(error));
            assert!(!invocation_is_unchecked(ctx, expr));
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            resolved_kind(ctx, &inferred.ty, a);
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
