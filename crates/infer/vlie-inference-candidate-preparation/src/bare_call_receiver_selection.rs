// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds the receiver of an unqualified call candidate.

use crate::function_value_candidate::CandidateFunctionValueOps as _;
use smallvec::SmallVec;
use vlie_hir_queries::ExprId;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_lookup::lexical_receiver_tower::ScopedReceiver;

/// Declarations of one name in one layer.
use vlie_inference_receiver_lookup::bare_call_scope::is_local;
use vlie_inference_receiver_lookup::bare_call_scope::scope_of;

/// The declarations a call without a receiver chooses among, all of one
/// layer.
pub struct Callees<'db> {
    pub names: Names<'db>,
    /// The implicit receiver the call passes, when `names` are extensions.
    pub extended: Option<Type<'db>>,
    /// Whether the call can invoke one of `names`.
    pub applicable: bool,
}

/// Declarations of one name in one layer.
pub type Names<'db> = SmallVec<[Reached<'db>; 1]>;

/// The function or function value `name` as a candidate of the bare call.
pub fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    name: &Reached<'db>,
) -> Option<Candidate<'db>> {
    let site = if name.is_dispatched() {
        name.site(ctx)
    } else {
        Site::ImplicitSelf
    };
    if let Some(function) = Candidate::of(ctx, name, site) {
        return Some(function);
    }
    match crate::candidate_preparation::value_callee_type(ctx, call, name)? {
        InferTy::Resolved(ty) => {
            let ty =
                vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(ctx.db, ty);
            let mut candidate = Candidate::function_value(ctx, name, ty)?;
            if let TypeKind::Function {
                receiver: Some(formal),
                ..
            } = ty.kind(ctx.db)
            {
                candidate.params.remove(0);
                candidate.extended = Some(*formal);
            }
            Some(candidate)
        }
        _ => None,
    }
}

/// Keeps of one layer's declarations what the call reads: a function without
/// a receiver comes before the extensions beside it, and of those only the
/// ones the innermost implicit receiver that one takes fits stay.
pub fn choose_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    names: Names<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Callees<'db> {
    let (extensions, plain): (Names<'db>, Names<'db>) = names.into_iter().partition(|name| {
        vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name)
    });
    let receivers = if extensions.is_empty() || plain.iter().any(applies) {
        Vec::new()
    } else {
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
    };
    let taking = |needs: &dyn Fn(&Reached<'db>) -> bool| {
        receivers.iter().find_map(|&receiver| {
            let names: Names<'db> = extensions
                .iter()
                .filter(|name| fits_receiver(ctx, name, receiver))
                .cloned()
                .collect();
            names.iter().any(needs).then_some(Callees {
                names,
                extended: Some(receiver),
                applicable: true,
            })
        })
    };
    if let Some(found) = taking(applies) {
        return found;
    }
    if plain.is_empty()
        && let Some(found) = taking(&|_| true)
    {
        return found;
    }
    Callees {
        names: plain,
        extended: None,
        applicable: true,
    }
}

/// The declarations among `names`, however the call reaches them.
pub fn declarations<'db>(names: &[Reached<'db>]) -> SmallVec<[ResolvedName<'db>; 1]> {
    names.iter().map(|name| name.name.clone()).collect()
}

/// Fits receiver.
pub fn fits_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &Reached<'db>,
    receiver: Type<'db>,
) -> bool {
    vlie_inference_overload_applicability::receiver_applicability::takes_receiver(
        ctx,
        name,
        Some(receiver),
    )
}

/// The innermost implicit receiver at `expr` that the extension `name` takes.
pub fn fitting_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Option<Type<'db>> {
    vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
        .into_iter()
        .find(|receiver| fits_receiver(ctx, name, *receiver))
}

/// The implicit receiver the bare call `expr` passes to the extension
/// `name`, the innermost one it takes. `None` when `name` is no extension
/// or no receiver fits it.
pub fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    if !vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name) {
        return None;
    }
    let supplied = |name: &Reached<'db>| fitting_receiver(ctx, expr, name).is_some();
    let name = Reached::find(ctx, expr, name, &supplied)?;
    fitting_receiver(ctx, expr, &name)
}

/// Look up functions and constructors together, using applicability before
/// moving outward to the next lexical or import scope.
pub fn in_call_scope<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> Names<'db> {
    let found = vlie_name_resolution::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_name_resolution::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scope_of(ctx, call.expr_id),
        },
        call.method_name,
        ctx.expr_position(call.expr_id),
        vlie_name_resolution::Namespace::Both,
        &ctx.resolution_facts(),
        &|name| Reached::find(ctx, call.expr_id, name, accepts).is_some(),
    );
    Reached::all(ctx, call.expr_id, found, accepts)
}

/// The declarations of `name` in the nearest layer around `expr` with one
/// `accepts` takes, only those it takes.
pub fn in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> Names<'db> {
    let found = vlie_name_resolution::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_name_resolution::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scope_of(ctx, expr),
        },
        name,
        ctx.expr_position(expr),
        vlie_name_resolution::Namespace::Value,
        &ctx.resolution_facts(),
        &|name| Reached::find(ctx, expr, name, accepts).is_some(),
    );
    Reached::all(ctx, expr, found, accepts)
}

/// Is receiver supplied.
pub fn is_receiver_supplied<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> bool {
    !vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name)
        || fitting_receiver(ctx, expr, name).is_some()
}

/// The [`member_call_receivers`](vlie_inference_receiver_lookup::lexical_receiver_tower::member_call_receivers) that
/// a call of the bare `name` at `expr` asks. Every local declaration
/// around the call comes before them, so there is none when one that `takes`
/// accepts has the name.
pub fn literal_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    takes: &dyn Fn(&Reached<'db>) -> bool,
) -> Vec<ScopedReceiver<'db>> {
    let receivers =
        vlie_inference_receiver_lookup::lexical_receiver_tower::member_call_receivers(ctx, expr);
    let called = |name: &Reached<'db>| is_local(name) && takes(name);
    if receivers.is_empty() || in_scope(ctx, expr, name, &called).is_empty() {
        receivers
    } else {
        Vec::new()
    }
}
