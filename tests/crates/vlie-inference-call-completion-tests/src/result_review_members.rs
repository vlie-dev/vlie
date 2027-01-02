// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Result attribution of selected methods, receiver sites and constructors.

use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_call_completion::{
    call_result_completion::{ResultReceiver, infer_call_result, type_selected_member},
    extension_applicability::{call_names, type_extension_call},
    invocation_and_lambda_attribution::call_candidates,
};
use vlie_inference_context::{
    InferenceContext,
    context::LambdaReceiver,
    pcla::bind_receiver,
    state::{
        Applicability, CallCandidates, CallDiagnosis, CallSelection, Candidate, Receiver,
        ReceiverSelection, Site,
    },
};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_test_mocks::InferenceWalk;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::setup::{call, class, kotlin, seed, with_body};

fn base<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> TypeId<'db> {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        panic!("fixture class type");
    };
    *base
}

fn member<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, name: &str) -> ResolvedName<'db> {
    let owner = base(ctx, ty);
    let members = ctx.type_decl(owner).members(ctx.db);
    let entry = members
        .iter()
        .find(|m| m.name.as_str() == name)
        .expect("fixture member");
    ResolvedName::Member {
        owner,
        member_index: entry.member_index,
    }
}

fn applied<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, arg: Type<'db>) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: base(ctx, ty),
            args: Box::new([TypeArg::Invariant(arg)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn object_class<'db>(ctx: &InferenceContext<'db>) -> TypeId<'db> {
    vlie_declaration_index::workspace_type_index(ctx.db).lookup("java.lang", "Object")[0]
}

fn receiver_of<'db>(ctx: &InferenceContext<'db>, call: ExprId<'db>) -> ExprId<'db> {
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[call]
    else {
        panic!("written receiver")
    };
    receiver
}

fn selected<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Option<&InferTy<'db>>,
    name: &str,
    args: &[ExprId<'db>],
    known: &[Option<Type<'db>>],
) -> Candidate<'db> {
    let mut candidates =
        match call_candidates::<InferenceWalk>(ctx, expr, receiver, name, args, known) {
            CallCandidates::Functions(candidates) | CallCandidates::Extensions(candidates) => {
                candidates
            }
            other => panic!(
                "expected function candidates: {}",
                match other {
                    CallCandidates::Inaccessible(_) => "inaccessible",
                    _ => "no functions",
                }
            ),
        };
    assert_eq!(candidates.len(), 1);
    candidates.pop().expect("unique selection")
}

#[test]
fn infer_call_result_erases_raw_instance_method_even_with_concrete_argument() {
    with_body(
        "class A {} class Host<T> { <U> U pick(U v) { return v; } } \
         class Use { void test(Host h, A a) { h.pick(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let receiver = receiver_of(ctx, expr);
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let resolved = member(ctx, host, "pick");
            let raw = InferTy::Resolved(host);
            seed(ctx, receiver, host);
            seed(ctx, args[0], a);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Declared,
            };
            let site = ResultReceiver {
                expr: Some(receiver),
                inferred: &Some(raw),
                resolved: Some(host),
            };
            let declared =
                Candidate::of(ctx, &resolved, Site::Declared).expect("generic declaration");
            assert!(
                declared.is_generic(),
                "erasure must bypass generic result inference"
            );
            for candidate in [Some(declared), None] {
                let result = infer_call_result::<InferenceWalk>(
                    ctx,
                    &call,
                    &site,
                    &resolved,
                    candidate,
                    Applicability::Applies,
                );
                let InferTy::Resolved(ret) = result else {
                    panic!("resolved erasure")
                };
                assert_eq!(base(ctx, ret), object_class(ctx));
                assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
                assert!(!ctx.nested_calls.contains_key(&expr));
                assert!(ctx.in_progress.diagnostics.is_empty());
            }
        },
    );
}

#[test]
fn selected_raw_method_erases_bounded_result_and_keeps_navigation() {
    with_body(
        "class A {} class B extends A {} class Host<T extends A> { T take() { return null; } } \
         class Use { void test(Host h) { h.take(); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let host = class(ctx, "Host");
            let receiver = receiver_of(ctx, expr);
            let a = class(ctx, "A");
            let resolved = member(ctx, host, "take");
            let selected = Candidate::of(ctx, &resolved, Site::Declared).expect("method");
            seed(ctx, receiver, host);
            let result = type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &selected,
                &[],
                &args,
                &[],
                Some(host),
            )
            .expect("selected raw method");
            let InferTy::Resolved(result) = result else {
                panic!("bounded erasure")
            };
            assert_eq!(base(ctx, result), base(ctx, a));
            let ResolvedName::Member {
                owner,
                member_index,
            } = resolved
            else {
                panic!("member")
            };
            assert_eq!(
                ctx.in_progress.call_resolutions.get(expr),
                Some(&Some((owner, member_index)))
            );
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_raw_supertype_erases_even_when_written_class_is_not_generic() {
    with_body(
        "class A {} class Host<T extends A> { T take() { return null; } } \
         class Raw extends Host {} class Use { void test(Raw r) { r.take(); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let raw = class(ctx, "Raw");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let receiver = receiver_of(ctx, expr);
            seed(ctx, receiver, raw);
            let name = member(ctx, host, "take");
            let candidate = Candidate::of(ctx, &name, Site::Declared).expect("base member");
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "take",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let site = ResultReceiver {
                expr: Some(receiver),
                inferred: &Some(InferTy::Resolved(raw)),
                resolved: Some(raw),
            };
            let first = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &site,
                &name,
                None,
                Applicability::Applies,
            );
            let second = type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Some(raw),
            )
            .expect("selected raw inherited member");
            assert_eq!(first, second);
            assert!(matches!(first, InferTy::Resolved(ty) if base(ctx, ty) == base(ctx, a)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_implicit_raw_supertype_uses_erasure_without_written_receiver() {
    with_body(
        "class A {} class Host<T extends A> { T take() { return null; } } \
         class Use extends Host { void test() { take(); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let name = member(ctx, host, "take");
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "take",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let receiver = ResultReceiver {
                expr: None,
                inferred: &None,
                resolved: None,
            };
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &receiver,
                &name,
                None,
                Applicability::Applies,
            );
            assert!(matches!(result, InferTy::Resolved(ty) if base(ctx, ty) == base(ctx, a)));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.dispatch_receivers.is_empty());
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_static_method_on_raw_receiver_still_infers_type_arguments() {
    with_body(
        "class A {} class Host<T> { static <U> U pick(U u) { return u; } } \
         class Use { void test(Host h, A a) { h.pick(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let receiver = receiver_of(ctx, expr);
            seed(ctx, receiver, host);
            seed(ctx, args[0], a);
            let name = member(ctx, host, "pick");
            let declaration = Candidate::of(ctx, &name, Site::Declared).expect("static generic");
            let own = declaration.type_params.as_ref().expect("U").owner;
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Declared,
            };
            let site = ResultReceiver {
                expr: Some(receiver),
                inferred: &Some(InferTy::Resolved(host)),
                resolved: Some(host),
            };
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &site,
                &name,
                Some(declaration),
                Applicability::Applies,
            );
            let InferTy::Resolved(result) = result else {
                panic!("generic result")
            };
            assert_eq!(base(ctx, result), base(ctx, a));
            let (actual_owner, witnesses) = &ctx.in_progress.method_type_args[&expr];
            assert_eq!(*actual_owner, own);
            assert_eq!(witnesses.len(), 1);
            assert_eq!(base(ctx, witnesses[0]), base(ctx, a));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_parameterized_site_substitutes_inherited_member_return() {
    kotlin(
        "class A; open class Base<T> { fun get(): T = TODO() }; \
         class Host<T> : Base<T>(); fun test(h: Host<A>) = h.get()",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let recv = receiver_of(ctx, expr);
            let host = applied(ctx, class(ctx, "Host"), class(ctx, "A"));
            let a = class(ctx, "A");
            let declaration = member(ctx, class(ctx, "Base"), "get");
            seed(ctx, recv, host);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "get",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let site = ResultReceiver {
                expr: Some(recv),
                inferred: &Some(InferTy::Resolved(host)),
                resolved: Some(host),
            };
            ctx.record_lowering_facts = true;
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &site,
                &declaration,
                None,
                Applicability::Applies,
            );
            assert_eq!(result, InferTy::Resolved(a));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            let fact = &ctx.kotlin_invocations[&expr];
            let ResolvedName::Member {
                owner,
                member_index,
            } = declaration
            else {
                panic!("member")
            };
            assert_eq!(fact.member, (owner, member_index));
            assert!(!fact.awaits_completion);
            assert!(!fact.is_constructor);
            assert_eq!(fact.signature_parameters.as_deref(), Some(&[][..]));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_generic_extension_infers_from_written_receiver_without_value_arguments() {
    kotlin(
        "class A; class Box<T>; fun <T> Box<T>.first(): T = TODO(); \
         fun test(box: Box<A>) = box.first()",
        |ctx| {
            let (expr, args) = call(ctx, "first");
            let recv = receiver_of(ctx, expr);
            let a = class(ctx, "A");
            let box_type = applied(ctx, class(ctx, "Box"), a);
            seed(ctx, recv, box_type);
            let receiver_ty = InferTy::Resolved(box_type);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "first",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let (name, result) = type_extension_call::<InferenceWalk>(ctx, &call, box_type, false)
                .expect("selected extension");
            assert_eq!(result, InferTy::Resolved(a));
            let owner = Candidate::of(ctx, &name, Site::Declared)
                .expect("declaration")
                .type_params
                .expect("T")
                .owner;
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));

            // Bare argument pre-attribution intentionally omits an extension
            // with no callbacks. Result attribution can reread its declaration.
            let site = ResultReceiver {
                expr: Some(recv),
                inferred: &Some(receiver_ty),
                resolved: Some(box_type),
            };
            ctx.in_progress.method_type_args.remove(&expr);
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &site,
                &name,
                None,
                Applicability::Applies,
            );
            assert_eq!(result, InferTy::Resolved(a));
            assert_eq!(ctx.in_progress.method_type_args[&expr], (owner, vec![a]));
            assert!(!ctx.nested_calls.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn result_member_extension_uses_dispatch_type_argument_not_extended_type() {
    kotlin(
        "class A; class B; class Host<T> { fun A.get(): T = TODO() }; \
         fun test(a: A) = scope { a.get() }",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let (_, scope_args) = call(ctx, "scope");
            let scope = ctx
                .bwsm
                .scopes
                .lambda_scopes(ctx.bwsm.scopes.scope_of(expr))
                .next()
                .expect("implicit dispatch scope");
            let a = class(ctx, "A");
            let b = class(ctx, "B");
            let host = applied(ctx, class(ctx, "Host"), b);
            bind_receiver(
                ctx,
                scope,
                LambdaReceiver {
                    lambda: scope_args[0],
                    ty: host,
                },
            );
            let recv = receiver_of(ctx, expr);
            seed(ctx, recv, a);
            let receiver_ty = InferTy::Resolved(a);
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "get",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            let names = call_names::<InferenceWalk>(ctx, &call, a, ArityFallback::Refused);
            assert_eq!(names.len(), 1);
            let reached = &names[0];
            assert_eq!(reached.dispatch, Some(host));
            let name = reached.name.clone();
            let mut candidate =
                Candidate::member_extension_function(ctx, &name, host).expect("member extension");
            assert_eq!(candidate.dispatch, Some(host));
            assert!(candidate.extended.is_some());
            assert!(candidate.cls_subst.is_some());
            assert_eq!(candidate.result.read(ctx), b);
            assert_eq!(candidate.params, vec![a]);
            candidate.params.clear();
            let site = ResultReceiver {
                expr: Some(recv),
                inferred: &Some(receiver_ty),
                resolved: Some(a),
            };
            ctx.record_lowering_facts = true;
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &site,
                &name,
                Some(candidate),
                Applicability::Applies,
            );
            assert_eq!(result, InferTy::Resolved(b));
            assert_eq!(ctx.in_progress.dispatch_receivers.get(&expr), Some(&host));
            assert_eq!(ctx.kotlin_invocations[&expr].extension_receiver, Some(a));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
        },
    );
}

#[test]
fn result_ordinary_call_discards_stale_dispatch_receiver_after_retry() {
    kotlin(
        "class A; class Host; fun take(a: A): A = a; fun test(a: A) = take(a)",
        |ctx| {
            let (expr, args) = call(ctx, "take");
            let a = class(ctx, "A");
            let host = class(ctx, "Host");
            seed(ctx, args[0], a);
            ctx.in_progress.dispatch_receivers.insert(expr, host);
            let candidate = selected(ctx, expr, None, "take", &args, &[Some(a)]);
            assert_eq!(candidate.dispatch, None);
            let name = candidate.name.clone();
            let call = ReceiverCall {
                expr_id: expr,
                method_name: "take",
                args: &args,
                arg_tys: &[InferTy::Resolved(a)],
                type_args: &[],
                pass: Pass::Declared,
            };
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &call,
                &ResultReceiver {
                    expr: None,
                    inferred: &None,
                    resolved: None,
                },
                &name,
                Some(candidate),
                Applicability::Applies,
            );
            assert_eq!(result, InferTy::Resolved(a));
            assert!(!ctx.in_progress.dispatch_receivers.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}

#[test]
fn selected_private_member_checks_visibility_and_retains_result_for_diagnosis() {
    kotlin(
        "class A; class Host { private fun get(): A = A() }; fun test(h: Host) = h.get()",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let recv = receiver_of(ctx, expr);
            seed(ctx, recv, host);
            let name = member(ctx, host, "get");
            let candidate = Candidate::of(ctx, &name, Site::Receiver(Receiver::written(host)))
                .expect("hidden declaration");
            assert!(!candidate.accessible);
            let result = type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[],
                &args,
                &[],
                Some(host),
            );
            assert_eq!(result, Some(InferTy::Resolved(a)));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::KInvisibleReference
            );
            assert_eq!(ctx.in_progress.diagnostics[0].range, ctx.access_range(expr));
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
        },
    );
}

#[test]
fn selected_java_member_uses_retained_selection_diagnosis_without_duplicate_access_report() {
    with_body(
        "class A {} class Host { private <T> T pick(T t) { return t; } } \
         class Use { void test(Host h, A a) { h.pick(a); } }",
        Language::Java,
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let name = member(ctx, host, "pick");
            let candidate = Candidate::of(ctx, &name, Site::Receiver(Receiver::written(host)))
                .expect("private generic declaration");
            assert!(!candidate.accessible);
            let recv = receiver_of(ctx, expr);
            seed(ctx, recv, host);
            seed(ctx, args[0], a);
            let reported_range = ctx.access_range(expr);
            ctx.in_progress.diagnostics.push(Diagnostic::new(
                DiagnosticKind::InaccessibleMember,
                reported_range,
            ));
            ctx.receiver_selections.insert(
                expr,
                ReceiverSelection {
                    site: host,
                    selection: CallSelection {
                        lists: vec![candidate.clone()],
                        accessible: None,
                        type_args: Vec::new(),
                        pertinent: vec![a],
                        applicable: None,
                        best: None,
                        has_unique_best: false,
                        undecided: false,
                    },
                    diagnosis: CallDiagnosis {
                        selected: None,
                        applicability: Applicability::NoneApplies,
                        fixed_arity_varargs: None,
                    },
                },
            );
            let result = type_selected_member::<InferenceWalk>(
                ctx,
                expr,
                &candidate,
                &[InferTy::Resolved(a)],
                &args,
                &[],
                Some(host),
            )
            .expect("recovery candidate");
            assert!(matches!(result, InferTy::Resolved(t) if base(ctx, t) == base(ctx, a)));
            assert_eq!(ctx.in_progress.diagnostics.len(), 1);
            assert_eq!(
                ctx.in_progress.diagnostics[0].kind,
                DiagnosticKind::InaccessibleMember
            );
            assert_eq!(ctx.in_progress.diagnostics[0].range, reported_range);
            assert_eq!(ctx.in_progress.method_type_args[&expr].1.len(), 1);
            assert!(ctx.in_progress.call_resolutions.get(expr).is_some());
        },
    );
}

#[test]
fn infer_call_result_written_receiver_with_unresolved_type_uses_declared_site() {
    kotlin(
        "class A; class Host { fun get(): A = A() }; fun test(h: Host) = h.get()",
        |ctx| {
            let (expr, args) = call(ctx, "get");
            let receiver = receiver_of(ctx, expr);
            let host = class(ctx, "Host");
            let a = class(ctx, "A");
            let declaration = member(ctx, host, "get");
            let unresolved = ctx.table.fresh_var();
            ctx.in_progress.record_expr(receiver, unresolved.clone());
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "get",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let resolved = infer_call_result::<InferenceWalk>(
                ctx,
                &request,
                &ResultReceiver {
                    expr: Some(receiver),
                    inferred: &Some(unresolved),
                    resolved: None,
                },
                &declaration,
                None,
                Applicability::Applies,
            );
            assert_eq!(resolved, InferTy::Resolved(a));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert_eq!(ctx.kotlin_invocations[&expr].member.0, base(ctx, host));
            assert!(
                ctx.in_progress.diagnostics.is_empty(),
                "the receiver's unresolved type is the caller's recovery concern"
            );
        },
    );
}

#[test]
fn infer_implicit_member_extension_result_substitutes_enclosing_generic_dispatch() {
    kotlin(
        "class A; class B; open class Host<T> { fun A.pick(): T = TODO() }; \
         class Use : Host<B>() { fun A.test() = pick() }",
        |ctx| {
            let (expr, args) = call(ctx, "pick");
            let host = class(ctx, "Host");
            let b = class(ctx, "B");
            let ResolvedName::Member {
                owner,
                member_index,
            } = member(ctx, host, "pick")
            else {
                panic!("extension declaration")
            };
            let name = ResolvedName::Extension {
                receiver: owner,
                member_index,
            };
            let request = ReceiverCall {
                expr_id: expr,
                method_name: "pick",
                args: &args,
                arg_tys: &[],
                type_args: &[],
                pass: Pass::Declared,
            };
            ctx.record_lowering_facts = true;
            let result = infer_call_result::<InferenceWalk>(
                ctx,
                &request,
                &ResultReceiver {
                    expr: None,
                    inferred: &None,
                    resolved: None,
                },
                &name,
                None,
                Applicability::Applies,
            );
            assert_eq!(result, InferTy::Resolved(b));
            assert_eq!(ctx.kotlin_invocations[&expr].member, (owner, member_index));
            assert!(!ctx.in_progress.method_type_args.contains_key(&expr));
            assert!(ctx.in_progress.diagnostics.is_empty());
        },
    );
}
