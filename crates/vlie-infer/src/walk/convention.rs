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
//! `next()`, `component1()`, `component2()`, …), so every lookup here uses
//! `required_arity = 0`.

use vlie_hir::ExprId;
use vlie_types::{InferTy, TypeKind};

use crate::context::InferenceContext;

use super::delegate::{OperatorLookup, lookup_operator, push_ambiguity_error};

/// The `TypeId` of `ty`'s `Applied` base, when it resolves to one — the
/// concrete class/interface a member lookup can be run against. `None` for an
/// unresolved, primitive, or otherwise non-nominal type: there is no sound
/// receiver to look convention members up on, so the caller stays silent
/// rather than guessing (mirrors `check_delegate_contract`'s own
/// `InferTy::Resolved`/`TypeKind::Applied` gate).
fn applied_type_id<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let InferTy::Resolved(t) = ty else {
        return None;
    };
    match t.kind(ctx.db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

/// Resolve one convention member (`iterator`/`hasNext`/`next`/`componentN`) by
/// `name` over `receiver`'s type, reporting `K06015` at `range` when the
/// resolution is ambiguous. Returns the resolved return type on a unique
/// applicable candidate, so a caller than needs to resolve a *further*
/// convention against that return type (`hasNext`/`next` against `iterator`'s
/// result) can chain it through; returns `None` on every other outcome
/// (missing, none applicable, or ambiguous), which soundly stops any further
/// chaining rather than guessing a receiver.
fn resolve_convention<'db>(
    ctx: &mut InferenceContext<'db>,
    scope: vlie_hir::ScopeIdx<'db>,
    receiver: vlie_salsa::TypeId<'db>,
    name: &str,
    range: rowan::TextRange,
) -> Option<InferTy<'db>> {
    match lookup_operator(ctx, scope, receiver, name, 0) {
        OperatorLookup::Found(ty) => Some(ty),
        OperatorLookup::Ambiguous => {
            push_ambiguity_error(ctx, range, name);
            None
        }
        OperatorLookup::Missing | OperatorLookup::NoneApplicable => None,
    }
}

/// The scope to resolve a convention call in, read from the receiver
/// expression's own recorded scope (falling back to the body's root) — the
/// same lookup `check_delegate_contract` uses for the delegate expression.
fn expr_scope<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> vlie_hir::ScopeIdx<'db> {
    ctx.bwsm
        .scopes
        .expr_scopes
        .get(&expr)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root)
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
    let Some(iterable_tid) = applied_type_id(ctx, iterable_ty) else {
        return;
    };
    let scope = expr_scope(ctx, iterable);
    let range = ctx.expr_diagnostic_range(iterable);

    let Some(iterator_ty) = resolve_convention(ctx, scope, iterable_tid, "iterator", range) else {
        return;
    };
    let Some(iterator_tid) = applied_type_id(ctx, &iterator_ty) else {
        return;
    };

    resolve_convention(ctx, scope, iterator_tid, "hasNext", range);
    resolve_convention(ctx, scope, iterator_tid, "next", range);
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
    let Some(receiver_tid) = applied_type_id(ctx, receiver_ty) else {
        return;
    };
    let scope = expr_scope(ctx, receiver);
    let range = ctx.expr_diagnostic_range(receiver);
    resolve_convention(ctx, scope, receiver_tid, component_name, range);
}
