// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The callee of a Kotlin call without a receiver (SPC-0600): the layers
//! around the call are asked from the nearest one out, and a layer none of
//! whose functions the call can invoke hides nothing further out. An implicit
//! receiver is asked for its members and then for every extension it fits,
//! wherever that is declared, before the next receiver out. The same layers
//! type the call's lambda arguments and select its callee.

use smallvec::SmallVec;
use vlie_hir::{Expr, ExprId, ScopeIdx};
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

use super::call::{ReceiverCall, SelectionLookup};
use super::candidate::{Candidate, Site};
use super::kotlin_call::{ArityFallback, type_receiver_call};
use super::overload::CallSelection;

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
        candidate(ctx, expr, name).is_some_and(|c| takes_count(ctx, expr, &c, args.len()))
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
    on_receivers(ctx, call, receivers, fallback)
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
    let nearest = in_scope(ctx, call.expr_id, call.method_name, &|_| true);
    let applies = |name: &ResolvedName<'db>| is_applicable(ctx, call, name);
    let mut applicable = nearest.iter().any(applies);
    let named = if nearest.is_empty() || applicable {
        nearest
    } else {
        let further = in_scope(ctx, call.expr_id, call.method_name, &applies);
        applicable = !further.is_empty();
        if applicable { further } else { nearest }
    };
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
    let fits = |name: &ResolvedName<'db>| {
        candidate(ctx, expr, name).is_some_and(|c| {
            takes_count(ctx, expr, &c, args.len())
                && super::func::potentially_applicable(ctx, &c, args)
        }) && is_receiver_supplied(ctx, expr, name)
    };
    let names = in_scope(ctx, expr, name, &|name| {
        matches!(name, ResolvedName::Local(_)) || fits(name)
    });
    let chosen = choose_receiver(ctx, expr, names, &fits);
    nearer_extensions(ctx, expr, name, &chosen, &fits)
        .unwrap_or(chosen)
        .names
        .iter()
        .filter_map(|name| candidate(ctx, expr, name))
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
    vlie_resolve::resolve_extension_in_body(
        ctx.db,
        &vlie_resolve::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: scope_of(ctx, expr),
        },
        name,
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
fn candidate<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Candidate<'db>> {
    if let Some(function) = Candidate::of(ctx, name, Site::ImplicitSelf) {
        return Some(function);
    }
    match super::call::value_callee_type(ctx, call, name)? {
        InferTy::Resolved(ty) => Candidate::function_value(ctx, name, ty),
        _ => None,
    }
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
            && super::overload::required_parameters(ctx, &candidate.name)
                .is_some_and(|required| required <= count))
}

/// [`super::overload::kt_argument_mapping`] of the `count` arguments of `call`.
fn argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &Candidate<'db>,
    count: usize,
) -> Option<Option<Vec<Option<usize>>>> {
    let arg_names = super::call::call_arg_names(ctx, call);
    super::overload::kt_argument_mapping(ctx, call, &candidate.name, &arg_names, count)
}

/// Whether the bare call `call` can invoke `name`.
fn is_applicable<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    name: &ResolvedName<'db>,
) -> bool {
    let Some(candidate) = candidate(ctx, call.expr_id, name) else {
        return super::call::value_callee_type(ctx, call.expr_id, name)
            .is_none_or(|ty| !super::call::value_not_invokable(ctx, call.expr_id, &ty));
    };
    // A local function's type doesn't tell its parameters' names or which of
    // them have default values.
    if let ResolvedName::Local(binding) = name
        && ctx.bwsm.source_map.is_kotlin_local_function(*binding)
        && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(binding)
        && let TypeKind::Function {
            receiver: None,
            params,
            ..
        } = ty.kind(ctx.db)
    {
        return super::call::local_accepts(ctx, *binding, params, call.expr_id, call.arg_tys);
    }
    is_receiver_supplied(ctx, call.expr_id, name) && takes_arguments(ctx, call, candidate)
}

/// Whether `candidate` takes the arguments of `call`. Selection reads
/// arguments by position, so those of a call that names some or leaves some
/// out are put to the parameters they map to. Where the parameters' names
/// aren't known, their number alone decides.
pub(super) fn takes_arguments<'db>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    mut candidate: Candidate<'db>,
) -> bool {
    super::kotlin_call::apply_argument_mapping(ctx, &mut candidate, call.expr_id, call.args);
    if !takes_count(ctx, call.expr_id, &candidate, call.args.len()) {
        return false;
    }
    let names_arguments = matches!(&ctx.bwsm.body.exprs[call.expr_id],
        Expr::Call { arg_names, .. } if arg_names.iter().any(Option::is_some));
    if candidate.kotlin_mapping.is_none()
        && (names_arguments || !candidate.takes_arity(call.args.len()))
    {
        let Some(Some(mapping)) = argument_mapping(ctx, call.expr_id, &candidate, call.args.len())
        else {
            return true;
        };
        // An argument of a `vararg` parameter maps to none and fits as is.
        candidate.params = mapping
            .into_iter()
            .map(|param| {
                param
                    .and_then(|index| candidate.params.get(index).copied())
                    .unwrap_or_else(|| Type::new_error(ctx.db))
            })
            .collect();
        candidate.varargs = false;
    } else if candidate.varargs
        && let Some(element) = candidate.params.pop()
    {
        // The parameter's type is that of each argument it takes.
        candidate.params.resize(call.args.len(), element);
        candidate.varargs = false;
    }
    let witnesses = super::overload::explicit_type_arg_types(
        ctx,
        call.type_args,
        ctx.expr_position(call.expr_id),
    );
    CallSelection::of_candidates(ctx, vec![candidate], call.arg_tys, call.args, &witnesses)
        .applicable_candidate()
        .is_some()
}
