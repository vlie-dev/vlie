// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation;
use vlie_inference_context::{
    InferenceContext,
    state::{Applicability, Candidate, OwnTypeParams},
};
use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{binding, call, class, function, owner, seed, with_body};

fn apply<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[Type<'db>]) -> Type<'db> {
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

fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    formals: Vec<Type<'db>>,
    result: Type<'db>,
    names: &[&str],
) -> Candidate<'db> {
    let signature = function(ctx, None, &formals, result, Nullability::NotNull);
    let mut candidate = function_invoke_candidate(ctx, signature, formals, result);
    candidate.method_name = "run".into();
    candidate.type_params = Some(OwnTypeParams {
        owner: owner(ctx),
        names: names.iter().map(|name| (*name).into()).collect(),
        bounds: vec![Vec::new(); names.len()],
        rigid_params: None,
    });
    candidate
}

fn lambda_body<'db>(ctx: &InferenceContext<'db>, lambda: ExprId<'db>) -> ExprId<'db> {
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        panic!("lambda argument");
    };
    body
}

fn object<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let object =
        vlie_declaration_index::workspace_type_index(ctx.db).lookup("java.lang", "Object")[0];
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: object,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    )
}

fn binding_kind<'db>(ctx: &InferenceContext<'db>, name: &str, expected: Type<'db>) {
    let Some(InferTy::Resolved(actual)) = ctx.binding_types.get(&binding(ctx, name)) else {
        panic!("attributed parameter {name}");
    };
    assert_eq!(actual.kind(ctx.db), expected.kind(ctx.db), "{name}");
}

#[test]
fn java_review_two_atom_cycle_fixes_first_input_and_transfers_output_to_second() {
    with_body(
        "class A {} class B {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b) { run(x -> b, y -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let formals = vec![apply(ctx, "Fn", &[t, r]), apply(ctx, "Fn", &[r, t])];
            let result_shape = apply(ctx, "Fn", &[t, r]);
            let candidate = candidate(ctx, formals, result_shape, &["T", "R"]);
            for (arg, result) in [(args[0], b), (args[1], a)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, error],
                &args,
                Applicability::Applies,
            )
            .expect("mutually dependent invocation");
            let default = object(ctx);
            assert_eq!(inferred.type_args[0].kind(ctx.db), default.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), b.kind(ctx.db));
            binding_kind(ctx, "x", default);
            binding_kind(ctx, "y", b);
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert_eq!(ctx.lambda_targets[&args[0]].kind(ctx.db), b.kind(ctx.db));
            assert_eq!(
                ctx.lambda_targets[&args[1]].kind(ctx.db),
                default.kind(ctx.db),
            );
            assert!(ctx.attributed_lambdas.contains_key(&args[0]));
            assert!(ctx.attributed_lambdas.contains_key(&args[1]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_reversed_cycle_uses_argument_order_for_the_default_variable() {
    with_body(
        "class A {} class B {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b) { run(y -> a, x -> b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let candidate = candidate(
                ctx,
                vec![apply(ctx, "Fn", &[r, t]), apply(ctx, "Fn", &[t, r])],
                t,
                &["T", "R"],
            );
            for (arg, result) in [(args[0], a), (args[1], b)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, error],
                &args,
                Applicability::Applies,
            )
            .expect("reversed mutually dependent invocation");
            let default = object(ctx);
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), default.kind(ctx.db));
            binding_kind(ctx, "y", default);
            binding_kind(ctx, "x", a);
            assert_eq!(ctx.lambda_targets[&args[0]].kind(ctx.db), a.kind(ctx.db),);
            assert_eq!(
                ctx.lambda_targets[&args[1]].kind(ctx.db),
                default.kind(ctx.db),
            );
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved invocation");
            };
            assert_eq!(ret.kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.denotable, vec![true, true]);
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_three_atom_cycle_releases_each_consumer_after_first_default() {
    with_body(
        "class A {} class B {} class D {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b, D d) { run(x -> b, z -> a, y -> d); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let d = class(ctx, "D");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let s = variable(ctx, 2);
            let candidate = candidate(
                ctx,
                vec![
                    apply(ctx, "Fn", &[t, r]),
                    apply(ctx, "Fn", &[s, t]),
                    apply(ctx, "Fn", &[r, s]),
                ],
                s,
                &["T", "R", "S"],
            );
            for (arg, result) in [(args[0], b), (args[1], a), (args[2], d)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, error, error],
                &args,
                Applicability::Applies,
            )
            .expect("three-member dependency cycle");
            let default = object(ctx);
            for (actual, expected) in inferred.type_args.iter().zip([default, b, d]) {
                assert_eq!(actual.kind(ctx.db), expected.kind(ctx.db));
            }
            binding_kind(ctx, "x", default);
            binding_kind(ctx, "y", b);
            binding_kind(ctx, "z", d);
            assert_eq!(ctx.lambda_targets[&args[0]].kind(ctx.db), b.kind(ctx.db));
            assert_eq!(
                ctx.lambda_targets[&args[1]].kind(ctx.db),
                default.kind(ctx.db)
            );
            assert_eq!(ctx.lambda_targets[&args[2]].kind(ctx.db), d.kind(ctx.db));
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved invocation result");
            };
            assert_eq!(ret.kind(ctx.db), d.kind(ctx.db));
            assert_eq!(
                ctx.in_progress.method_type_args[&expr].1,
                inferred.type_args,
            );
            assert!(
                args.iter()
                    .all(|arg| ctx.attributed_lambdas.contains_key(arg))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_applicability_retains_cycle_without_premature_callback_bindings() {
    with_body(
        "class A {} class B {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b) { outer(run(x -> b, y -> a)); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let formals = vec![apply(ctx, "Fn", &[t, r]), apply(ctx, "Fn", &[r, t])];
            let candidate = candidate(ctx, formals.clone(), t, &["T", "R"]);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            for (arg, result) in [(args[0], b), (args[1], a)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, error],
                &args,
                Applicability::Applies,
            )
            .expect("provisional invocation");
            let pending = ctx.nested_calls.get(&expr).expect("retained invocation");
            assert_eq!(pending.owner, owner(ctx));
            assert_eq!(pending.ret, t);
            assert_eq!(pending.pending, vec![(0, args[0]), (1, args[1])]);
            assert_eq!(
                pending.pairs,
                vec![(formals[0], error), (formals[1], error)]
            );
            assert!(pending.exact.is_empty());
            assert!(pending.joined.is_empty());
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(!ctx.binding_types.contains_key(&binding(ctx, "x")));
            assert!(!ctx.binding_types.contains_key(&binding(ctx, "y")));
            assert!(
                args.iter()
                    .all(|arg| !ctx.attributed_lambdas.contains_key(arg))
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_proper_plain_input_prevents_cycle_default_from_widening_parameter() {
    with_body(
        "class A {} class B {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b) { run(a, x -> b, y -> a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let candidate = candidate(
                ctx,
                vec![t, apply(ctx, "Fn", &[t, r]), apply(ctx, "Fn", &[r, t])],
                r,
                &["T", "R"],
            );
            seed(ctx, args[0], a);
            for (arg, result) in [(args[1], b), (args[2], a)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[a, error, error],
                &args,
                Applicability::Applies,
            )
            .expect("cycle with a plain argument");
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), b.kind(ctx.db));
            binding_kind(ctx, "x", a);
            binding_kind(ctx, "y", b);
            assert_eq!(ctx.expr_ty(args[0]), InferTy::Resolved(a));
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), b.kind(ctx.db));
            assert_eq!(ctx.lambda_targets[&args[2]].kind(ctx.db), a.kind(ctx.db));
            let InferTy::Resolved(ret) = inferred.ty else {
                panic!("resolved invocation result");
            };
            assert_eq!(ret.kind(ctx.db), b.kind(ctx.db));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn java_review_explicit_lambda_constrains_implicit_consumer_without_waiting() {
    with_body(
        "class A {} class B {} interface Fn<X,Y> { Y apply(X x); } \
         class C { void test(A a, B b) { run(y -> a, (A x) -> b); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "run");
            let t = variable(ctx, 0);
            let r = variable(ctx, 1);
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let candidate = candidate(
                ctx,
                vec![apply(ctx, "Fn", &[r, t]), apply(ctx, "Fn", &[t, r])],
                t,
                &["T", "R"],
            );
            for (arg, result) in [(args[0], a), (args[1], b)] {
                let body = lambda_body(ctx, arg);
                seed(ctx, body, result);
            }
            let native = function(ctx, None, &[a], b, Nullability::NotNull);
            seed(ctx, args[1], native);
            ctx.binding_types
                .insert(binding(ctx, "x"), InferTy::Resolved(a));
            let error = Type::new_error(ctx.db);
            let inferred = infer_generic_invocation::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[error, native],
                &args,
                Applicability::Applies,
            )
            .expect("explicit lambda breaks the dependency cycle");
            assert_eq!(inferred.type_args[0].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(inferred.type_args[1].kind(ctx.db), b.kind(ctx.db));
            binding_kind(ctx, "x", a);
            binding_kind(ctx, "y", b);
            assert!(ctx.attributed_lambdas.contains_key(&args[0]));
            assert!(!ctx.attributed_lambdas.contains_key(&args[1]));
            assert_eq!(ctx.lambda_targets[&args[0]].kind(ctx.db), a.kind(ctx.db));
            assert_eq!(ctx.lambda_targets[&args[1]].kind(ctx.db), b.kind(ctx.db));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
