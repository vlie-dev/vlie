// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks whether an unqualified call or classifier candidate takes the known arguments.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_candidate_mapping::kotlin_call_priority::{by_priority, has_low_priority};
use vlie_inference_context::state::Candidate;
use vlie_inference_contract_attribution_kotlin::narrow_places::CalledOn;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_lookup::lexical_receiver_tower::ScopedReceiver;

use vlie_inference_candidate_mapping::bare_candidate_mapping::candidates_for_bare;
use vlie_inference_candidate_mapping::bare_candidate_mapping::function_value_forms;
use vlie_inference_candidate_mapping::bare_candidate_mapping::functions_first;
use vlie_inference_candidate_mapping::bare_candidate_mapping::map_candidate_for_shape;
/// Declarations of one name in one layer.
use vlie_inference_candidate_preparation::bare_call_receiver_selection::Callees;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::in_call_scope;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::in_scope;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::is_receiver_supplied;
use vlie_inference_candidate_preparation::bare_call_receiver_selection::literal_receivers;
use vlie_inference_expression_disambiguation::bare_call_priority::choose_by_priority;
use vlie_inference_expression_disambiguation::bare_call_priority::invoke_candidates;
use vlie_inference_expression_disambiguation::bare_call_priority::mapped_candidates_by_shape;
use vlie_inference_expression_disambiguation::bare_call_priority::nominal_value_can_invoke;
use vlie_inference_receiver_lookup::bare_call_scope::PropertyCandidates;
use vlie_inference_receiver_lookup::bare_call_scope::is_local;
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;

/// Any takes arguments.
pub fn any_takes_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    candidates
        .into_iter()
        .any(|c| takes_arguments_with_witnesses::<Walk>(ctx, call, c, &witnesses))
}

/// The callees of the bare call `call`: the declarations of the nearest
/// layer with one the call can invoke, or of the nearest layer of all when
/// none has one, which the call's diagnosis then judges.
pub fn callees<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
) -> Callees<'db> {
    let nearest = in_call_scope(ctx, call, &|_| true);
    let applies = |name: &Reached<'db>| is_applicable::<Walk>(ctx, call, name);
    let ordinary = |name: &Reached<'db>| applies(name) && !has_low_priority(ctx, name);
    let mut applicable = !nearest.is_empty();
    let mut named = if nearest.is_empty() || nearest.iter().any(ordinary) {
        nearest
    } else {
        // A value that only an extension `invoke` calls comes after every
        // function that takes the arguments.
        let extended = |name: &Reached<'db>| {
            matches!(
                vlie_inference_flow_attribution::smart_cast_application::called_value_type::<Walk>(ctx, call.expr_id, name),
                Some(InferTy::Resolved(value))
                    if crate::function_value_dispatch::invoked_by_extension::<Walk>(ctx, call, value)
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
    let function = |name: &Reached<'db>| {
        vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name)
    };
    if let Some(value) = named
        .iter()
        .find(|name| {
            is_local(name)
                && !function(name)
                && applies(name)
                && matches!(
                    vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(ctx, call.expr_id, name),
                    Some(InferTy::Resolved(ty))
                        if matches!(
                            vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(ctx.db, ty).kind(ctx.db),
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

/// The candidates of the bare call `expr` to `name` with `args`, before the
/// types of its arguments are known: per the Kotlin Language
/// Specification ("Overload resolution -> Scope tower"), those of the nearest
/// layer that has one the call can invoke by the mapped shape of its arguments
/// (and that accepts already-typed plain arguments in `known_arg_tys` when any
/// layer does). A value hides nothing further out when its type has no
/// `invoke` that takes them.
pub(crate) fn candidates_by_shape<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        let fits = |name: &Reached<'db>| {
            shape_applies::<Walk>(ctx, expr, args, known, require_known, name)
        };
        // A call nothing takes is judged against a value of the name.
        let accepts = |name: &Reached<'db>| {
            (judged
                    && ((matches!(name.name, ResolvedName::Local(_))
                        && !vlie_inference_type_attribution::application_diagnostics::call_has_explicit_type_args(ctx, expr))
                        || nominal_value_can_invoke::<Walk>(ctx, expr, name)))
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
            .flat_map(|name| mapped_candidates_by_shape::<Walk>(ctx, expr, args, name))
            .map(|candidate| Candidate {
                called_on: candidate.called_on.or(callees.extended),
                ..candidate
            })
            .collect();
        (!candidates.is_empty()
            || names
                .iter()
                .any(|name| nominal_value_can_invoke::<Walk>(ctx, expr, name)))
        .then_some(candidates)
    };
    let has_known = known_arg_tys.iter().any(Option::is_some);
    let search = |judged: bool| {
        let by_types = has_known
            .then(|| {
                vlie_inference_call_selection::unstable_smartcast::search_known(
                    ctx,
                    args,
                    known_arg_tys,
                    |known| select(Some(known), judged),
                )
            })
            .flatten();
        by_types.or_else(|| select(None, judged))
    };
    search(false).or_else(|| search(true))
}

/// The nearest sole mapped declaration for contextual recovery after the
/// applicable callable searches have been exhausted.
pub(crate) fn candidates_for_shape_recovery<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Option<Vec<Candidate<'db>>> {
    let names = functions_first(ctx, expr, in_scope(ctx, expr, name, &|_| true));
    let candidates: Vec<_> = names
        .iter()
        .flat_map(|declared| mapped_candidates_by_shape::<Walk>(ctx, expr, args, declared))
        .collect();
    (candidates.len() == 1).then_some(candidates)
}

/// Whether the bare call `call` can invoke `name`.
pub fn is_applicable<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    name: &Reached<'db>,
) -> bool {
    // What ruling a value out reads of its type makes nothing recursive.
    ctx.reads_if(|| {
        if vlie_inference_member_attribution::property_cycles::is_recursive_property(ctx, name) {
            return false;
        }
        if let ResolvedName::Type(class) = name.name {
            let outer =
                vlie_inference_receiver_constraints::receiver_call_constraints::kotlin_constructor_outer(ctx, call.expr_id, class);
            let ctors = vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructors(ctx, class, outer);
            return any_takes_arguments::<Walk>(ctx, call, ctors)
                || crate::call_result_completion::classifier_fallback_applicable::<Walk>(ctx, call, class);
        }
        // A declared local function's own parameter names and defaults belong to
        // its source, whereas a function value can also take a written receiver.
        if let ResolvedName::Local(binding) = &name.name
            && vlie_inference_receiver_lookup::call_site::is_local_function_declaration(ctx, name)
            && let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(binding)
            && let TypeKind::Function { receiver, .. } =
                vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(ctx.db, *ty).kind(ctx.db)
        {
            let receiver_supplied = receiver.is_none_or(|formal| {
                vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, call.expr_id)
                    .into_iter()
                    .any(|actual| {
                        vlie_inference_receiver_constraints::extension_receiver_match::receiver_accepts(ctx, formal, actual)
                    })
            });
            return receiver_supplied
                && crate::call_result_completion::local_function_candidate::<Walk>(ctx, *binding, call).is_some();
        }
        let value = vlie_inference_flow_attribution::smart_cast_application::called_value_type::<Walk>(
            ctx, call.expr_id, name,
        );
        // A nullable value cannot supply the receiver of its own `invoke`.
        // It leaves farther declarations eligible, while a scoped extension
        // that accepts a nullable receiver may still invoke it here.
        if let Some(InferTy::Resolved(value)) = &value
            && unwrap_callable_type(ctx.db, *value).nullability(ctx.db) == Nullability::Nullable
        {
            return crate::function_value_dispatch::invoked_by_scoped_extension::<Walk>(ctx, call, *value);
        }
        let candidates = candidates_for_bare(ctx, call.expr_id, name);
        if candidates.is_empty() {
            return matches!(
                value,
                Some(InferTy::Resolved(value))
                    if crate::function_value_dispatch::invokes_itself::<Walk>(ctx, call, value)
                        || crate::function_value_dispatch::invoked_by_scoped_extension::<Walk>(ctx, call, value)
            );
        }
        is_receiver_supplied(ctx, call.expr_id, name)
            && any_takes_arguments::<Walk>(ctx, call, candidates)
    })
}

/// [`literal_receivers`] for a call with `args` whose types aren't known.
pub(crate) fn literal_receivers_by_shape<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    args: &[ExprId<'db>],
) -> Vec<ScopedReceiver<'db>> {
    literal_receivers(ctx, expr, name, &|name| {
        shape_applies::<Walk>(ctx, expr, args, &[], false, name)
    })
}

/// The ways the call `expr` with `args` can call the value of the property
/// `name` that the implicit receiver `receiver` has as a `class`.
pub(crate) fn property_candidates<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver: &ScopedReceiver<'db>,
    class: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> PropertyCandidates<'db> {
    let scope = vlie_declaration_types::FieldScope::InstanceOnly;
    if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_property_hidden(
        ctx, class, name, scope,
    ) {
        return PropertyCandidates::default();
    }
    let Some((property, value)) =
        vlie_inference_candidate_mapping::extension_member_lookup::member_property(
            ctx, class, name, scope,
        )
    else {
        return PropertyCandidates::default();
    };
    let on = CalledOn::Implicit(receiver.id);
    let value = vlie_inference_receiver_lookup::callable_type::unwrap_callable_type(
        ctx.db,
        vlie_inference_flow_attribution::smart_cast_application::member_callee_type::<Walk>(
            ctx, expr, on, value,
        ),
    );
    if !matches!(value.kind(ctx.db), TypeKind::Function { .. }) {
        let members = invoke_candidates(ctx, expr, value, args);
        if !members.is_empty() {
            return PropertyCandidates {
                own: members,
                ..Default::default()
            };
        }
        let extensions = vlie_inference_expression_disambiguation::callback_candidate_filtering::extension_callback_candidates(
            ctx,
            expr,
            value,
            ConventionName::Invoke.as_str(),
            args,
            known_arg_tys,
        );
        return if crate::function_value_dispatch::scoped_extension_so_far::<Walk>(
            ctx,
            expr,
            value,
            known_arg_tys,
        ) {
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

/// Whether the bare call `expr` can mean `name` by the shape of `args`, and
/// where `require_known`, by the types `known_arg_tys` of those typed so far.
fn shape_applies<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    require_known: bool,
    name: &Reached<'db>,
) -> bool {
    // What ruling a value out reads of its type makes nothing recursive.
    ctx.reads_if(|| {
        if vlie_inference_member_attribution::property_cycles::is_recursive_property(ctx, name) {
            return false;
        }
        if let Some(InferTy::Resolved(value)) =
            vlie_inference_flow_attribution::smart_cast_application::called_value_type::<Walk>(ctx, expr, name)
        {
            if crate::function_value_dispatch::scoped_extension_so_far::<Walk>(ctx, expr, value, known_arg_tys) {
                return true;
            }
            if unwrap_callable_type(ctx.db, value).nullability(ctx.db) == Nullability::Nullable {
                return false;
            }
        }
        mapped_candidates_by_shape::<Walk>(ctx, expr, args, name)
            .iter()
            .any(|c| {
                vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable(ctx, c, args)
                    && (!require_known
                        || vlie_inference_expression_disambiguation::callback_candidate_filtering::candidate_fits_known_args(
                            ctx,
                            c,
                            args,
                            known_arg_tys,
                        ))
            })
            && is_receiver_supplied(ctx, expr, name)
    })
}

/// Whether `candidate` takes the arguments of `call`. Selection reads
/// arguments by position, so those of a call that names some or leaves some
/// out are put to the parameters they map to. Where the parameters' names
/// aren't known, their number alone decides.
pub fn takes_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
) -> bool {
    let witnesses = if call.type_args.is_empty() {
        Vec::new()
    } else {
        vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
            ctx,
            call.type_args,
            ctx.expr_position(call.expr_id),
        )
    };
    takes_arguments_with_witnesses::<Walk>(ctx, call, candidate, &witnesses)
}

/// Like [`takes_arguments`], reusing pre-resolved explicit type arguments
/// across a candidate loop.
pub(crate) fn takes_arguments_with_witnesses<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    candidate: Candidate<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    KotlinSelection::of_candidates::<Walk>(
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
