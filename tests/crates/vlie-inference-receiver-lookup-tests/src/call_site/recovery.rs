// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn call_diagnostics_deduplicate_unsettled_inference_per_invocation() {
    use vlie_diagnostics::DiagnosticKind;
    let (fixture, file) = kotlin("fun f() { a(); b() }");
    let mut ctx = context(fixture.db(), file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    report_unsettled_inference(&mut ctx, calls[0]);
    report_unsettled_inference(&mut ctx, calls[0]);
    report_unsettled_inference(&mut ctx, calls[1]);
    detect_no_information_for_type_param(&mut ctx, calls[0], "T");
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KInternalError)
            .count(),
        2
    );
    assert_eq!(
        ctx.in_progress.diagnostics.last().unwrap().kind,
        DiagnosticKind::KNoInformationForTypeParameter
    );
    assert_eq!(
        ctx.in_progress.diagnostics.last().unwrap().args[0].as_str(),
        "T"
    );
}

#[test]
fn deferred_assignment_replay_replaces_open_variable_and_deduplicates() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_inference_constraints::{Bound, BoundSource};
    use vlie_inference_context::context::{DeferredAssignability, DeferredAssignabilityKind};
    use vlie_type_model::{InferVarFlavour, PrimitiveType};
    let (fixture, file) = kotlin("fun f() { g(1); h() }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    let expr = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Literal(_)))[0];
    let id = ctx.pcla.variable(calls[0], 0);
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let int = ctx.value_type(PrimitiveType::Int);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let bound = Bound::lower(int, BoundSource::Receiver);
    defer_postponed_check(
        &mut ctx,
        &[(id, bound), (id, bound)],
        DeferredAssignability {
            expr,
            actual: open,
            expected: boolean,
            kind: DeferredAssignabilityKind::Assignment,
        },
    );
    replay_postponed_assignability(&mut ctx, calls[0], &[int]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KTypeMismatch
    );
    replay_postponed_assignability(&mut ctx, calls[0], &[int]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    defer_postponed_check(
        &mut ctx,
        &[(id, bound)],
        DeferredAssignability {
            expr,
            actual: open,
            expected: int,
            kind: DeferredAssignabilityKind::Assignment,
        },
    );
    replay_postponed_assignability(&mut ctx, calls[0], &[int]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    defer_postponed_check(
        &mut ctx,
        &[(id, bound)],
        DeferredAssignability {
            expr,
            actual: open,
            expected: boolean,
            kind: DeferredAssignabilityKind::Argument(calls[0]),
        },
    );
    replay_postponed_assignability(&mut ctx, calls[0], &[int]);
    assert_eq!(
        ctx.in_progress.diagnostics.last().unwrap().kind,
        DiagnosticKind::KInapplicableCandidate
    );
}

#[test]
fn non_generic_java_method_reads_actual_selected_member() {
    use crate::fixture::java;
    let (fixture, file) =
        java("class X { int a() { return 1; } <T> T b() { return null; } void f() { a(); b(); } }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 2);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "X").unwrap();
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call { method_name, .. } => Some((id, method_name.clone())),
            _ => None,
        })
        .collect();
    for (call, name) in calls {
        assert!(!resolves_to_non_generic_method(&ctx, call));
        let plain = name.as_str() == "a";
        ctx.in_progress
            .call_resolutions
            .insert(call, Some((owner, if plain { 0 } else { 1 })));
        assert_eq!(resolves_to_non_generic_method(&ctx, call), plain);
    }
}

#[test]
fn source_modifier_lookup_and_callback_classification() {
    use vlie_item_tree::Modifiers;
    let (fixture, file) = kotlin(
        "inline fun inlineCall(block: () -> Unit){}\nfun f() { inlineCall { }; consume(::f); consume(1) }",
    );
    let ctx = context(fixture.db(), file, 1, 0);
    assert!(
        source_modifiers(
            &ctx,
            &ResolvedName::TopLevelFn {
                file,
                item_index: 0
            }
        )
        .contains(Modifiers::INLINE)
    );
    assert!(
        !source_modifiers(
            &ctx,
            &ResolvedName::TopLevelFn {
                file,
                item_index: 1
            }
        )
        .contains(Modifiers::INLINE)
    );
    assert_eq!(
        source_modifiers(&ctx, &ResolvedName::Error),
        Modifiers::default()
    );
    let candidates = crate::fixture::exprs(&ctx, |e| {
        matches!(
            e,
            Expr::Lambda { .. } | Expr::MethodRef { .. } | Expr::Literal(_)
        )
    });
    assert_eq!(
        candidates
            .iter()
            .filter(|id| is_callback_argument(&ctx, **id))
            .count(),
        2
    );
}

#[test]
fn nested_call_error_detection_descends_joined_calls_but_skips_callback_placeholder() {
    use vlie_inference_context::state::{Joined, JoinedKind, JoinedLambda, NestedCall};
    let (fixture, file) = kotlin("fun f() { g(h(1)) }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    let owner = nominal(db, "p", "Method");
    let unit = ctx.unit_type();
    let error = Type::new_error(db);
    let make = |call, arg, joined| NestedCall {
        call,
        owner,
        declared_bounds: vec![],
        pairs: vec![(unit, arg)],
        joined,
        ret: unit,
        throws: vec![],
        exact: vec![],
        recorded: vec![],
        pending: vec![],
    };
    assert!(!nested_call_has_error_arg(
        &ctx,
        &make(calls[0], unit, vec![])
    ));
    assert!(nested_call_has_error_arg(
        &ctx,
        &make(calls[0], error, vec![])
    ));
    let inner = make(calls[1], error, vec![]);
    let outer = make(
        calls[0],
        unit,
        vec![Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(inner)),
        }],
    );
    assert!(nested_call_has_error_arg(&ctx, &outer));
    let lambda = make(
        calls[0],
        error,
        vec![Joined {
            pair: 0,
            kind: JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: vec![],
            }),
        }],
    );
    assert!(!nested_call_has_error_arg(&ctx, &lambda));
}

#[test]
fn abstract_super_reports_only_when_selected_member_has_no_implementation() {
    use crate::fixture::java;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_type_model::InferTy;
    let (fixture, file) = java(
        "abstract class A { abstract void missing(); void present() {} } class B extends A { void missing() {} void test() { super.missing(); super.present(); this.missing(); } }",
    );
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 1);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "A").unwrap();
    let site = applied(db, owner, &[]);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call {
                receiver: Some(r),
                method_name,
                ..
            } => Some((id, *r, method_name.clone())),
            _ => None,
        })
        .collect();
    for (call, receiver, name) in calls {
        ctx.in_progress
            .expr_tys
            .insert(receiver, InferTy::Resolved(site));
        report_abstract_super_call(
            &mut ctx,
            call,
            owner,
            if name.as_str() == "present" { 1 } else { 0 },
        );
    }
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::AbstractMemberAccessedDirectly)
            .count(),
        1
    );
}

#[test]
fn kotlin_inner_class_can_be_distinguished_from_static_nested_class() {
    let (fixture, file) = kotlin("class Outer { inner class Inner; class Nested }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Outer").unwrap();
    let inner =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, owner, "Inner").unwrap();
    let nested =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, owner, "Nested").unwrap();
    assert!(is_kotlin_inner_class(&ctx, inner));
    assert!(!is_kotlin_inner_class(&ctx, nested));
    assert!(!is_kotlin_inner_class(&ctx, owner));
}
