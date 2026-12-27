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
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

use super::call::{ReceiverCall, SelectionLookup};
use super::candidate::{Candidate, Site};
use super::kotlin_call::KotlinSelection;
use super::kotlin_call::{ArityFallback, type_receiver_call};

/// Declarations of one name in one layer.
pub(super) type Names<'db> = SmallVec<[ResolvedName<'db>; 1]>;

/// The declarations a call without a receiver chooses among, all of one
/// layer.
pub(super) struct Callees<'db> {
    pub(super) names: Names<'db>,
    /// The implicit receiver the call passes, when `names` are extensions.
    pub(super) extended: Option<Type<'db>>,
    /// Whether the call can invoke one of `names`.
    pub(super) applicable: bool,
}

/// The receivers of the function literals around `expr`, innermost first,
/// that a call of the bare `name` asks for a member. Every local declaration
/// around the call comes before them, so there is none when one that `takes`
/// accepts has the name.
fn literal_receivers<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    takes: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Vec<Type<'db>> {
    let receivers = super::receivers::lambda_receivers(ctx, expr);
    let called = |name: &ResolvedName<'db>| {
        matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. }) && takes(name)
    };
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
) -> Vec<Type<'db>> {
    literal_receivers(ctx, expr, name, &|name| {
        candidates_for_bare(ctx, expr, name)
            .into_iter()
            .any(|c| map_candidate_for_shape(ctx, expr, args, c).is_some())
    })
}

fn scope_of<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> ScopeIdx<'db> {
    let scopes = ctx.scopes();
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
    let takes = |name: &ResolvedName<'db>| is_applicable(ctx, call, name);
    let receivers = literal_receivers(ctx, call.expr_id, call.method_name, &takes);
    for receiver in receivers {
        if let Some(result) = on_receivers(ctx, call, vec![receiver], fallback) {
            return Some(result);
        }
        if fallback == ArityFallback::Refused
            && let Some((name, result)) =
                super::extension::type_extension_call(ctx, call, receiver, true)
        {
            super::call::record_call_resolution(ctx, call.expr_id, &name);
            return Some(result);
        }
    }
    None
}

/// The type of `call` as a call of a member of the first of `receivers` that
/// has one.
pub(super) fn on_receivers<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    receivers: Vec<Type<'db>>,
    fallback: ArityFallback,
) -> Option<InferTy<'db>> {
    for receiver in receivers {
        for class in super::receivers::member_classes(ctx, receiver) {
            let Some(lookup) = SelectionLookup::at_site(ctx, call, class) else {
                continue;
            };
            if let Some(result) = type_receiver_call(ctx, &lookup, fallback) {
                return Some(super::call::finish_receiver_call(ctx, call, class, result));
            }
            if let Some(result) = super::invoke::member_property_call(ctx, call, class) {
                return Some(result);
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
    let applies = |name: &ResolvedName<'db>| is_applicable(ctx, call, name);
    let mut applicable = nearest.iter().any(applies);
    let mut named = if nearest.is_empty() || applicable {
        nearest
    } else {
        let further = in_call_scope(ctx, call, &applies);
        applicable = !further.is_empty();
        if applicable { further } else { nearest }
    };
    // A local extension-function value is invoked with an implicit receiver
    // before an extension function of its name. For ordinary local calls,
    // applicable functions precede the value's implicit invoke.
    let local = |name: &ResolvedName<'db>| {
        matches!(name, ResolvedName::Local(_) | ResolvedName::Captured { .. })
    };
    let function = |name: &ResolvedName<'db>| super::call::is_local_function_declaration(ctx, name);
    if let Some(value) = named.iter().find(|name| {
        local(name) && !function(name) && applies(name)
            && matches!(super::call::value_callee_type(ctx, call.expr_id, name), Some(InferTy::Resolved(ty)) if matches!(ty.kind(ctx.db), TypeKind::Function { receiver: Some(_), .. }))
    }).cloned() {
        named.retain(|name| *name == value);
    } else if named.iter().any(|name| function(name) && applies(name)) {
        named.retain(|name| !local(name) || function(name));
    }
    let chosen = Callees {
        applicable,
        ..choose_receiver(ctx, call.expr_id, named, &applies)
    };
    nearer_extensions(ctx, call.expr_id, call.method_name, &chosen, &applies).unwrap_or(chosen)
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
    let declaring = match found.first() {
        Some(ResolvedName::Local(_) | ResolvedName::Captured { .. }) => return Vec::new(),
        Some(
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            },
        ) => Some(*owner),
        _ => None,
    };
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .take_while(|receiver| {
            declaring.is_none_or(|owner| {
                super::receivers::class_with_members_of(ctx, *receiver, owner).is_none()
            })
        })
        .collect()
}

/// The extensions of `name` that one of the implicit receivers asked before
/// `chosen` takes and `applies` accepts, those of the innermost such
/// receiver.
fn nearer_extensions<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    chosen: &Callees<'db>,
    applies: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Option<Callees<'db>> {
    let receivers = match chosen.extended {
        Some(extended) => super::receivers::implicit_receivers(ctx, expr)
            .into_iter()
            .take_while(|receiver| *receiver != extended)
            .collect(),
        None if chosen.names.is_empty() => Vec::new(),
        None => receivers_before(ctx, expr, &chosen.names),
    };
    let is_extension = |name: &ResolvedName<'db>| super::call::is_extension_function(ctx, name);
    if receivers.is_empty() || in_scope(ctx, expr, name, &is_extension).is_empty() {
        return None;
    }
    receivers.into_iter().find_map(|receiver| {
        let names = in_scope(ctx, expr, name, &|name| {
            is_extension(name) && fits_receiver(ctx, name, receiver) && applies(name)
        });
        (!names.is_empty()).then_some(Callees {
            names,
            extended: Some(receiver),
            applicable: true,
        })
    })
}

/// The candidates of the bare call `expr` to `name` with `args`, before the
/// types of its lambda arguments are known: those of the nearest layer that
/// has one the call can invoke by the number and shape of its arguments.
pub(super) fn candidates_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    let mapped = |name: &ResolvedName<'db>| {
        candidates_for_bare(ctx, expr, name)
            .into_iter()
            .filter_map(|c| map_candidate_for_shape(ctx, expr, args, c))
    };
    let fits = |name: &ResolvedName<'db>| {
        mapped(name).any(|c| super::func::potentially_applicable(ctx, &c, args))
            && is_receiver_supplied(ctx, expr, name)
    };
    let names = in_scope(ctx, expr, name, &|name| {
        matches!(name, ResolvedName::Local(_)) || fits(name)
    });
    let chosen = choose_receiver(ctx, expr, names, &fits);
    nearer_extensions(ctx, expr, name, &chosen, &fits)
        .unwrap_or(chosen)
        .names
        .iter()
        .flat_map(mapped)
        .collect()
}

/// The implicit receiver the bare call `expr` passes to the extension
/// `name`, the innermost one it takes. `None` when `name` is no extension
/// or no receiver fits it.
pub(super) fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    super::call::is_extension_function(ctx, name)
        .then(|| {
            super::receivers::implicit_receivers(ctx, expr)
                .into_iter()
                .find(|receiver| fits_receiver(ctx, name, *receiver))
        })
        .flatten()
}

fn is_receiver_supplied<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    !super::call::is_extension_function(ctx, name)
        || implicit_receiver_of(ctx, expr, name).is_some()
}

fn fits_receiver<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
    receiver: Type<'db>,
) -> bool {
    let mut classes = super::receivers::member_classes(ctx, receiver);
    if classes.is_empty() {
        classes.push(crate::supertypes::object_type(ctx.db, ctx.view));
    }
    classes
        .into_iter()
        .any(|class| super::call::takes_receiver(ctx, name, Some(class)))
}

/// Keeps of one layer's declarations what the call reads: a function without
/// a receiver comes before the extensions beside it, and of those only the
/// ones the innermost implicit receiver that one takes fits stay.
fn choose_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    names: Names<'db>,
    applies: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Callees<'db> {
    let (extensions, plain): (Names<'db>, Names<'db>) = names
        .into_iter()
        .partition(|name| super::call::is_extension_function(ctx, name));
    let receivers = if extensions.is_empty() || plain.iter().any(applies) {
        Vec::new()
    } else {
        super::receivers::implicit_receivers(ctx, expr)
    };
    let taking = |needs: &dyn Fn(&ResolvedName<'db>) -> bool| {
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
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Names<'db> {
    vlie_resolve::resolve_kotlin_call_in_body(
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
        &crate::InferredSupertypes,
        accepts,
    )
}

/// Look up functions and constructors together, using applicability before
/// moving outward to the next lexical or import scope.
fn in_call_scope<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Names<'db> {
    vlie_resolve::resolve_kotlin_call_in_body(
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
        &crate::InferredSupertypes,
        accepts,
    )
}

/// Collect the remaining visible overloads after Kotlin call selection fails.
pub(super) fn extend_navigation_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    name: &str,
    candidates: &mut Vec<ResolvedName<'db>>,
) {
    let receiver_type = receiver.map(|r| super::overload::arg_type(ctx, &ctx.expr_ty(r)));
    loop {
        ctx.db.unwind_if_revision_cancelled();
        let layer = in_scope(ctx, expr, name, &|candidate| {
            !candidates.contains(candidate)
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
        candidates.extend(layer);
    }
}

/// The function or function value `name` as a candidate of the bare call.
pub(super) fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Candidate<'db>> {
    if let Some(function) = Candidate::of(ctx, name, Site::ImplicitSelf) {
        return Some(function);
    }
    match super::call::value_callee_type(ctx, call, name)? {
        InferTy::Resolved(ty) => {
            let mut candidate = Candidate::function_value(ctx, name, ty)?;
            if matches!(
                ty.kind(ctx.db),
                TypeKind::Function {
                    receiver: Some(_),
                    ..
                }
            ) {
                candidate.params.remove(0);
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
    name: &ResolvedName<'db>,
) -> Vec<Candidate<'db>> {
    let Some(InferTy::Resolved(ty)) = super::call::value_callee_type(ctx, expr, name) else {
        return candidate(ctx, expr, name).into_iter().collect();
    };
    let TypeKind::Function {
        receiver: Some(formal),
        ..
    } = ty.kind(ctx.db)
    else {
        return candidate(ctx, expr, name).into_iter().collect();
    };
    let mut candidates = Vec::new();
    if super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .any(|actual| super::extension::receiver_accepts(ctx, *formal, actual))
    {
        candidates.extend(candidate(ctx, expr, name));
    }
    if !super::call::is_local_function_declaration(ctx, name) {
        candidates.extend(Candidate::function_value(ctx, name, ty));
    }
    candidates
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
        if !super::kotlin_call::apply_argument_mapping(ctx, &mut candidate, call, args) {
            return None;
        }
        if candidate.kotlin_mapping.is_some() {
            return Some(candidate);
        }
    }
    takes_count(ctx, call, &candidate, args.len()).then_some(candidate)
}

/// Whether the call `call` can give `candidate` its `count` arguments, fewer
/// than it has parameters where some of those have default values. Where the
/// names and defaults of its parameters are known, each argument must map to
/// one of them.
fn takes_count<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &Candidate<'db>,
    count: usize,
) -> bool {
    if let Some(mapping) = argument_mapping(ctx, call, candidate, count) {
        return mapping.is_some();
    }
    candidate.takes_arity(count)
        || (count < candidate.params.len()
            && super::kotlin_call::required_parameters(ctx, &candidate.name)
                .is_some_and(|required| required <= count))
}

/// [`super::kotlin_call::kt_argument_mapping`] of the `count` arguments of `call`.
fn argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &Candidate<'db>,
    count: usize,
) -> Option<Option<Vec<Option<usize>>>> {
    let arg_names = super::call::call_arg_names(ctx, call);
    super::kotlin_call::kt_argument_mapping(ctx, call, &candidate.name, &arg_names, count)
}

/// Whether the bare call `call` can invoke `name`.
fn is_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    name: &ResolvedName<'db>,
) -> bool {
    if let ResolvedName::Type(class) = *name {
        return super::call::kotlin_constructors(ctx, class)
            .into_iter()
            .any(|candidate| takes_arguments(ctx, call, candidate));
    }
    // A declared local function's own parameter names and defaults belong to
    // its source, whereas a function value can also take a written receiver.
    if let ResolvedName::Local(binding) = name
        && super::call::is_local_function_declaration(ctx, name)
        && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(binding)
        && let TypeKind::Function {
            receiver, params, ..
        } = ty.kind(ctx.db)
    {
        let receiver_supplied = receiver.is_none_or(|formal| {
            super::receivers::implicit_receivers(ctx, call.expr_id)
                .into_iter()
                .any(|actual| super::extension::receiver_accepts(ctx, formal, actual))
        });
        return receiver_supplied
            && super::call::local_accepts(ctx, *binding, params, call.expr_id, call.arg_tys);
    }
    let candidates = candidates_for_bare(ctx, call.expr_id, name);
    if candidates.is_empty() {
        return super::call::value_callee_type(ctx, call.expr_id, name)
            .is_none_or(|ty| !matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Function { .. }))
                && !super::call::value_not_invokable(ctx, call.expr_id, &ty));
    }
    is_receiver_supplied(ctx, call.expr_id, name)
        && candidates
            .into_iter()
            .any(|c| takes_arguments(ctx, call, c))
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
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    KotlinSelection::of_candidates(
        ctx,
        vec![candidate],
        call.expr_id,
        call.arg_tys,
        call.args,
        &witnesses,
    )
    .applicable_candidate()
    .is_some()
}
