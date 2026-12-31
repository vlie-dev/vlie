// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The callee of a Kotlin call without a receiver (SPC-0600): the layers
//! around the call are asked from the nearest one out, and a layer none of
//! whose functions the call can invoke hides nothing further out. An implicit
//! receiver is asked for its members and then for every extension it fits,
//! wherever that is declared, before the next receiver out. The same layers
//! type the call's lambda arguments and select its callee.

use smallvec::SmallVec;
use vlie_hir::{ExprId, ScopeIdx};
use vlie_resolve::{ConventionName, ResolvedName};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

use super::call::ReceiverCall;
use super::candidate::{Candidate, Site};
use super::kotlin_call::KotlinSelection;
use super::kotlin_call::{ArityFallback, by_priority, has_low_priority};
use super::narrow_places::CalledOn;
use super::receivers::{Reached, ScopedReceiver};

/// Declarations of one name in one layer.
pub(super) type Names<'db> = SmallVec<[Reached<'db>; 1]>;

/// The declarations among `names`, however the call reaches them.
pub(super) fn declarations<'db>(names: &[Reached<'db>]) -> SmallVec<[ResolvedName<'db>; 1]> {
    names.iter().map(|name| name.name.clone()).collect()
}

/// The declarations a call without a receiver chooses among, all of one
/// layer.
pub(super) struct Callees<'db> {
    pub(super) names: Names<'db>,
    /// The implicit receiver the call passes, when `names` are extensions.
    pub(super) extended: Option<Type<'db>>,
    /// Whether the call can invoke one of `names`.
    pub(super) applicable: bool,
}

/// The [`member_call_receivers`](super::receivers::member_call_receivers) that
/// a call of the bare `name` at `expr` asks. Every local declaration
/// around the call comes before them, so there is none when one that `takes`
/// accepts has the name.
fn literal_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    takes: &dyn Fn(&Reached<'db>) -> bool,
) -> Vec<ScopedReceiver<'db>> {
    let receivers = super::receivers::member_call_receivers(ctx, expr);
    let called = |name: &Reached<'db>| is_local(name) && takes(name);
    if receivers.is_empty() || in_scope(ctx, expr, name, &called).is_empty() {
        receivers
    } else {
        Vec::new()
    }
}

/// [`literal_receivers`] for a call with `args` whose types aren't known.
pub(super) fn literal_receivers_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Vec<ScopedReceiver<'db>> {
    literal_receivers(ctx, expr, name, &|name| {
        shape_applies(ctx, expr, args, &[], false, name)
    })
}

/// Whether a body declares `name`, this one or one around its class.
fn is_local(name: &ResolvedName<'_>) -> bool {
    matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
}

fn scope_of<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> ScopeIdx<'db> {
    let scopes = &ctx.bwsm.scopes;
    scopes
        .expr_scopes
        .get(&expr)
        .copied()
        .unwrap_or(scopes.root)
}

/// The type of `call` as a call of a member of a function literal's
/// receiver ([`literal_receivers`]). `fallback` says whether a member
/// that doesn't take the arguments answers.
pub(super) fn on_literal_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    let takes = |name: &Reached<'db>| is_applicable(ctx, call, name);
    let receivers = literal_receivers(ctx, call.expr_id, call.method_name, &takes);
    if receivers.is_empty() {
        return None;
    }
    if fallback == ArityFallback::Refused {
        if let Some(result) =
            first_literal_receiver(ctx, call, &receivers, ArityFallback::OrdinaryOnly)
        {
            return Some(result);
        }
        if !has_low_priority_callee(ctx, call.expr_id, call.method_name, &receivers) {
            return None;
        }
        let ordinary =
            |name: &Reached<'db>| is_applicable(ctx, call, name) && !has_low_priority(ctx, name);
        if !in_call_scope(ctx, call, &ordinary).is_empty() {
            return None;
        }
    }
    first_literal_receiver(ctx, call, &receivers, fallback)
}

/// Whether a member that one of `receivers` has, or a declaration in scope
/// around `expr`, is called `name` and has low priority.
fn has_low_priority_callee<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receivers: &[ScopedReceiver<'db>],
) -> bool {
    let member = |class: Type<'db>| {
        let supers = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, class);
        std::iter::once(class)
            .chain(supers.iter().copied())
            .filter_map(|class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .any(|owner| {
                super::call::declared_methods_named(ctx, owner, name)
                    .into_iter()
                    .any(|member_index| {
                        let name = ResolvedName::Member {
                            owner,
                            member_index,
                        };
                        has_low_priority(ctx, &name)
                    })
            })
    };
    receivers
        .iter()
        .flat_map(|receiver| super::receivers::member_classes(ctx, receiver.ty))
        .any(member)
        || !receivers.is_empty()
            && !in_scope(ctx, expr, name, &|name| has_low_priority(ctx, name)).is_empty()
}

/// [`on_literal_receiver`] among `receivers`, the first that answers.
fn first_literal_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: &[ScopedReceiver<'db>],
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        if let Some(result) = on_receivers(ctx, call, vec![*receiver], fallback) {
            return Some(result);
        }
        if fallback != ArityFallback::Allowed {
            let names = super::extension::call_names(ctx, call, receiver.ty, fallback);
            let competing = declarations(&names);
            if let Some(result) = super::invoke::extension_property_call(
                ctx,
                call,
                Some(receiver.ty),
                &competing,
                false,
            ) {
                return Some(result);
            }
            if !names.is_empty()
                && let Some((name, result)) =
                    super::extension::type_extension_call(ctx, call, receiver.ty, true)
            {
                super::call::record_call_resolution(ctx, call.expr_id, &name);
                super::call::record_dispatch_receiver(ctx, call.expr_id, &name, None);
                return Some(result);
            }
        }
    }
    None
}

/// The type of `call` as a call of a member of the first of `receivers` that
/// has one.
pub(super) fn on_receivers<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: Vec<ScopedReceiver<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        let classes = super::receivers::member_classes(ctx, receiver.ty);
        if let Some((site, result)) =
            super::call::kotlin_call_on_classes(ctx, call, classes.iter().copied(), fallback)
        {
            return Some(super::call::finish_receiver_call(ctx, call, site, result));
        }
        for class in classes {
            if let Some(result) = super::invoke::member_property_call(
                ctx,
                call,
                class,
                CalledOn::Implicit(receiver.id),
            ) {
                return Some(result);
            }
            if fallback != ArityFallback::Allowed
                && let TypeKind::Applied { base, .. } = class.kind(ctx.db)
                && let Some(nested) =
                    crate::supertypes::nested_type_in(ctx.db, ctx.view, *base, call.method_name)
                && super::call::is_kotlin_inner_class(ctx, nested)
            {
                let outer =
                    crate::context::enclosing_type_of(ctx.db, ctx.view, nested, Some(class), None);
                let ctors = super::call::kotlin_constructors(ctx, nested, outer);
                if any_takes_arguments(ctx, call, ctors) {
                    return Some(super::call::infer_constructor_call(ctx, call, nested, None));
                }
            }
        }
    }
    None
}

/// The callees of the bare call `call`: the declarations of the nearest
/// layer with one the call can invoke, or of the nearest layer of all when
/// none has one, which the call's diagnosis then judges.
pub(super) fn callees<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Callees<'db> {
    let nearest = in_call_scope(ctx, call, &|_| true);
    let applies = |name: &Reached<'db>| is_applicable(ctx, call, name);
    let ordinary = |name: &Reached<'db>| applies(name) && !has_low_priority(ctx, name);
    let mut applicable = !nearest.is_empty();
    let mut named = if nearest.is_empty() || nearest.iter().any(ordinary) {
        nearest
    } else {
        // A value that only an extension `invoke` calls comes after every
        // function that takes the arguments.
        let extended = |name: &Reached<'db>| {
            matches!(
                super::call::called_value_type(ctx, call.expr_id, name),
                Some(InferTy::Resolved(value))
                    if super::invoke::invoked_by_extension(ctx, call, value)
            )
        };
        let mut further = by_priority(ctx, &applies, &|accepts| in_call_scope(ctx, call, accepts));
        if further.is_empty() {
            further = in_call_scope(ctx, call, &extended);
        }
        applicable = !further.is_empty();
        if applicable { further } else { nearest }
    };
    // A local extension-function value is invoked with an implicit receiver
    // before an extension function of its name. For ordinary local calls,
    // applicable functions precede the value's implicit invoke.
    let function = |name: &Reached<'db>| super::call::is_local_function_declaration(ctx, name);
    if let Some(value) = named
        .iter()
        .find(|name| {
            is_local(name)
                && !function(name)
                && applies(name)
                && matches!(
                    super::call::value_callee_type(ctx, call.expr_id, name),
                    Some(InferTy::Resolved(ty))
                        if matches!(
                            super::invoke::unwrap_callable_type(ctx.db, ty).kind(ctx.db),
                            TypeKind::Function { receiver: Some(_), .. }
                        )
                )
        })
        .cloned()
    {
        named.retain(|name| *name == value);
    } else if named.iter().any(|name| function(name) && applies(name)) {
        named.retain(|name| !is_local(name) || function(name));
    }
    let found = Callees {
        names: named,
        extended: None,
        applicable,
    };
    choose_by_priority(ctx, call.expr_id, call.method_name, found, &applies)
}

/// Of `found`, one layer's declarations, what the call `expr` of `name`
/// reads, or the extensions of a nearer implicit receiver. A declaration
/// `applies` takes with low priority is chosen only without an ordinary one.
fn choose_by_priority<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: Callees<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Callees<'db> {
    let ordinary = |name: &Reached<'db>| applies(name) && !has_low_priority(ctx, name);
    let has_ordinary = found.names.iter().any(ordinary);
    let applicable = found.applicable;
    let taken: &dyn Fn(&Reached<'db>) -> bool = if has_ordinary { &ordinary } else { applies };
    let chosen = Callees {
        applicable,
        ..choose_receiver(ctx, expr, found.names, taken)
    };
    nearer_extensions(ctx, expr, name, &chosen, &ordinary)
        .or_else(|| {
            (!has_ordinary)
                .then(|| nearer_extensions(ctx, expr, name, &chosen, applies))
                .flatten()
        })
        .unwrap_or(chosen)
}

/// The implicit receivers at `expr` that a bare name asks before it reaches
/// `found`, the declarations a lookup by name alone gives it, innermost
/// first: all those inside the one `found` is a member of. A local
/// declaration comes before every receiver.
pub(super) fn receivers_before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    found: &[ResolvedName<'db>],
) -> Vec<Type<'db>> {
    super::receivers::scoped_receivers_before(ctx, expr, found)
        .into_iter()
        .map(|receiver| receiver.ty)
        .collect()
}

/// The extensions of `name` that one of the implicit receivers asked before
/// `chosen`, or any of them when the call can't invoke `chosen`, takes and
/// `applies` accepts, those of the innermost such receiver. A function
/// literal's receiver gives its member extensions, which `chosen`, a lookup
/// by name alone, never has: in
/// `fun List<String>.f(s: Scope) = with(s) { pick() }`, `pick` is a member of
/// `Scope` that extends the list.
fn nearer_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    chosen: &Callees<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Option<Callees<'db>> {
    let receivers = match chosen.extended {
        _ if !chosen.applicable => super::receivers::implicit_receivers(ctx, expr),
        Some(extended) => super::receivers::implicit_receivers(ctx, expr)
            .into_iter()
            .take_while(|receiver| *receiver != extended)
            .collect(),
        None => receivers_before(ctx, expr, &declarations(&chosen.names)),
    };
    if receivers.is_empty() {
        return None;
    }
    let is_extension = |name: &Reached<'db>| super::call::is_extension_function(ctx, name);
    let in_file = !in_scope(ctx, expr, name, &is_extension).is_empty();
    let given = !super::receivers::member_extensions(ctx, expr, name, &|_| true).is_empty();
    if !in_file && !given {
        return None;
    }
    receivers.into_iter().find_map(|receiver| {
        let takes = |name: &Reached<'db>| {
            is_extension(name) && fits_receiver(ctx, name, receiver) && applies(name)
        };
        let mut names = Names::new();
        if given {
            names = super::receivers::member_extensions(ctx, expr, name, &takes);
        }
        if names.is_empty() && in_file {
            names = in_scope(ctx, expr, name, &takes);
        }
        (!names.is_empty()).then_some(Callees {
            names,
            extended: Some(receiver),
            applicable: true,
        })
    })
}

/// A name with no structural candidate can still denote a nominal value
/// whose invoke operator is resolved by the value-call path. An `invoke` of
/// its own that doesn't take the call is no such operator: only one that isn't
/// known is.
///
/// An incomplete member closure cannot establish applicability in the
/// Kotlin scope tower. The value remains available in the recovery search.
fn unmapped_value_can_invoke<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    super::call::called_value_type(ctx, expr, name).is_none_or(|ty| match ty {
        InferTy::Resolved(value) => super::invoke::may_have_unknown_invoke(ctx, value),
        literal => !super::call::value_not_invokable(ctx, expr, &literal),
    })
}

fn nominal_value_can_invoke<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    (matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
        || super::call::value_callee_type(ctx, expr, name).is_some())
        && !super::call::is_local_function_declaration(ctx, name)
        && unmapped_value_can_invoke(ctx, expr, name)
}

/// The ways the bare call `expr` with `args` can call the declaration
/// `declared` by the mapped shape of its arguments: the function or function
/// value it is, or the `invoke` of the class of the value it is.
fn mapped_candidates_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    declared: &Reached<'db>,
) -> Vec<Candidate<'db>> {
    let candidates: Vec<_> = candidates_for_bare(ctx, expr, declared)
        .into_iter()
        .filter_map(|c| map_candidate_for_shape(ctx, expr, args, c))
        .collect();
    if candidates.is_empty()
        && !super::flow::is_java(ctx)
        && let Some(InferTy::Resolved(value)) = super::call::called_value_type(ctx, expr, declared)
    {
        return invoke_candidates(ctx, expr, value, args);
    }
    candidates
}

/// Whether the bare call `expr` can mean `name` by the shape of `args`, and
/// where `require_known`, by the types `known_arg_tys` of those typed so far.
fn shape_applies<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    require_known: bool,
    name: &Reached<'db>,
) -> bool {
    // What ruling a value out reads of its type makes nothing recursive.
    ctx.reads_if(|| {
        if super::property::is_recursive_property(ctx, name) {
            return false;
        }
        if let Some(InferTy::Resolved(value)) = super::call::called_value_type(ctx, expr, name)
            && super::invoke::scoped_extension_so_far(ctx, expr, value, known_arg_tys)
        {
            return true;
        }
        mapped_candidates_by_shape(ctx, expr, args, name)
            .iter()
            .any(|c| {
                super::func::potentially_applicable(ctx, c, args)
                    && (!require_known
                        || super::func::candidate_fits_known_args(ctx, c, args, known_arg_tys))
            })
            && is_receiver_supplied(ctx, expr, name)
    })
}

/// Keeps the functions among the declarations of one layer where it has any: a
/// function comes before the call of a value beside it.
fn functions_first<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    mut names: Names<'db>,
) -> Names<'db> {
    let is_function = |name: &Reached<'db>| {
        super::call::is_local_function_declaration(ctx, name)
            || super::call::value_callee_type(ctx, expr, name).is_none()
    };
    if names.len() > 1 && names.iter().any(is_function) {
        names.retain(|name| is_function(name));
    }
    names
}

/// The `invoke` operators the class of `value` has that the body can access and
/// that take the shape of `args`, the arguments of the call `expr` of the value.
pub(super) fn invoke_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    value: Type<'db>,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    super::receivers::member_classes(ctx, value)
        .into_iter()
        .map(|class| {
            let mut invokes = super::func::reachable_members(
                ctx,
                expr,
                class,
                ConventionName::Invoke.as_str(),
                args,
            );
            invokes.retain(|invoke| super::func::potentially_applicable(ctx, invoke, args));
            invokes
        })
        .find(|candidates| !candidates.is_empty())
        .unwrap_or_default()
}

/// A property's call candidates at its own level and at the later level of
/// a top-level extension `invoke`.
#[derive(Default)]
pub(super) struct PropertyCandidates<'db> {
    pub(super) own: Vec<Candidate<'db>>,
    pub(super) deferred: Vec<Candidate<'db>>,
}

/// The ways the call `expr` with `args` can call the value of the property
/// `name` that the implicit receiver `receiver` has as a `class`.
pub(super) fn property_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: &ScopedReceiver<'db>,
    class: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> PropertyCandidates<'db> {
    let scope = super::resolve::FieldScope::InstanceOnly;
    if super::resolve::kotlin_property_hidden(ctx, class, name, scope) {
        return PropertyCandidates::default();
    }
    let Some((property, value)) = super::receivers::member_property(ctx, class, name, scope) else {
        return PropertyCandidates::default();
    };
    let on = CalledOn::Implicit(receiver.id);
    let value = super::invoke::unwrap_callable_type(
        ctx.db,
        super::resolve::member_callee_type(ctx, expr, on, value),
    );
    if !matches!(value.kind(ctx.db), TypeKind::Function { .. }) {
        let members = invoke_candidates(ctx, expr, value, args);
        if !members.is_empty() {
            return PropertyCandidates {
                own: members,
                ..Default::default()
            };
        }
        let extensions = super::func::extension_callback_candidates(
            ctx,
            expr,
            value,
            ConventionName::Invoke.as_str(),
            args,
            known_arg_tys,
        );
        return if super::invoke::scoped_extension_so_far(ctx, expr, value, known_arg_tys) {
            PropertyCandidates {
                own: extensions,
                ..Default::default()
            }
        } else {
            PropertyCandidates {
                deferred: extensions,
                ..Default::default()
            }
        };
    }
    let own = function_value_forms(ctx, expr, &property, value)
        .into_iter()
        .filter_map(|form| map_candidate_for_shape(ctx, expr, args, form))
        .collect();
    PropertyCandidates {
        own,
        ..Default::default()
    }
}

/// The shapes in which a bare call can invoke the value `name` of the function
/// type `ty`. An extension function type takes its receiver from the implicit
/// tower, where one fits, or as the first written argument.
fn function_value_forms<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
    ty: Type<'db>,
) -> Vec<Candidate<'db>> {
    let ty = super::invoke::unwrap_callable_type(ctx.db, ty);
    let Some(written) = Candidate::function_value(ctx, name, ty) else {
        return Vec::new();
    };
    let mut forms = Vec::new();
    if let TypeKind::Function {
        receiver: Some(formal),
        ..
    } = ty.kind(ctx.db)
        && let Some(actual) = super::receivers::implicit_receivers(ctx, expr)
            .into_iter()
            .find(|&actual| super::extension::receiver_accepts(ctx, *formal, actual))
    {
        let mut implicit = written.clone();
        implicit.params.remove(0);
        implicit.extended = Some(*formal);
        implicit.called_on = Some(actual);
        forms.push(implicit);
    }
    forms.push(written);
    forms
}

/// The candidates of the bare call `expr` to `name` with `args`, before the
/// types of its arguments are known: per the Kotlin Language
/// Specification ("Overload resolution -> Scope tower"), those of the nearest
/// layer that has one the call can invoke by the mapped shape of its arguments
/// (and that accepts already-typed plain arguments in `known_arg_tys` when any
/// layer does). A value hides nothing further out when its type has no
/// `invoke` that takes them.
pub(super) fn candidates_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Vec<Candidate<'db>>> {
    let select = |known: Option<&[Option<Type<'db>>]>,
                  judged: bool|
     -> Option<Vec<Candidate<'db>>> {
        let require_known = known.is_some();
        let known = known.unwrap_or_default();
        let fits = |name: &Reached<'db>| shape_applies(ctx, expr, args, known, require_known, name);
        // A call nothing takes is judged against a value of the name.
        let accepts = |name: &Reached<'db>| {
            (judged
                && ((matches!(name.name, ResolvedName::Local(_))
                    && !super::overload::call_has_explicit_type_args(ctx, expr))
                    || nominal_value_can_invoke(ctx, expr, name)))
                || fits(name)
        };
        let names = by_priority(ctx, &accepts, &|accepts| in_scope(ctx, expr, name, accepts));
        let applicable = names.iter().any(fits);
        let found = Callees {
            names,
            extended: None,
            applicable,
        };
        let callees = choose_by_priority(ctx, expr, name, found, &fits);
        let names = functions_first(ctx, expr, callees.names);
        let candidates: Vec<_> = names
            .iter()
            .flat_map(|name| mapped_candidates_by_shape(ctx, expr, args, name))
            .map(|candidate| Candidate {
                called_on: candidate.called_on.or(callees.extended),
                ..candidate
            })
            .collect();
        (!candidates.is_empty()
            || names
                .iter()
                .any(|name| nominal_value_can_invoke(ctx, expr, name)))
        .then_some(candidates)
    };
    let has_known = known_arg_tys.iter().any(Option::is_some);
    let search = |judged: bool| {
        let by_types = has_known
            .then(|| {
                super::unstable_smartcast::search_known(ctx, args, known_arg_tys, |known| {
                    select(Some(known), judged)
                })
            })
            .flatten();
        by_types.or_else(|| select(None, judged))
    };
    search(false).or_else(|| search(true))
}

/// The implicit receiver the bare call `expr` passes to the extension
/// `name`, the innermost one it takes. `None` when `name` is no extension
/// or no receiver fits it.
pub(super) fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    if !super::call::is_extension_function(ctx, name) {
        return None;
    }
    let supplied = |name: &Reached<'db>| fitting_receiver(ctx, expr, name).is_some();
    let name = Reached::find(ctx, expr, name, &supplied)?;
    fitting_receiver(ctx, expr, &name)
}

fn is_receiver_supplied<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> bool {
    !super::call::is_extension_function(ctx, name) || fitting_receiver(ctx, expr, name).is_some()
}

/// The innermost implicit receiver at `expr` that the extension `name` takes.
fn fitting_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Option<Type<'db>> {
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find(|receiver| fits_receiver(ctx, name, *receiver))
}

fn fits_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &Reached<'db>,
    receiver: Type<'db>,
) -> bool {
    super::call::takes_receiver(ctx, name, Some(receiver))
}

/// Keeps of one layer's declarations what the call reads: a function without
/// a receiver comes before the extensions beside it, and of those only the
/// ones the innermost implicit receiver that one takes fits stay.
fn choose_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    names: Names<'db>,
    applies: &dyn Fn(&Reached<'db>) -> bool,
) -> Callees<'db> {
    let (extensions, plain): (Names<'db>, Names<'db>) = names
        .into_iter()
        .partition(|name| super::call::is_extension_function(ctx, name));
    let receivers = if extensions.is_empty() || plain.iter().any(applies) {
        Vec::new()
    } else {
        super::receivers::implicit_receivers(ctx, expr)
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

/// The declarations of `name` in the nearest layer around `expr` with one
/// `accepts` takes, only those it takes.
fn in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> Names<'db> {
    let found = vlie_resolve::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_resolve::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scope_of(ctx, expr),
        },
        name,
        ctx.expr_position(expr),
        vlie_resolve::Namespace::Value,
        &ctx.resolution_facts(),
        &|name| Reached::find(ctx, expr, name, accepts).is_some(),
    );
    Reached::all(ctx, expr, found, accepts)
}

/// Look up functions and constructors together, using applicability before
/// moving outward to the next lexical or import scope.
fn in_call_scope<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    accepts: &dyn Fn(&Reached<'db>) -> bool,
) -> Names<'db> {
    let found = vlie_resolve::resolve_kotlin_call_in_body(
        ctx.db,
        &vlie_resolve::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scope_of(ctx, call.expr_id),
        },
        call.method_name,
        ctx.expr_position(call.expr_id),
        vlie_resolve::Namespace::Both,
        &ctx.resolution_facts(),
        &|name| Reached::find(ctx, call.expr_id, name, accepts).is_some(),
    );
    Reached::all(ctx, call.expr_id, found, accepts)
}

/// Collect the remaining visible overloads after Kotlin call selection fails.
pub(super) fn extend_navigation_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    name: &str,
    candidates: &mut Vec<ResolvedName<'db>>,
) {
    let mut seen: rustc_hash::FxHashSet<ResolvedName<'db>> = candidates.iter().cloned().collect();
    let receiver_type = receiver.map(|r| super::overload::arg_type(ctx, &ctx.expr_ty(r)));
    loop {
        ctx.db.unwind_if_revision_cancelled();
        let layer = in_scope(ctx, expr, name, &|candidate| {
            !seen.contains(&candidate.name)
                && Candidate::of(ctx, candidate, Site::ImplicitSelf).is_some()
                && match receiver_type {
                    Some(receiver) => {
                        super::call::is_extension_function(ctx, candidate)
                            && fits_receiver(ctx, candidate, receiver)
                    }
                    None => is_receiver_supplied(ctx, expr, candidate),
                }
        });
        if layer.is_empty() {
            break;
        }
        for reached in layer {
            if seen.insert(reached.name.clone()) {
                candidates.push(reached.name);
            }
        }
    }
}

/// The function or function value `name` as a candidate of the bare call.
pub(super) fn candidate<'db>(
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
    match super::call::value_callee_type(ctx, call, name)? {
        InferTy::Resolved(ty) => {
            let ty = super::invoke::unwrap_callable_type(ctx.db, ty);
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

/// The shapes a bare call can invoke at a single declaration's level. An
/// extension-function value takes its receiver either from the implicit tower
/// or as its first written argument. A declared extension function only takes
/// the first form.
pub(super) fn candidates_for_bare<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &Reached<'db>,
) -> Vec<Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = super::call::value_callee_type(ctx, expr, name) else {
        return candidate(ctx, expr, name).into_iter().collect();
    };
    let ty = super::invoke::unwrap_callable_type(ctx.db, ty);
    let extends = matches!(
        ty.kind(ctx.db),
        TypeKind::Function {
            receiver: Some(_),
            ..
        }
    );
    if !extends {
        return candidate(ctx, expr, name).into_iter().collect();
    }
    let mut forms = function_value_forms(ctx, expr, name, ty);
    if super::call::is_local_function_declaration(ctx, name) {
        forms.pop();
    }
    forms
}

/// Projects `candidate`'s parameters into the order of `args` when the
/// call's parameter names, defaults, or `vararg` shape are known, returning
/// `None` when the call's arguments cannot bind to `candidate`.
fn map_candidate_for_shape<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    mut candidate: Candidate<'db>,
) -> Option<Candidate<'db>> {
    if !super::flow::is_java(ctx) {
        if !super::kotlin_call::apply_expected_argument_mapping(ctx, &mut candidate, call, args) {
            return None;
        }
        if candidate.kotlin_mapping.is_some() {
            return Some(candidate);
        }
    }
    candidate.takes_arity(args.len()).then_some(candidate)
}

/// Whether the bare call `call` can invoke `name`.
pub(super) fn is_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    name: &Reached<'db>,
) -> bool {
    // What ruling a value out reads of its type makes nothing recursive.
    ctx.reads_if(|| {
        if super::property::is_recursive_property(ctx, name) {
            return false;
        }
        if let ResolvedName::Type(class) = name.name {
            let outer = super::call::kotlin_constructor_outer(ctx, call.expr_id, class);
            let ctors = super::call::kotlin_constructors(ctx, class, outer);
            return any_takes_arguments(ctx, call, ctors)
                || super::call::classifier_fallback_applicable(ctx, call, class);
        }
        // A declared local function's own parameter names and defaults belong to
        // its source, whereas a function value can also take a written receiver.
        if let ResolvedName::Local(binding) = &name.name
            && super::call::is_local_function_declaration(ctx, name)
            && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(binding)
            && let TypeKind::Function { receiver, .. } =
                super::invoke::unwrap_callable_type(ctx.db, *ty).kind(ctx.db)
        {
            let receiver_supplied = receiver.is_none_or(|formal| {
                super::receivers::implicit_receivers(ctx, call.expr_id)
                    .into_iter()
                    .any(|actual| super::extension::receiver_accepts(ctx, formal, actual))
            });
            return receiver_supplied
                && super::call::local_function_candidate(ctx, *binding, call).is_some();
        }
        let candidates = candidates_for_bare(ctx, call.expr_id, name);
        if candidates.is_empty() {
            return matches!(
                super::call::called_value_type(ctx, call.expr_id, name),
                Some(InferTy::Resolved(value))
                    if super::invoke::invokes_itself(ctx, call, value)
                        || super::invoke::invoked_by_scoped_extension(ctx, call, value)
            );
        }
        is_receiver_supplied(ctx, call.expr_id, name) && any_takes_arguments(ctx, call, candidates)
    })
}

fn any_takes_arguments<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidates: Vec<Candidate<'db>>,
) -> bool {
    if candidates.is_empty() {
        return false;
    }
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        super::overload::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    candidates
        .into_iter()
        .any(|c| takes_arguments_with_witnesses(ctx, call, c, &witnesses))
}

/// Whether `candidate` takes the arguments of `call`. Selection reads
/// arguments by position, so those of a call that names some or leaves some
/// out are put to the parameters they map to. Where the parameters' names
/// aren't known, their number alone decides.
pub(super) fn takes_arguments<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
) -> bool {
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        super::overload::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    takes_arguments_with_witnesses(ctx, call, candidate, &witnesses)
}

/// Like [`takes_arguments`], reusing pre-resolved explicit type arguments
/// across a candidate loop.
pub(super) fn takes_arguments_with_witnesses<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    KotlinSelection::of_candidates(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        witnesses,
    )
    .applicable_candidate()
    .is_some()
}
