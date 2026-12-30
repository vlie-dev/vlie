// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `for`-loop (`iterator`/`hasNext`/`next`) and destructuring-declaration
//! (`componentN`) convention-call resolution.
//!
//! Both conventions reuse [`super::delegate::lookup_operator`] — the same
//! receiver-scoped member-closure resolution the delegate-operator facet
//! (`getValue`/`setValue`/`provideDelegate`) already established — so an
//! ambiguous convention call reports under the same `K06015
//! ConventionCallAmbiguity` umbrella. Only the ambiguous outcome is a
//! diagnostic here: zero candidates or zero applicable-arity candidates is
//! silently left to whatever unrelated diagnostic (if any) covers a missing
//! convention, and a single applicable candidate is the ordinary resolved
//! case.
//!
//! Both conventions take zero value parameters (`iterator()`, `hasNext()`,
//! `next()`, `component1()`, `component2()`, …), so every lookup here passes
//! no arguments.

use vlie_hir::ExprId;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

use super::delegate::{OperatorLookup, lookup_operator, push_ambiguity_error};

/// `ty` as the receiver of a convention call, when it is a class type.
/// `None` for an unresolved, primitive or otherwise non-nominal type: there
/// is no receiver to look convention members up on, so the caller stays
/// silent rather than guessing, as `check_delegate_contract` does.
fn class_receiver<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> Option<Type<'db>> {
    match ty {
        InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Applied { .. }) => Some(*t),
        _ => None,
    }
}

/// Resolve one convention member (`iterator`/`hasNext`/`next`/`componentN`) by
/// `name` over `receiver`'s type, reporting `K06015` at `range` when the
/// resolution is ambiguous, and `K18005` when only a function without the
/// `operator` modifier answers. Returns the resolved return type on a unique
/// applicable candidate, with that flag, so a caller than needs to resolve a *further*
/// convention against that return type (`hasNext`/`next` against `iterator`'s
/// result) can chain it through; returns `None` on every other outcome
/// (missing, none applicable, or ambiguous), which soundly stops any further
/// chaining rather than guessing a receiver.
fn resolve_convention<'db>(
    ctx: &mut InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
    range: rowan::TextRange,
) -> Option<(InferTy<'db>, bool)> {
    match lookup_operator(ctx, at, receiver, name, &[]) {
        OperatorLookup::Found(ty, _, unmarked, _) => {
            if unmarked {
                report_missing_modifier(ctx, range, name);
            }
            Some((ty, unmarked))
        }
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, name);
            None
        }
        OperatorLookup::Missing | OperatorLookup::NoneApplicable => None,
    }
}

/// K18005: the convention `name` is answered only by a function without the
/// `operator` modifier.
fn report_missing_modifier(ctx: &mut InferenceContext<'_>, range: rowan::TextRange, name: &str) {
    if !range.is_empty() {
        super::kotlin_call::report_kotlin_overload(
            ctx,
            vlie_common::DiagnosticKind::KOperatorModifierRequired,
            range,
            name,
        );
    }
}

/// K18005 at the call `at` of a value of type `value` whose `invoke` lacks the
/// `operator` modifier.
pub(super) fn check_invoke_modifier<'db>(
    ctx: &mut InferenceContext<'db>,
    at: ExprId<'db>,
    value: Type<'db>,
    args: &[Type<'db>],
) {
    let name = vlie_resolve::ConventionName::Invoke.as_str();
    if let OperatorLookup::Found(_, _, true, _) = lookup_operator(ctx, at, value, name, args) {
        let range = ctx.expr_diagnostic_range(at);
        report_missing_modifier(ctx, range, name);
    }
}

/// `K06015`'s `for`-loop facet: `for (x in xs)` desugars to `xs.iterator()`
/// then repeated `.next()` calls guarded by `.hasNext()` (see
/// `crates/vlie-hir/src/lower/lower_kotlin/stmt.rs`'s `lower_kt_for_stmt`).
/// The synthetic `iterator()` call drives all three checks so each
/// ambiguity is reported only once, at the iterable:
/// `iterator()` over the iterable's own type, then `hasNext()` and `next()`
/// chained over `iterator()`'s resolved return type (mirroring
/// `check_delegate_contract`'s `provideDelegate` → `getValue`/`setValue`
/// chain). Each is an independent ambiguity check; an ambiguous or
/// unresolvable `iterator()` stops the chain (there is no sound iterator
/// receiver type left to check `hasNext`/`next` against).
pub(super) fn check_for_loop_convention_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    iterable: ExprId<'db>,
    iterable_ty: &InferTy<'db>,
) {
    let Some(iterable_type) = class_receiver(ctx, iterable_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(iterable);

    // kotlinc reads nothing from an `iterator` it can't call as an operator.
    let Some((iterator_ty, false)) =
        resolve_convention(ctx, iterable, iterable_type, "iterator", range)
    else {
        return;
    };
    let Some(iterator_type) = class_receiver(ctx, &iterator_ty) else {
        return;
    };

    resolve_convention(ctx, iterable, iterator_type, "hasNext", range);
    resolve_convention(ctx, iterable, iterator_type, "next", range);
}

/// `K06015`'s destructuring-declaration facet: `val (a, b) = p` desugars to
/// one `p.componentN()` call per bound name, all sharing `p` as their
/// receiver (see `lower_kt_for_stmt`/`lower_kt_property_decl_destructuring`).
/// Each position names a *different* convention function
/// (`component1`, `component2`, …), so — unlike the nullable-receiver check,
/// which only needs to report once per destructuring and gates on
/// `component1` — this resolves and checks ambiguity independently per
/// position, invoked from `infer_call_combine` at every synthetic
/// `p.componentN()` call.
pub(super) fn check_componentn_convention_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    receiver_ty: &InferTy<'db>,
    component_name: &str,
) {
    let Some(receiver_type) = class_receiver(ctx, receiver_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    resolve_convention(ctx, receiver, receiver_type, component_name, range);
}
