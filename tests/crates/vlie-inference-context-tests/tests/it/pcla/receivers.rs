// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit receivers whose type is a variable of the body.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_constraints::BoundSource;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::context::LambdaReceiver;
use vlie_inference_context::pcla::{
    bind_receiver, report_stub_receiver, semi_fix_receiver, unfixed_explicit_receiver,
};
use vlie_type_model::{InferTy, Type, TypeKind};
use vlie_type_views::kotlin_view::builtin;

use super::{
    argument, boxed, class, fixed, in_body, lower, not_null, open, platform, record, upper,
    variable,
};
use crate::support::{call_of, context, java, kotlin};

const STUB_RECEIVER: DiagnosticKind = DiagnosticKind::KBuilderInferenceStubReceiverEscapes;

/// Gives the argument of `first` the type `ty` and returns what the body
/// then reads as its range when it is an unfixed receiver.
fn unfixed<'db>(ctx: &mut InferenceContext<'db>, ty: Type<'db>) -> Option<rowan::TextRange> {
    let receiver = argument(ctx, "first", 0);
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
    unfixed_explicit_receiver(ctx, receiver)
}

#[test]
fn a_receiver_that_is_an_open_variable_is_unfixed() {
    in_body(|ctx| {
        let var = open(ctx, variable(ctx, "outer"));
        let any = builtin(ctx.db, ctx.view, "Any");
        let left = class(ctx, "Left");
        let range = ctx.expr_range(argument(ctx, "first", 0));
        assert!(!range.is_empty());
        let intersection = |parts| not_null(ctx, TypeKind::Intersection(parts));
        let flexible = |lower, upper| not_null(ctx, TypeKind::Flexible { lower, upper });
        for (ty, unfixed_receiver) in [
            (var, true),
            (var.or_null(ctx.db), true),
            (platform(ctx, var), true),
            (intersection(Box::new([var, any])), true),
            (intersection(Box::new([left, var])), true),
            (flexible(var, var.or_null(ctx.db)), true),
            (flexible(left, var), true),
            (
                intersection(Box::new([left, any, flexible(left, var)])),
                true,
            ),
            (left, false),
            (boxed(ctx, var), false),
            (not_null(ctx, TypeKind::Array(var)), false),
            (flexible(left, left.or_null(ctx.db)), false),
            (super::local(ctx, variable(ctx, "outer")), false),
            (Type::new_error(ctx.db), false),
        ] {
            let expected = unfixed_receiver.then_some(range);
            assert_eq!(unfixed(ctx, ty), expected, "{ty:?}");
        }
    });
}

#[test]
fn a_literal_and_a_variable_of_the_table_are_no_builder_receiver() {
    in_body(|ctx| {
        let receiver = argument(ctx, "first", 0);
        for ty in [InferTy::IntLiteral, ctx.table.fresh_var()] {
            ctx.in_progress.record_expr(receiver, ty.clone());
            assert_eq!(unfixed_explicit_receiver(ctx, receiver), None, "{ty:?}");
            semi_fix_receiver(ctx, receiver);
            assert_eq!(ctx.expr_ty(receiver), ty);
        }
    });
}

#[test]
fn a_receiver_is_fixed_once_its_variable_has_a_type_for_the_lookup() {
    in_body(|ctx| {
        let (id, left) = (variable(ctx, "outer"), class(ctx, "Left"));
        let var = open(ctx, id);
        record(ctx, id, lower(left));
        assert!(unfixed(ctx, var).is_some());
        ctx.pcla.push_input_view(vec![(id, left)]);
        assert_eq!(unfixed(ctx, var), None, "as a callback's input");
        ctx.pcla.pop_input_view();
        assert!(unfixed(ctx, var).is_some());
        ctx.pcla.complete(&[(id, left)]);
        assert_eq!(unfixed(ctx, var), None, "as a completed variable");
    });
}

#[test]
fn a_java_receiver_is_never_a_builder_variable() {
    let (db, file) = java("class A { void f() { g(h()); } }");
    let mut ctx = context(db.db(), file, 0);
    let id = variable(&ctx, "g");
    let (receiver, call) = (argument(&ctx, "g", 0), call_of(&ctx, "g"));
    let left = class(&ctx, "A");
    assert!(ctx.pcla.record(ctx.db, id, lower(left), call));
    let var = open(&ctx, id);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(var));
    assert_eq!(unfixed_explicit_receiver(&ctx, receiver), None);
    semi_fix_receiver(&mut ctx, receiver);
    assert_eq!(ctx.expr_ty(receiver), InferTy::Resolved(var));
    assert_eq!(ctx.pcla.bounds(id).count(), 1);
}

#[test]
fn an_escaping_receiver_is_reported_once_at_each_place() {
    in_body(|ctx| {
        let here = ctx.expr_range(argument(ctx, "first", 0));
        let there = ctx.expr_range(argument(ctx, "outer", 1));
        // Another diagnostic at the same place doesn't stand in for it.
        ctx.in_progress
            .diagnostics
            .push(Diagnostic::new(DiagnosticKind::KUnresolvedReference, here));
        for range in [here, here, there, here] {
            report_stub_receiver(ctx, range);
        }
        let reported: Vec<_> = ctx
            .in_progress
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.kind, diagnostic.range))
            .collect();
        assert_eq!(
            reported,
            [
                (DiagnosticKind::KUnresolvedReference, here),
                (STUB_RECEIVER, here),
                (STUB_RECEIVER, there),
            ]
        );
    });
}

/// K2 fixes the variable of a receiver to what its constraints say at the
/// point where a member is looked up.
#[test]
fn looking_up_a_member_fixes_the_variable_of_its_receiver() {
    in_body(|ctx| {
        let (id, left) = (variable(ctx, "outer"), class(ctx, "Left"));
        let receiver = argument(ctx, "first", 0);
        let var = open(ctx, id);
        for (slot, written, read) in [
            (0, var, left),
            (1, var.or_null(ctx.db), left.or_null(ctx.db)),
            (2, platform(ctx, var), platform(ctx, left)),
        ] {
            ctx.pcla.begin_trial();
            record(ctx, id, lower(left));
            ctx.in_progress
                .record_expr(receiver, InferTy::Resolved(written));
            semi_fix_receiver(ctx, receiver);
            assert_eq!(ctx.recorded_ty(receiver), InferTy::Resolved(read), "{slot}");
            assert_eq!(fixed(ctx, id), Some(left), "{slot}");
            // Every later call sees the equality.
            let bounds: Vec<_> = ctx.pcla.bounds(id).collect();
            let source = BoundSource::BuilderBody(receiver.into_raw().into_u32());
            assert_eq!(
                bounds.last(),
                Some(&vlie_inference_constraints::Bound::equal(left, source)),
                "{slot}"
            );
            assert_eq!(bounds.len(), 2, "{slot}");
            assert_eq!(unfixed_explicit_receiver(ctx, receiver), None, "{slot}");
            vlie_inference_context::pcla::finish_trial(ctx, false);
        }
    });
}

#[test]
fn fixing_a_receiver_types_the_implicit_receivers_with_its_variable() {
    in_body(|ctx| {
        let (id, left) = (variable(ctx, "outer"), class(ctx, "Left"));
        let lambda = argument(ctx, "outer", 0);
        let receiver = argument(ctx, "first", 0);
        let scope = ctx.bwsm.scopes.scope_of(receiver);
        record(ctx, id, upper(left));
        let var = open(ctx, id);
        let ty = boxed(ctx, var);
        bind_receiver(ctx, scope, LambdaReceiver { lambda, ty });
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(var));
        semi_fix_receiver(ctx, receiver);
        let implicit = ctx.lambda_receiver_scopes.get(&scope);
        assert_eq!(implicit.map(|receiver| receiver.ty), Some(boxed(ctx, left)));
    });
}

#[test]
fn a_receiver_without_a_proper_constraint_or_with_a_type_stays_as_it_is() {
    in_body(|ctx| {
        let (id, other) = (variable(ctx, "outer"), variable(ctx, "second"));
        let left = class(ctx, "Left");
        let receiver = argument(ctx, "first", 0);
        record(ctx, other, lower(left));
        for ty in [
            left,
            // A nominal receiver has its members whatever its arguments are.
            boxed(ctx, open(ctx, other)),
            open(ctx, id),
        ] {
            ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
            semi_fix_receiver(ctx, receiver);
            assert_eq!(ctx.recorded_ty(receiver), InferTy::Resolved(ty), "{ty:?}");
        }
        assert_eq!(fixed(ctx, other), None);
        assert_eq!(fixed(ctx, id), None);
        assert_eq!(ctx.pcla.bounds(id).count(), 0);
        assert_eq!(ctx.pcla.bounds(other).count(), 1);
    });
}

/// A callback looks its members up through the type its input has so far and
/// leaves the variable to the enclosing call.
#[test]
fn a_callback_input_is_not_fixed_by_a_lookup() {
    in_body(|ctx| {
        let (id, left) = (variable(ctx, "outer"), class(ctx, "Left"));
        let receiver = argument(ctx, "first", 0);
        record(ctx, id, lower(left));
        let var = open(ctx, id);
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(var));
        ctx.pcla.push_input_view(vec![(id, left)]);
        semi_fix_receiver(ctx, receiver);
        assert_eq!(ctx.recorded_ty(receiver), InferTy::Resolved(var));
        assert_eq!(fixed(ctx, id), None);
        assert_eq!(ctx.pcla.bounds(id).count(), 1);
    });
}

/// A lowered expression with no place in the source has nowhere to report.
#[test]
fn a_receiver_written_nowhere_is_not_reported() {
    let (db, file) = kotlin("fun f(a: Any) { for (x in a) { g(x) } }");
    let mut ctx = context(db.db(), file, 0);
    let receiver = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .map(|(id, _)| id)
        .find(|&id| ctx.expr_diagnostic_range(id).is_empty())
        .expect("an expression of the lowering alone");
    let var = open(&ctx, variable(&ctx, "g"));
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(var));
    assert_eq!(unfixed_explicit_receiver(&ctx, receiver), None);
}
