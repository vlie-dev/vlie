// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes invocation and lambda bodies using candidate targets and expected arguments.

use crate::kotlin_call_postponed::KotlinCandidatePostponedOps as _;
use rustc_hash::FxHashSet;
use vlie_hir_queries::{Expr, ExprId, ReturnScope};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::BoundKind;
use vlie_inference_context::context::{CallbackInputs, Expected, InferenceContext, LambdaFrame};

use vlie_inference_context::state::Candidate;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_expression_disambiguation::patterns::infer_pat;

use vlie_inference_callback_attribution::method_reference_attribution::callback_at;
use vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable;
use vlie_inference_callback_attribution::method_reference_attribution::projected_disagreements;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::explicit_witnesses;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::map_kotlin_candidate;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::receiver_member_candidates;
/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_context::state::CallCandidates;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::bind_lambda_context_params;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::candidate_fits_known_args;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::classifier_call_candidates;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::extension_callback_candidates;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::filter_signature_candidates;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::members_by_access;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::narrow_by_known_args;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::partial_instantiation;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::receiver_call_candidates;
use vlie_inference_expression_disambiguation::callback_candidate_filtering::shape_priority;
use vlie_inference_flow_attribution::smart_cast_invalidation::begin_lambda_body;
use vlie_inference_functional::reference_targets::lambda_block_return_value_type;
use vlie_inference_functional::reference_targets::refine_sam_return_type_arg;
use vlie_inference_functional::reference_targets::type_is_unsolved;
use vlie_inference_overload_applicability::functional_descriptors::function_type;
use vlie_inference_receiver_lookup::callback_signatures::Callback;
use vlie_inference_receiver_lookup::callback_signatures::CallbackInputView;
use vlie_inference_receiver_lookup::callback_signatures::Priority;
use vlie_inference_receiver_lookup::callback_signatures::align_expected_to_args;
use vlie_inference_receiver_lookup::callback_signatures::anonymous_context_params;
use vlie_inference_receiver_lookup::callback_signatures::callback_input_shape;
use vlie_inference_receiver_lookup::callback_signatures::coerces_to_unit;
use vlie_inference_receiver_lookup::callback_signatures::collect_normal_exit_exprs;
use vlie_inference_receiver_lookup::callback_signatures::extract_function_type;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_inference_receiver_lookup::callback_signatures::is_block_body;
use vlie_inference_type_attribution::functional_targets::PartialInstantiation;
use vlie_inference_type_attribution::functional_targets::TargetInstantiation;
use vlie_inference_type_attribution::functional_targets::expected_per_argument;
use vlie_inference_type_attribution::functional_targets::standalone_result;

/// Binds the parameters of the Java lambda `lambda` to `target`'s function
/// type and infers its body against the function type's result, or with no
/// target when `open_result` says the result still names the callee's
/// variables. Returns whether `target` is a functional interface whose
/// arity the lambda's matches, and the lambda was attributed.
fn attribute_java_lambda<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    open_result: bool,
) -> bool {
    let Expr::Lambda { params, body, .. } = ctx.bwsm.body.exprs[lambda].clone() else {
        return false;
    };
    let Some((sam_params, sam_ret)) = extract_sam_signature(target, ctx) else {
        return false;
    };
    if sam_params.len() != params.len() {
        return false;
    }
    for (pat_id, pty) in params.iter().zip(sam_params.iter()) {
        let pty = vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
            ctx.db, ctx.view, *pty,
        );
        infer_pat::<Walk>(ctx, *pat_id, InferTy::Resolved(pty));
    }
    ctx.lambda_targets.insert(lambda, sam_ret);
    // A result still naming the callee's variables is no target: the
    // results bound those variables instead (JLS 18.2.1).
    let body_target = (!open_result).then_some(InferTy::Resolved(sam_ret));
    ctx.push_expected(body_target.clone().into());
    ctx.push_return_target(body_target);
    let raw_body_ty = infer_lambda_body::<Walk>(ctx, lambda, body);
    ctx.pop_return_target();
    ctx.pop_expected();
    let body_ty = lambda_block_return_value_type(ctx, body).unwrap_or(raw_body_ty);
    let body_ty = standalone_result(ctx, body_ty);
    if let InferTy::Resolved(actual_ret) = body_ty {
        crate::call_result_completion::record_lambda_return_postponed_bindings::<Walk>(
            ctx, lambda, sam_ret, actual_ret,
        );
    }
    let refined = refine_sam_return_type_arg(ctx, target, sam_ret, &body_ty);
    ctx.in_progress
        .expr_tys
        .insert(lambda, InferTy::Resolved(refined));
    true
}

/// Attributes the implicitly typed Java lambda `lambda` against `target`,
/// the function type its parameter has in the invocation's check phase once
/// the lambda's input variables are resolved (JLS 18.5.2.2, 15.27.3), as
/// javac attributes a deferred lambda once against the instantiated formal.
/// `target`'s parameter types are proper; its result may still name the
/// callee's own type variables, which the lambda's results bound, and the
/// body then has no target of its own, which `open_result` says. A lambda
/// is attributed once per function type: against the parameter types it had
/// before it isn't attributed again, and against other ones what the first
/// attribution recorded inside it is forgotten first. Whether `target` is a
/// functional interface whose arity the lambda's matches.
pub(crate) fn attribute_java_lambda_once<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    target: Type<'db>,
    open_result: bool,
) -> bool {
    let Some((params, _)) = extract_sam_signature(target, ctx) else {
        return false;
    };
    if let Some(&before) = ctx.attributed_lambdas.get(&lambda) {
        if extract_sam_signature(before, ctx).is_some_and(|(was, _)| was == params) {
            return true;
        }
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            return false;
        };
        forget_lambda_body(ctx, lambda, body);
    }
    if !attribute_java_lambda::<Walk>(ctx, lambda, target, open_result) {
        return false;
    }
    ctx.deferred_lambdas.retain(|d| d.expr_id != lambda);
    ctx.attributed_lambdas.insert(lambda, target);
    true
}

/// The mapped, arity-compatible candidates of the call `expr_id` to
/// `method_name`, in the receiver/scope order shared by expected-type
/// resolution and overload-disagreement detection.
pub fn call_candidates<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    if let Some(candidates) =
        vlie_inference_candidate_preparation::candidate_preparation::delegated_constructor_candidates(ctx, expr_id)
    {
        return CallCandidates::Functions(
            candidates
                .into_iter()
                .filter_map(|candidate| map_kotlin_candidate(ctx, expr_id, args, candidate))
                .filter(|candidate| candidate.takes_arity(args.len()))
                .collect(),
        );
    }

    // A Kotlin literal is an object of its default type: `1.let { .. }`.
    // In Kotlin, type parameters, intersections (`T & Any`, smart casts),
    // arrays, captures, primitives, and `Nothing?` are also valid receivers
    // for bound members and extensions (`t?.apply { ... }`, `arr.map { ... }`).
    let receiver = receiver_ty
        .and_then(|ty| match ty {
            InferTy::Resolved(t) => Some(*t),
            _ if vlie_inference_context::utils::is_java(ctx) => None,
            literal => Some(vlie_inference_receiver_lookup::overload_inputs::arg_type(
                ctx, literal,
            )),
        })
        // A type that isn't known yet names no candidates.
        .filter(|t| !matches!(t.kind(ctx.db), TypeKind::Error | TypeKind::InferVar { .. }));

    // An operator calls only what its resolver finds, which leaves out a
    // function without `operator` that a call by name would take.
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(operand) =
            vlie_inference_operand_attribution::operator_argument_shapes::operand(ctx, expr_id)
        && let Some(receiver) = receiver_ty
    {
        return Walk::operator_callback_candidates(
            ctx,
            expr_id,
            method_name,
            args,
            operand,
            receiver,
        );
    }

    // A package-qualified call names functions and constructors at the same
    // level, just as selection does after the arguments have been typed.
    if !vlie_inference_context::utils::is_java(ctx)
        && let Expr::Call {
            receiver: Some(outer),
            ..
        } = ctx.bwsm.body.exprs[expr_id]
    {
        let functions = vlie_inference_expression_disambiguation::qualified_call_candidates::package_qualified_functions::<Walk>(
            ctx,
            expr_id,
            outer,
            method_name,
        );
        if !functions.is_empty() {
            let class = vlie_inference_expression_disambiguation::qualified_call_candidates::package_qualified_class::<Walk>(
                ctx,
                expr_id,
                outer,
                method_name,
            );
            let functions = functions
                .iter()
                .flat_map(|name| {
                    let name = vlie_inference_overload_applicability::receiver_reachability::Reached::declared(name.clone());
                    vlie_inference_candidate_mapping::bare_candidate_mapping::candidates_for_bare(ctx, expr_id, &name)
                })
                .collect();
            return classifier_call_candidates(ctx, expr_id, class, functions, args, known_arg_tys);
        }
    }
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(outer) = receiver_ty
        && let Some(class) =
            vlie_inference_expression_disambiguation::qualified_call_candidates::qualified_constructed_class::<
                Walk,
            >(ctx, expr_id, outer, method_name)
    {
        return classifier_call_candidates(
            ctx,
            expr_id,
            Some(class),
            Vec::new(),
            args,
            known_arg_tys,
        );
    }
    if let Some(mut recv) = receiver {
        // A class's name: its static functions, and then its companion object.
        if matches!(recv.kind(ctx.db), TypeKind::Applied { .. })
            && let Some(class) =
                vlie_inference_receiver_lookup::receiver_scope::call_class_qualifier(
                    ctx, expr_id, recv,
                )
        {
            let mut statics = receiver_member_candidates(ctx, expr_id, recv, method_name, args);
            statics.retain(|candidate| {
                !matches!(
                    candidate.name,
                    ResolvedName::Member { owner, member_index }
                        if vlie_inference_type_attribution::member_type_projection::is_instance_member(ctx, owner, member_index)
                            || (owner != class
                                && ctx.type_decl(owner).kind(ctx.db).is_interface_like())
                )
            });
            let applicable = statics
                .iter()
                .any(|candidate| potentially_applicable(ctx, candidate, args));
            match vlie_inference_receiver_lookup::receiver_scope::companion_value(ctx, class) {
                Some(companion) if !applicable => recv = companion,
                _ => return CallCandidates::Functions(statics),
            }
        }
        return receiver_call_candidates(ctx, expr_id, recv, method_name, args, known_arg_tys);
    }
    if let Some(InferTy::Resolved(recv)) = receiver_ty
        && !vlie_inference_context::utils::is_java(ctx)
        && matches!(recv.kind(ctx.db), TypeKind::Function { .. })
    {
        return CallCandidates::Extensions(extension_callback_candidates(
            ctx,
            expr_id,
            *recv,
            method_name,
            args,
            known_arg_tys,
        ));
    }
    if receiver_ty.is_some() {
        return CallCandidates::Functions(Vec::new());
    }

    // A member of a function literal's receiver comes before what the call's
    // scope declares.
    let mut hidden = Vec::new();
    let mut low_priority = None;
    let mut deferred_invokes = None;
    let mut member_recovery = None;
    for literal in crate::bare_call_applicability::literal_receivers_by_shape::<Walk>(
        ctx,
        expr_id,
        method_name,
        args,
    ) {
        let (members, inaccessible) =
            members_by_access(ctx, expr_id, literal.ty, method_name, args);
        match shape_priority(ctx, &members, args, known_arg_tys) {
            Some(Priority::Ordinary) => return CallCandidates::Functions(members),
            Some(Priority::Low) => {
                low_priority.get_or_insert(members);
            }
            None => {
                if shape_priority(ctx, &members, args, &[]).is_some() {
                    member_recovery.get_or_insert(members);
                }
            }
        }
        if hidden.is_empty() {
            hidden = inaccessible;
        }
        for class in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, literal.ty)
        {
            let value = crate::bare_call_applicability::property_candidates::<Walk>(
                ctx,
                expr_id,
                &literal,
                class,
                method_name,
                args,
                known_arg_tys,
            );
            if shape_priority(ctx, &value.own, args, known_arg_tys).is_some() {
                return CallCandidates::Functions(value.own);
            }
            if !value.deferred.is_empty() {
                deferred_invokes.get_or_insert(value.deferred);
            }
        }
    }
    let scoped = crate::bare_call_applicability::candidates_by_shape::<Walk>(
        ctx,
        expr_id,
        method_name,
        args,
        known_arg_tys,
    );
    if let Some(members) = low_priority {
        let ordinary = scoped.filter(|candidates| {
            shape_priority(ctx, candidates, args, known_arg_tys) == Some(Priority::Ordinary)
        });
        return CallCandidates::Functions(ordinary.unwrap_or(members));
    }
    if let Some(candidates) = scoped {
        if shape_priority(ctx, &candidates, args, known_arg_tys).is_none()
            && let Some(members) = member_recovery
        {
            return CallCandidates::Functions(members);
        }
        return CallCandidates::Functions(candidates);
    }
    let classifier_recovery = if let Some(class) =
        vlie_inference_type_lookup::body_scope_type_lookup::resolve_qualifier_as_type_id(
            ctx,
            method_name,
            ctx.expr_position(expr_id),
        ) {
        let found =
            classifier_call_candidates(ctx, expr_id, Some(class), Vec::new(), args, known_arg_tys);
        match found {
            CallCandidates::Functions(candidates)
                if shape_priority(ctx, &candidates, args, known_arg_tys).is_none() =>
            {
                Some(candidates)
            }
            applicable => return applicable,
        }
    } else {
        None
    };
    if !vlie_inference_context::utils::is_java(ctx)
        && let Some(java) =
            vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr_id)
                .into_iter()
                .find_map(|own| {
                    vlie_inference_candidate_preparation::mapped_member_projection::java_receiver(
                        ctx,
                        own,
                        method_name,
                    )
                })
    {
        return CallCandidates::Functions(receiver_member_candidates(
            ctx,
            expr_id,
            java,
            method_name,
            args,
        ));
    }
    if let Some(candidates) = deferred_invokes {
        return CallCandidates::Extensions(candidates);
    }
    if let Some(members) = member_recovery {
        return CallCandidates::Functions(members);
    }
    if let Some(candidates) = crate::bare_call_applicability::candidates_for_shape_recovery::<Walk>(
        ctx,
        expr_id,
        method_name,
        args,
    )
    .or(classifier_recovery)
    {
        return CallCandidates::Functions(candidates);
    }
    CallCandidates::Inaccessible(hidden)
}

/// The expected type at each argument of a call to `candidate`: its
/// parameter types (already mapped into call-site order for Kotlin calls),
/// with a generic method's own type parameters solved from what the call
/// already says (`generic_param_types`).
fn candidate_expected_types<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Expected<'db>> {
    candidate_target_instantiation::<Walk>(ctx, expr_id, candidate, args, known_arg_tys).types
}

/// Candidate target instantiation.
pub(crate) fn candidate_target_instantiation<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> TargetInstantiation<'db> {
    match &candidate.type_params {
        Some(own) => generic_param_types::<Walk>(ctx, expr_id, candidate, own, args, known_arg_tys),
        None => TargetInstantiation {
            types: expected_per_argument(ctx, candidate, args, known_arg_tys)
                .into_iter()
                .map(|p| Expected::of_argument(p.map(InferTy::Resolved)))
                .collect(),
            input_fixations: Vec::new(),
            input_views: Vec::new(),
        },
    }
}

/// The argument targets of the candidate the Kotlin call `expr_id` chooses
/// before its pending lambdas are attributed, as K2 resolves a call: from the
/// shapes of its lambdas and the types of its other arguments, then by
/// specificity. `None` when that leaves no unique candidate.
pub fn chosen_expected_types<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Vec<Expected<'db>>> {
    let candidates = match call_candidates::<Walk>(
        ctx,
        expr_id,
        receiver_ty,
        method_name,
        args,
        known_arg_tys,
    ) {
        // As K2, which chooses none of the members it can't access.
        CallCandidates::SamConstructor(_) | CallCandidates::Inaccessible(_) => return None,
        CallCandidates::Extensions(candidates) | CallCandidates::Functions(candidates) => {
            candidates
        }
    };
    let arg_tys =
        vlie_inference_expression_disambiguation::qualified_call_candidates::argument_types(
            ctx, args,
        );
    let witnesses =
        vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(ctx, expr_id);
    let selection =
        vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<Walk>(
            ctx, candidates, expr_id, &arg_tys, args, &witnesses,
        );
    selection
        .is_unique(ctx)
        .then(|| selection.applicable_candidate())
        .flatten()
        .map(|chosen| candidate_expected_types::<Walk>(ctx, expr_id, chosen, args, known_arg_tys))
}

/// Expected from overloads.
pub fn expected_from_overloads<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<crate::kotlin_call_postponed::Targets<'db>> {
    let functional = |a: &ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[*a],
            Expr::Lambda { .. } | Expr::MethodRef { .. }
        )
    };
    // Only the function type's *parameter* types matter: they become the
    // lambda's. Its return position is the lambda body's to decide — a
    // callee type parameter there (`<T> walk(Function<Stream<F>, T>)`) is
    // expected to be unknown at this point. A Kotlin function type gives a
    // lambda its receiver and its parameters, a functional interface its
    // method's parameters.
    let lambda_params = |a: ExprId<'db>, p: Type<'db>| -> Option<Vec<Type<'db>>> {
        if matches!(ctx.bwsm.body.exprs[a], Expr::MethodRef { .. }) {
            let (receiver, params) =
                vlie_inference_expression_disambiguation::callable_ref_mod::expected_callable_inputs(
                    ctx,
                    &Expected::Type(InferTy::Resolved(p)),
                )?;
            return Some(receiver.into_iter().chain(params).collect());
        }
        match extract_function_type(&InferTy::Resolved(p), ctx) {
            Some((receiver, params, _, _)) => Some(receiver.into_iter().chain(params).collect()),
            None => function_type(p, ctx)
                .map(|sam| sam.receiver.into_iter().chain(sam.params).collect()),
        }
    };
    let usable = |a: ExprId<'db>, param: Option<&Expected<'db>>| {
        let Some(Expected::Type(InferTy::Resolved(p))) = param else {
            return false;
        };
        if matches!(ctx.bwsm.body.exprs[a], Expr::MethodRef { .. }) {
            return lambda_params(a, *p)
                .is_some_and(|params| !params.iter().any(|lp| lp.has_error(ctx.db)));
        }
        let (recv, params) = match extract_function_type(&InferTy::Resolved(*p), ctx) {
            Some((receiver, params, _, _)) => (receiver, params),
            None => match function_type(*p, ctx) {
                Some(sam) => (sam.receiver, sam.params),
                None => return false,
            },
        };
        if recv.is_some_and(|r| r.has_error(ctx.db)) {
            return false;
        }
        let context_count = anonymous_context_params(ctx, a).len();
        match &ctx.bwsm.body.exprs[a] {
            Expr::Lambda {
                param_types,
                params: written,
                ..
            } if !written.is_empty() || context_count > 0 => {
                params.iter().enumerate().all(|(idx, lp)| {
                    idx < context_count
                        || param_types
                            .get(idx.saturating_sub(context_count))
                            .is_some_and(|w| w.as_ref().is_some_and(|t| !t.is_var()))
                        || !lp.has_error(ctx.db)
                })
            }
            _ => !params.iter().any(|lp| lp.has_error(ctx.db)),
        }
    };
    let usable_for_lambdas = |params: &[Expected<'db>]| {
        args.iter()
            .enumerate()
            .all(|(i, a)| !functional(a) || usable(*a, params.get(i)))
    };
    // A parameter that makes no function of a lambda, `Any` or an uninformed
    // `T`, says of the one function the call can mean that `{ it }` has no
    // parameter there.
    let gives_no_target = |a: ExprId<'db>, param: Option<&Expected<'db>>| {
        vlie_inference_receiver_lookup::implicit_parameter_types::takes_implicit_param(ctx, a)
            && match param {
                Some(Expected::Nothing) => true,
                Some(Expected::Type(InferTy::Resolved(p))) => {
                    vlie_inference_callback_attribution::implicit_parameter_entry::is_no_target(
                        ctx, *p,
                    )
                }
                _ => false,
            }
    };
    let settled = |params: &[Expected<'db>]| {
        args.iter().enumerate().all(|(i, a)| {
            !functional(a) || usable(*a, params.get(i)) || gives_no_target(*a, params.get(i))
        })
    };
    type InputShape<'a> = (Option<Type<'a>>, Vec<Type<'a>>, bool);
    type InputViewSummary<'a> = (
        ExprId<'a>,
        Vec<(InferVarId, Type<'a>)>,
        Option<InputShape<'a>>,
    );
    struct TargetSummary<'a> {
        shapes: Vec<Option<InputShape<'a>>>,
        input_fixations: Vec<(ExprId<'a>, InferVarId, Type<'a>)>,
        input_views: Vec<InputViewSummary<'a>>,
    }
    let summarize = |targets: &crate::kotlin_call_postponed::Targets<'db>| TargetSummary {
        shapes: targets
            .types
            .iter()
            .map(|ty| callback_input_shape(ctx, ty))
            .collect(),
        input_fixations: targets.input_fixations.clone(),
        input_views: targets
            .input_views
            .iter()
            .map(|view| {
                (
                    view.arg,
                    view.representatives.clone(),
                    callback_input_shape(ctx, &view.target),
                )
            })
            .collect(),
    };
    let mut cached_targets: Vec<Option<crate::kotlin_call_postponed::Targets<'db>>> =
        (0..candidates.len()).map(|_| None).collect();
    let mut summaries: Vec<Option<TargetSummary<'db>>> =
        (0..candidates.len()).map(|_| None).collect();
    let mut eligible_cache: Vec<Option<bool>> = vec![None; candidates.len()];
    let mut fallback = None;
    let mut targetless = !candidates.is_empty();
    let all_generic = candidates.iter().all(|candidate| candidate.is_generic());
    for (candidate_idx, candidate) in candidates.iter().enumerate() {
        let mut targets = cached_targets[candidate_idx].take().unwrap_or_else(|| {
            vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate::completion_targets::<Walk>(
                ctx,
                candidate,
                expr_id,
                args,
                known_arg_tys,
            )
        });
        if candidates.len() > 1 && summaries[candidate_idx].is_none() {
            summaries[candidate_idx] = Some(summarize(&targets));
        }
        targets.can_suspend &= all_generic;
        if !targets.input_fixations.is_empty() || !targets.input_views.is_empty() {
            let is_eligible = *eligible_cache[candidate_idx].get_or_insert_with(|| {
                candidate.accessible
                    && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
            });
            if !is_eligible {
                targets.input_fixations.clear();
                targets.input_views.clear();
            } else {
                // Eager lambda resolution can commit an input fixation before
                // overload selection when every applicable candidate agrees
                // on the input shape and the same enclosing variable.
                for (other_idx, other) in candidates.iter().enumerate() {
                    if other_idx == candidate_idx {
                        continue;
                    }
                    let other_eligible = *eligible_cache[other_idx].get_or_insert_with(|| {
                        other.accessible
                            && candidate_fits_known_args(ctx, other, args, known_arg_tys)
                    });
                    if !other_eligible {
                        continue;
                    }
                    if summaries[other_idx].is_none() {
                        let other_targets = vlie_inference_candidate_mapping::kotlin_call_candidate::KotlinCandidate::completion_targets::<Walk>(
                            ctx,
                            other,
                            expr_id,
                            args,
                            known_arg_tys,
                        );
                        summaries[other_idx] = Some(summarize(&other_targets));
                        if other_idx > candidate_idx {
                            cached_targets[other_idx] = Some(other_targets);
                        }
                    }
                    let Some(other_summary) = summaries[other_idx].as_ref() else {
                        continue;
                    };
                    let my_shapes = summaries[candidate_idx]
                        .as_ref()
                        .map(|summary| summary.shapes.as_slice());
                    let agrees = |arg| {
                        let index = args.iter().position(|&a| a == arg)?;
                        let shape = my_shapes?.get(index)?.as_ref()?;
                        (other_summary.shapes.get(index)?.as_ref()? == shape).then_some(())
                    };
                    targets.input_fixations.retain(|fixation| {
                        agrees(fixation.0).is_some()
                            && other_summary.input_fixations.contains(fixation)
                    });
                    targets.input_views.retain(|view| {
                        let view_shape = callback_input_shape(ctx, &view.target);
                        agrees(view.arg).is_some()
                            && other_summary.input_views.iter().any(|(arg, reps, shape)| {
                                *arg == view.arg
                                    && *reps == view.representatives
                                    && *shape == view_shape
                            })
                    });
                }
            }
        }
        let params = &targets.types;
        targetless &= (0..)
            .zip(args)
            .all(|(i, a)| !functional(a) || gives_no_target(*a, params.get(i)));
        if usable_for_lambdas(params) {
            return Some(targets);
        }
        // A declaration that names an unresolved type is where the error is,
        // so the one function the call can mean still types its lambdas.
        if candidates.len() == 1
            && (candidate.params.iter().any(|p| p.has_error(ctx.db)) || settled(params))
        {
            return Some(targets);
        }
        fallback.get_or_insert(targets);
    }
    if !args.iter().any(functional)
        || (candidates.len() == 1 && args.iter().filter(|a| functional(a)).count() > 1)
        || (ctx.call_arguments.contains(&expr_id)
            && fallback.as_ref().is_some_and(|target| target.can_suspend))
    {
        return fallback;
    }
    // Whichever function `listOf({ it })` calls, the lambda has no target.
    targetless.then(|| {
        crate::kotlin_call_postponed::Targets::recovery(
            ctx,
            args,
            args.iter()
                .map(|a| match functional(a) {
                    true => Expected::Nothing,
                    false => Expected::Unknown,
                })
                .collect(),
        )
    })
}

/// A disagreement between extension overloads can concern only the lambda's
/// result, as for the standard library's `sumOf` overloads. Bind their common
/// input types after receiver and plain-argument inference, then let the body
/// decide its own result for selection.
fn extension_expected_from_overloads<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: &[Candidate<'db>],
) -> Option<crate::kotlin_call_postponed::Targets<'db>> {
    let mut expected =
        expected_from_overloads::<Walk>(ctx, expr_id, args, known_arg_tys, candidates)?;
    let disagreements = projected_disagreements(ctx, args, known_arg_tys, candidates);
    let positions: Vec<_> = args
        .iter()
        .enumerate()
        .filter_map(|(i, &arg)| {
            (disagreements[i] && matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. }))
                .then_some(i)
        })
        .collect();
    if positions.is_empty() {
        return Some(expected);
    }
    let targets: Vec<_> = candidates
        .iter()
        .map(|c| candidate_expected_types::<Walk>(ctx, expr_id, c, args, known_arg_tys))
        .collect();
    for i in positions {
        let inputs = |target: &[Expected<'db>]| callback_input_shape(ctx, target.get(i)?);
        if let Some((first, rest)) = targets.split_first()
            && let Some(common) = inputs(first)
            && rest
                .iter()
                .all(|target| inputs(target).as_ref() == Some(&common))
            && let Some(target) = expected.types.get_mut(i)
        {
            let (receiver, params, suspend) = common;
            *target = Expected::CallbackInputs(std::sync::Arc::new(CallbackInputs {
                receiver,
                params: params.into_boxed_slice(),
                suspend,
            }));
        }
    }
    Some(expected)
}

/// Join local returns and normal completion. An in-place Kotlin lambda
/// intersects this exit with entry; an escaping one restores entry and
/// its captured writes are judged by the capture stability scan. Java
/// keeps the conservative join.
pub fn finish_lambda_body<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    raw_body_ty: InferTy<'db>,
) -> InferTy<'db> {
    let popped = ctx.lambda_return_frames.pop();
    debug_assert!(
        popped.as_ref().is_some_and(|f| f.lambda == lambda),
        "finish_lambda_body pairs with begin_lambda_body"
    );
    let Some(frame) = popped else {
        return raw_body_ty;
    };
    let raw_body_diverges = !ctx.refinements.has_normal_flow();
    let mut normal_exit = (!raw_body_diverges).then(|| ctx.refinements.freeze_point());
    for exit in &frame.return_exits {
        if ctx.refinements.reaches(exit.node) {
            normal_exit = Some(match normal_exit {
                Some(prev) => ctx.refinements.join_nodes(prev, exit.node),
                None => exit.node,
            });
        }
    }
    ctx.refinements.record_lambda_exit(lambda, normal_exit);
    let entry = ctx.refinements.take_continuation();
    let runs_in_place =
        !vlie_inference_context::utils::is_java(ctx) && ctx.in_place_closures.contains(&lambda);
    if !runs_in_place {
        ctx.refinements.follow_point(entry);
    } else if let Some(exit) = normal_exit {
        ctx.refinements.join_invocation_exit(entry, exit);
    } else {
        ctx.refinements.follow_point(entry);
        if matches!(
            frame.invocation,
            Some(
                vlie_binary_declarations::InvocationKind::ExactlyOnce
                    | vlie_binary_declarations::InvocationKind::AtLeastOnce
            )
        ) {
            ctx.refinements.end_normal_flow();
        }
    }
    if vlie_inference_context::utils::is_java(ctx) {
        return raw_body_ty;
    }
    // A block-bodied Kotlin `fun` completes with `Unit`: its last statement
    // is not its result, unlike a lambda literal's or an expression body's.
    let completes_with_unit = !raw_body_diverges
        && matches!(frame.scope, ReturnScope::KotlinFunction { .. })
        && is_block_body(ctx, lambda);
    let has_bare_return =
        !frame.returns.is_empty() && frame.returns.iter().all(|(value, _)| value.is_none());
    let coerces_open_result = !raw_body_diverges
        && !ctx.bwsm.is_function_expression(lambda)
        && (has_bare_return
            || matches!(frame.target.ty(), Some(InferTy::Resolved(ret))
            if ret.has_infer_var(ctx.db) && coerces_to_unit(ctx, lambda, *ret)));
    // A bare local return gives a lambda a Unit result. Its normal tail is
    // still attributed, so any incomplete call there must receive that
    // target before its value is discarded by Unit coercion.
    if coerces_open_result && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] {
        let tail =
            vlie_inference_call_selection::postponed_argument_facts::lambda_tail::<Walk>(ctx, body);
        let unit = ctx.unit_type();
        crate::call_result_completion::finalize_nested_kotlin_args_against_params::<Walk>(
            ctx,
            &[unit],
            false,
            &[tail],
        );
    }
    let normal_ty = match ctx.bwsm.body.exprs[lambda] {
        _ if completes_with_unit || coerces_open_result => InferTy::Resolved(ctx.unit_type()),
        Expr::Lambda { body, .. } => {
            settle_lambda_result(ctx, body, frame.target.ty()).unwrap_or(raw_body_ty)
        }
        _ => raw_body_ty,
    };
    let returns: Vec<ExprId<'db>> = frame.returns.iter().filter_map(|(expr, _)| *expr).collect();
    let mut tails = Vec::new();
    if !raw_body_diverges
        && !completes_with_unit
        && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda]
    {
        collect_normal_exit_exprs(&ctx.bwsm.body, body, &mut tails);
    }
    let frame_target = match &frame.target {
        Expected::Type(ty) | Expected::Inferred(ty) => Some(ty.clone()),
        _ => None,
    };
    ctx.lambda_value_exits.insert(
        lambda,
        vlie_inference_context::context::LambdaValueExits {
            returns,
            tails,
            frame_target,
        },
    );
    let mut result_exprs: Vec<_> = frame.returns.iter().map(|(expr, _)| *expr).collect();
    if !raw_body_diverges {
        let tail = match ctx.bwsm.body.exprs[lambda] {
            Expr::Lambda { body, .. } if !completes_with_unit && !coerces_open_result => Some(
                vlie_inference_call_selection::postponed_argument_facts::lambda_tail::<Walk>(
                    ctx, body,
                ),
            ),
            _ => None,
        };
        result_exprs.push(tail);
    }
    let sam_argument = ctx.call_arguments.contains(&lambda)
        && ctx.lambda_frames.last().is_some_and(|(expr, frame)| {
            *expr == lambda && matches!(frame, LambdaFrame::Sam { .. })
        });
    if sam_argument
        || result_exprs.iter().flatten().any(|&expr| {
            vlie_inference_call_selection::postponed_argument_facts::is_incomplete_result::<Walk>(
                ctx, expr,
            )
        })
    {
        ctx.kotlin_joined_lambda_results
            .insert(lambda, result_exprs);
    }
    if frame.returns.is_empty() {
        return normal_ty;
    }
    let mut results = Vec::with_capacity(frame.returns.len() + 1);
    if !raw_body_diverges {
        results.push(normal_ty);
    }
    for (_, ret_ty) in frame.returns {
        // A `return` value has no expected type here beyond its own, so a
        // numeric literal takes its default type (`return 1` is an `Int`).
        results.push(standalone_result(ctx, ret_ty));
    }
    vlie_inference_call_selection::branch_type_facts::of_types(ctx, results)
}

/// Forgets what attributing the body `body` of the lambda `lambda` recorded,
/// its expressions' types, its lambdas' targets and the findings inside the
/// lambda, so that attributing it again against another target replaces the
/// first attribution whole, as javac attributes the lambda's tree afresh in
/// its check phase.
fn forget_lambda_body<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
) {
    use vlie_hir_queries::{HirNode, Pat, PatId, Stmt, TypeRefSource, each_child};
    let range = ctx.expr_range(lambda);
    ctx.in_progress
        .diagnostics
        .retain(|d| !range.contains_range(d.range));
    let mut body_exprs: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut pat_work: Vec<PatId<'db>> = Vec::new();
    let mut work = vec![HirNode::Expr(body)];
    while let Some(node) = work.pop() {
        match node {
            HirNode::Stmt(stmt_id) => {
                if let Stmt::Let { pat, .. } = ctx.bwsm.body.stmts[stmt_id] {
                    pat_work.push(pat);
                }
            }
            HirNode::Expr(id) => {
                body_exprs.insert(id);
                ctx.in_progress.expr_tys.remove(id);
                ctx.in_progress.call_resolutions.remove(id);
                ctx.in_progress.path_resolutions.remove(id);
                ctx.in_progress.field_resolutions.remove(id);
                ctx.in_progress.method_ref_resolutions.remove(id);
                ctx.in_progress.constructor_resolutions.remove(&id);
                ctx.in_progress.method_type_args.remove(&id);
                ctx.in_progress.call_candidates.remove(&id);
                ctx.in_progress.invocations.remove(&id);
                ctx.in_progress.assignment_targets.remove(&id);
                ctx.in_progress.raw_method_ref_qualifiers.remove(&id);
                ctx.in_progress.type_names.remove(&id);
                ctx.in_progress.self_recursive_calls.remove(&id);
                ctx.lambda_targets.remove(&id);
                ctx.attributed_lambdas.remove(&id);
                ctx.nested_calls.remove(&id);
                ctx.reference_sites.remove(&id);
                ctx.nested_method_refs.remove(&id);
                ctx.inferred_invocations.remove(&id);
                ctx.unchecked_checked_args.remove(&id);
                ctx.unchecked_reduction_invocations.remove(&id);
                ctx.propagated_invocations.remove(&id);
                ctx.invocation_lambda_results.remove(&id);
                ctx.intrinsic_signatures.remove(&id);
                ctx.sam_conversions.remove(&id);
                ctx.lambda_inference_sites.remove(&id);
                ctx.lone_candidate_lambdas.remove(&id);
                ctx.functional_targets.remove(&id);
                ctx.serializable_functions.remove(&id);
                ctx.receiver_selections.remove(&id);
                ctx.diamond_selections.remove(&id);
                ctx.call_arg_targets.remove(&id);
                ctx.valid_conversions.remove(&id);
                ctx.operator_targets.remove(&id);
                match &ctx.bwsm.body.exprs[id] {
                    Expr::TypeCheck {
                        binding, pattern, ..
                    } => {
                        if let Some(binding) = binding {
                            ctx.binding_types.remove(binding);
                        }
                        if let Some(pat) = pattern {
                            pat_work.push(*pat);
                        }
                    }
                    Expr::Lambda {
                        params, signature, ..
                    } => {
                        pat_work.extend(params.iter().copied());
                        if let Some(signature) = signature {
                            pat_work.extend(signature.context_params.iter().map(|(pat, _)| *pat));
                        }
                    }
                    Expr::Match { arms, .. } => {
                        pat_work.extend(arms.iter().map(|arm| arm.pat));
                    }
                    Expr::Try { catches, .. } => {
                        for catch in catches {
                            ctx.binding_types.remove(&catch.binding);
                        }
                    }
                    _ => {}
                }
            }
        }
        each_child(&ctx.bwsm.body, node, |c| work.push(c));
    }
    let mut body_pats: FxHashSet<PatId<'db>> = FxHashSet::default();
    while let Some(pat_id) = pat_work.pop() {
        if !body_pats.insert(pat_id) {
            continue;
        }
        ctx.record_component_types.remove(&pat_id);
        match &ctx.bwsm.body.pats[pat_id] {
            Pat::Bind { binding, subpat } => {
                ctx.binding_types.remove(binding);
                if let Some(sub) = subpat {
                    pat_work.push(*sub);
                }
            }
            Pat::TypeTest {
                binding: Some(binding),
                ..
            } => {
                ctx.binding_types.remove(binding);
            }
            Pat::Destructure { fields, .. } => {
                pat_work.extend(fields.iter().copied());
            }
            Pat::Or(pats) => {
                pat_work.extend(pats.iter().copied());
            }
            Pat::Missing | Pat::Wild | Pat::Literal(_) | Pat::TypeTest { binding: None, .. } => {}
        }
    }
    if !ctx.in_progress.type_ref_resolutions.is_empty() {
        ctx.in_progress
            .type_ref_resolutions
            .retain(|src, _| match src {
                TypeRefSource::TypeCheck { expr }
                | TypeRefSource::SuperQualifier { expr }
                | TypeRefSource::ConstructorReference { expr } => !body_exprs.contains(expr),
                TypeRefSource::Pattern { pat } => !body_pats.contains(pat),
            });
    }
}

/// Per-argument expected types for a generic function/method's parameter
/// list, minting a real `TypeKind::InferVar` (`BuilderReceiver`) PCLA variable
/// for a builder-shaped lambda parameter's occurrence of the callee's own type
/// parameter — so the lambda body, scheduled right after this, sees the
/// postponed receiver as its expected type instead of the blind `Error`
/// placeholder every other unresolved type parameter still gets at this stage
/// (see this function's caller's doc comment for why full substitution is
/// otherwise deferred, #274).
///
/// Mints the *same* variable `resolve_generic_method` (`walk::call`) reads
/// back from later: `Pcla::variable` is stable for the owning body, call
/// expression and type-parameter index. Calls in private nested body
/// attribution occupy a separate expression namespace.
fn generic_param_types<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    own: &vlie_inference_context::state::OwnTypeParams<'db>,
    args: &[ExprId<'db>],
    // The already-inferred concrete type of each argument position that has
    // been evaluated so far — `None` for a not-yet-evaluated (or genuinely
    // unresolvable) position. Empty, or all-`None`, on the first scheduling
    // pass (no argument has been evaluated yet); populated with the plain
    // (non-callback) arguments' own resolved types on the second pass, once
    // `schedule_call` has evaluated them, so a type parameter bindable from a
    // plain argument reaches a *later* callback argument's own pushed
    // expected type instead of collapsing to `Error`/`InferVar` for lack of
    // any earlier binding source (design: "a type parameter solvable only
    // from a callback argument", Phase 1).
    known_arg_tys: &[Option<Type<'db>>],
) -> TargetInstantiation<'db> {
    vlie_inference_interface::counters::record_generic_call_site();
    let tp_owner = own.owner;
    // The candidate's parameter types keep its own type parameters as
    // `TypeKind::TypeParam` placeholders, so builder-shaped occurrences can
    // be picked out structurally; the declaring class's are the receiver's
    // already.
    let placeholder_types = align_expected_to_args(
        ctx,
        args,
        expected_per_argument(ctx, candidate, args, known_arg_tys),
    );

    // Partially solve the candidate before attributing its next postponed
    // atom (SPC-0580). Previously attributed atoms and nested calls contribute
    // alongside ordinary arguments. An unresolved expected table variable
    // contributes no constraint.
    let mut joined = Vec::new();
    let mut pairs = Vec::new();
    for ((param, known), &arg) in placeholder_types.iter().zip(known_arg_tys).zip(args) {
        let (Some(param), Some(mut actual)) = (*param, *known) else {
            continue;
        };
        if !vlie_inference_context::utils::is_java(ctx)
            && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
            && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, param).is_none()
            && let Some(element) =
                vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, actual)
        {
            actual = element;
        }
        if !vlie_inference_context::utils::is_java(ctx) {
            actual = vlie_inference_expression_disambiguation::callable_ref_mod::reflected_type_for_target(
                ctx, arg, param, actual,
            );
            if let Some(kind) =
                vlie_inference_call_selection::postponed_argument_facts::joint_argument::<Walk>(
                    ctx, arg, param,
                )
            {
                joined.push(vlie_inference_context::state::Joined {
                    pair: pairs.len(),
                    kind,
                });
            }
        }
        pairs.push((param, actual));
    }
    if !vlie_inference_context::utils::is_java(ctx) {
        pairs.extend(
            vlie_inference_candidate_preparation::candidate_preparation::extension_constraint(
                ctx, candidate, expr_id,
            ),
        );
    }
    let declared_bounds: Vec<Vec<Type<'db>>> = own.bounds.clone();

    // §18.5.2.1: the call's return type against its target, so a nested
    // generic call (`Stream.of(Tuple.of(1, 1), …)` assigned to a
    // `Seq<Tuple2<Object, Object>>`) hands its arguments the target's
    // parameterization rather than only what its own literals say.
    let return_type = candidate.result.probe();
    let return_target =
        vlie_inference_receiver_lookup::delegate_operator_contracts::return_constraint(
            ctx,
            expr_id,
            return_type,
        )
        .or_else(|| match ctx.current_expected() {
            Some(InferTy::Resolved(expected)) => Some((return_type, *expected)),
            _ => None,
        })
        .map(|(result, expected)| (result, ctx.pcla.substitute_fixed(ctx.db, expected)));
    let exact = explicit_witnesses(ctx, expr_id, candidate, own.names.len());
    let all_explicit = exact.len() == own.names.len();
    let (pairs, joined, return_target) = if !all_explicit {
        (pairs, joined, return_target)
    } else {
        (Vec::new(), Vec::new(), None)
    };
    // Keep a builder type parameter open as `BuilderReceiver` while another
    // unattributed builder lambda for that parameter still remains, so calls
    // with several builder lambdas (`twoBuilders({ add(1) }, { add("x") })`)
    // collect lower bounds from all of them jointly instead of fixing on the
    // first lambda alone.
    let pending_builder_for = |param_index: u16| -> bool {
        let mut count = 0usize;
        let mut has_pending = false;
        for (pt, &a) in placeholder_types.iter().zip(args.iter()) {
            let Some(pt) = pt else {
                continue;
            };
            if matches!(ctx.bwsm.body.exprs[a], Expr::Lambda { .. })
                && vlie_inference_candidate_preparation::candidate_preparation::builder_input_occurs(
                    ctx,
                    *pt,
                    tp_owner,
                    param_index,
                )
            {
                count += 1;
                if ctx.in_progress.expr_tys.get(a).is_none() {
                    has_pending = true;
                }
            }
        }
        count > 1 && has_pending
    };
    let problem = vlie_inference_overload_applicability::call_constraints::Problem {
        call: (!vlie_inference_context::utils::is_java(ctx)).then_some(expr_id),
        owner: tp_owner,
        declared_bounds,
        pairs,
        return_target,
        recorded: (0..own.names.len())
            .filter_map(|i| u16::try_from(i).ok())
            .filter(|&i| !pending_builder_for(i))
            .flat_map(|i| {
                let id = ctx.pcla.variable(expr_id, i);
                ctx.pcla.bounds(id).map(move |bound| (id, bound))
            })
            .chain(ctx.pcla.body_bounds(ctx, expr_id))
            .collect(),
        exact: exact.clone(),
        mode: vlie_inference_constraints::CompletionMode::Kotlin(
            vlie_inference_constraints::KotlinCompletionMode::UntilFirstLambda,
        ),
        exceptions: Default::default(),
    };
    let callback = |a: ExprId<'db>| {
        matches!(
            ctx.bwsm.body.exprs[a],
            Expr::Lambda { .. } | Expr::MethodRef { .. }
        )
    };
    let callbacks: Vec<Callback<'db>> = placeholder_types
        .iter()
        .zip(args.iter())
        .filter_map(|(pt, a)| callback_at(ctx, *a, (*pt)?))
        .collect();
    // Written type arguments are the instantiation, so nothing is left to find.
    let PartialInstantiation {
        types: resolved,
        input_fixations,
        input_aliases,
    } = if !all_explicit {
        partial_instantiation(ctx, &problem, candidate.result.probe(), &callbacks, &joined)
    } else {
        PartialInstantiation {
            types: exact.iter().map(|(_, ty)| Some(*ty)).collect(),
            input_fixations: Vec::new(),
            input_aliases: Vec::new(),
        }
    };

    // A variable nothing has informed yet is not resolved from its declared
    // bound here: the callback arguments still to be typed may inform it. It
    // is a PCLA `TypeKind::InferVar` (`BuilderReceiver`) variable when a
    // lambda argument declares it in its input position with a builder shape,
    // solved from the calls the body makes against that input, or a
    // callback's return position (`<K2, V2> map(BiFunction<…, Tuple2<K2, V2>> f)`,
    // solved from the body's return type or the referenced method's) — purely
    // structural, since the callback is not typed yet — and unknown
    // otherwise.
    let solved: Vec<Type<'db>> = (0..own.names.len())
        .map(|i| {
            if let Some(ty) = resolved.get(i).copied().flatten() {
                return ty;
            }
            let Ok(i) = u16::try_from(i) else {
                return Type::new_error(ctx.db);
            };
            let is_postponed = placeholder_types.iter().zip(args.iter()).any(|(pt, &a)| {
                let Some(pt) = pt else {
                    return false;
                };
                if !callback(a) {
                    return false;
                }
                vlie_inference_candidate_preparation::candidate_preparation::builder_input_occurs(ctx, *pt, tp_owner, i)
                    || vlie_inference_expression_disambiguation::qualified_call_candidates::callback_return_type(ctx, *pt)
                        .is_some_and(|ret| ret.mentions_type_param(ctx.db, tp_owner, i))
            });
            if is_postponed {
                let id = ctx.pcla.variable(expr_id, i);
                Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    Nullability::NotNull,
                )
            } else {
                Type::new_error(ctx.db)
            }
        })
        .collect();

    let uninformed = |t: Type<'db>| match *t.kind(ctx.db) {
        TypeKind::TypeParam { owner, index } if owner == tp_owner => {
            let index_in = usize::from(index);
            resolved.get(index_in).is_some_and(Option::is_none)
                && own.bounds.get(index_in).is_none_or(|bounds| {
                    let mut bounds = bounds.iter();
                    bounds.all(|&bound| {
                        vlie_inference_callback_attribution::implicit_parameter_entry::is_no_target(
                            ctx, bound,
                        )
                    })
                })
                && vlie_inference_type_lookup::implicit_parameter_context::is_uninformed(
                    ctx,
                    tp_owner,
                    index,
                    placeholder_types.iter().copied(),
                    args,
                )
        }
        _ => false,
    };
    let types = placeholder_types
        .iter()
        .enumerate()
        .map(|(argument_index, t)| match *t {
            None => Expected::Unknown,
            Some(t) if uninformed(t) => Expected::Nothing,
            Some(t) => {
                let target = Expected::Type(InferTy::Resolved(substitute_type_params(
                    ctx, tp_owner, t, &solved,
                )));
                // A bare variable shared by callable arguments may already
                // have a proper lower bound from an earlier reference, but
                // the later reference can still widen its result. Its
                // inferred receiver/value parameter shape can resolve an
                // overload without requiring that first reference's result.
                // Explicit witnesses, nontrivial upper bounds and invariant
                // compound constraints still supply a complete target.
                if args
                    .get(argument_index)
                    .is_some_and(|&arg| matches!(ctx.bwsm.body.exprs[arg], Expr::MethodRef { .. }))
                    && let TypeKind::TypeParam { owner, index } = *t.kind(ctx.db)
                    && owner == tp_owner
                    && !all_explicit
                    && !problem.exact.iter().any(|&(i, _)| i == index)
                    && problem
                        .declared_bounds
                        .get(usize::from(index))
                        .is_some_and(|bounds| {
                            bounds.iter().all(|&bound| {
                                bound.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinAny)
                                    || bound
                                        .is_bare(ctx.db, vlie_salsa::WellKnownType::JavaLangObject)
                            })
                        })
                    && problem
                        .return_target
                        .is_none_or(|(result, _)| !result.mentions_type_param(ctx.db, owner, index))
                    && problem.pairs.iter().any(|(formal, _)| *formal == t)
                    && problem.pairs.iter().all(|(formal, _)| {
                        *formal == t || !formal.mentions_type_param(ctx.db, owner, index)
                    })
                    && !problem.recorded.iter().any(|(id, bound)| {
                        *id == ctx.pcla.variable(expr_id, index)
                            && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    })
                    && let Some((receiver, params, suspend)) =
                        vlie_inference_expression_disambiguation::callable_ref_mod::expected_callable_input_shape(
                            ctx, &target,
                        )
                    && !receiver
                        .into_iter()
                        .chain(params.iter().copied())
                        .any(|param| type_is_unsolved(ctx, param))
                {
                    return Expected::CallbackInputs(std::sync::Arc::new(
                        vlie_inference_context::context::CallbackInputs {
                            receiver,
                            params: params.into_boxed_slice(),
                            suspend,
                        },
                    ));
                }
                target
            }
        })
        .collect();
    let input_views = placeholder_types
        .iter()
        .zip(args)
        .filter_map(|(param, &arg)| {
            let param = (*param)?;
            let aliases: Vec<_> = input_aliases
                .iter()
                .filter(|alias| alias.arg == arg)
                .collect();
            if aliases.is_empty() {
                return None;
            }
            let mut aliased = solved.clone();
            let mut representatives = Vec::new();
            for alias in aliases {
                let Some(slot) = aliased.get_mut(usize::from(alias.index)) else {
                    continue;
                };
                *slot = Type::new(
                    ctx.db,
                    TypeKind::InferVar {
                        id: alias.variable,
                        flavour: InferVarFlavour::BuilderReceiver,
                    },
                    Nullability::NotNull,
                );
                representatives.push((alias.variable, alias.representative));
            }
            let target = Expected::Type(InferTy::Resolved(substitute_type_params(
                ctx, tp_owner, param, &aliased,
            )));
            Some(CallbackInputView {
                arg,
                target,
                representatives,
            })
        })
        .collect();
    TargetInstantiation {
        types,
        input_fixations,
        input_views,
    }
}

/// Infer a lambda body while tracking lambda nesting, so `return` statements
/// inside it are not checked against the enclosing method's return type
/// (a `return` in a lambda returns from the lambda).
pub fn infer_lambda_body<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    body: ExprId<'db>,
) -> InferTy<'db> {
    bind_lambda_context_params::<Walk>(ctx, lambda);
    ctx.lambda_depth += 1;
    let target = ctx.return_target();
    let in_place = ctx.in_place_lambdas.get(&lambda).copied();
    begin_lambda_body(ctx, lambda, body, in_place, target.into());
    let raw_ty = Walk::infer_expr(ctx, body);
    let ty = finish_lambda_body::<Walk>(ctx, lambda, raw_ty);
    ctx.lambda_depth -= 1;
    ty
}

/// The one candidate Kotlin overload resolution picks, when the `candidates`
/// expect different types of a lambda and it can pick before the lambda is
/// typed; otherwise all of them. kotlinc selects first and analyzes the
/// lambda against the winner: in `take({ x -> .. })`, a function type
/// parameter wins over a `vararg` of a `fun interface`. Every other argument
/// has to be typed, since an untyped one fits each candidate.
fn narrow_by_selection<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    let is_lambda = |arg: ExprId<'db>| matches!(ctx.bwsm.body.exprs[arg], Expr::Lambda { .. });
    if vlie_inference_context::utils::is_java(ctx)
        || candidates.len() <= 1
        || !args.iter().any(|&arg| is_lambda(arg))
        || args
            .iter()
            .zip(known_arg_tys)
            .any(|(&arg, known)| known.is_none() && !is_lambda(arg))
    {
        return candidates;
    }
    let disagreements = projected_disagreements(ctx, args, known_arg_tys, &candidates);
    if !args
        .iter()
        .zip(disagreements)
        .any(|(&arg, disagrees)| disagrees && is_lambda(arg))
    {
        return candidates;
    }
    let witnesses = match &ctx.bwsm.body.exprs[expr_id] {
        Expr::Call { type_args, .. } => {
            vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
                ctx,
                type_args,
                ctx.expr_position(expr_id),
            )
        }
        _ => Vec::new(),
    };
    let arg_tys: Vec<_> = known_arg_tys
        .iter()
        .map(|known| InferTy::Resolved(known.unwrap_or_else(|| Type::new_error(ctx.db))))
        .collect();
    let selection =
        vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<Walk>(
            ctx,
            candidates.clone(),
            expr_id,
            &arg_tys,
            args,
            &witnesses,
        );
    match selection.applicable_candidate() {
        Some(winner) if selection.is_unique(ctx) => candidates
            .into_iter()
            .filter(|candidate| candidate.name == winner.name)
            .collect(),
        _ => candidates,
    }
}

/// Inventory row 28 (§15.12.2.1–2): the argument positions at which the
/// candidates a Kotlin call could invoke — collected and argument-mapped by
/// [`call_candidates`] — expect different projected parameter types. A Java
/// call pushes no candidate's parameter to an argument at all (ADR-0707).
///
/// An argument there has no target until overload resolution has picked a
/// method, which needs the argument's own type first. Pushing the first
/// candidate's parameter type anyway typed a lambda, or a nested generic call,
/// against a method the call may not invoke, and that typing then decided the
/// overload.
///
/// Only potentially applicable candidates (narrowed by already-typed plain
/// arguments in `known_arg_tys` when at least one fits) take part
/// (JLS 15.12.2.1): one whose parameter at a lambda or method reference
/// argument is a primitive, an array before a variable-arity position, or a
/// non-`fun` Kotlin interface takes no such argument. When the filter would
/// leave none, which a classpath gap can cause, every mapped candidate takes
/// part using its projected parameter list.
pub fn positions_candidates_disagree_on<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<bool> {
    let arg_count = args.len();
    let active = match call_candidates::<Walk>(
        ctx,
        expr_id,
        receiver_ty,
        method_name,
        args,
        known_arg_tys,
    ) {
        CallCandidates::SamConstructor(_) => return vec![false; arg_count],
        CallCandidates::Extensions(candidates) => {
            narrow_by_known_args(ctx, args, known_arg_tys, candidates)
        }
        CallCandidates::Functions(candidates) | CallCandidates::Inaccessible(candidates) => {
            let potential: Vec<Candidate<'db>> = candidates
                .iter()
                .filter(|candidate| potentially_applicable(ctx, candidate, args))
                .cloned()
                .collect();
            if potential.is_empty() {
                candidates
            } else {
                narrow_by_known_args(ctx, args, known_arg_tys, potential)
            }
        }
    };
    let active = narrow_by_selection::<Walk>(ctx, expr_id, args, known_arg_tys, active);
    projected_disagreements(ctx, args, known_arg_tys, &active)
}

/// Candidate targets and the remaining atoms for Kotlin call completion.
pub fn resolve_call_targets<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<crate::kotlin_call_postponed::Targets<'db>> {
    vlie_inference_interface::counters::record_call_site();
    match call_candidates::<Walk>(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys) {
        CallCandidates::SamConstructor(function) => {
            Some(crate::kotlin_call_postponed::Targets::recovery(
                ctx,
                args,
                vec![Expected::Type(InferTy::Resolved(function))],
            ))
        }
        CallCandidates::Extensions(candidates) => {
            let candidates = narrow_by_known_args(ctx, args, known_arg_tys, candidates);
            let candidates =
                narrow_by_selection::<Walk>(ctx, expr_id, args, known_arg_tys, candidates);
            extension_expected_from_overloads::<Walk>(
                ctx,
                expr_id,
                args,
                known_arg_tys,
                &candidates,
            )
        }
        CallCandidates::Functions(candidates) | CallCandidates::Inaccessible(candidates) => {
            let candidates = filter_signature_candidates(ctx, args, known_arg_tys, candidates);
            let candidates =
                narrow_by_selection::<Walk>(ctx, expr_id, args, known_arg_tys, candidates);
            extension_expected_from_overloads::<Walk>(
                ctx,
                expr_id,
                args,
                known_arg_tys,
                &candidates,
            )
        }
    }
}

/// Settle the unstable smart cast of `body`, the value a function literal
/// gives where `target` is expected of it. Returns the declared type of
/// what it reads when it is given by that, as one with no expected type, or
/// one the call around the literal has yet to infer, is.
fn settle_lambda_result<'db>(
    ctx: &mut InferenceContext<'db>,
    body: ExprId<'db>,
    target: Option<&InferTy<'db>>,
) -> Option<InferTy<'db>> {
    use vlie_inference_call_selection::unstable_smartcast::{
        Settled, settle_for_target, take_declared,
    };
    match target {
        Some(&InferTy::Resolved(target))
            if !target.has_type_param(ctx.db) && !target.has_infer_var(ctx.db) =>
        {
            match settle_for_target(ctx, body, target) {
                Settled::AsDeclared(declared) => Some(InferTy::Resolved(declared)),
                Settled::AsRead | Settled::Reported => None,
            }
        }
        _ => take_declared(ctx, body).then(|| ctx.expr_ty(body)),
    }
}

/// Whether a function that the Kotlin call `expr_id` of `method_name` can
/// mean takes arguments of the types `known_arg_tys`, as far as they are
/// known.
pub(crate) fn takes_known_args<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver_ty: Option<&InferTy<'db>>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    let candidates =
        call_candidates::<Walk>(ctx, expr_id, receiver_ty, method_name, args, known_arg_tys);
    match candidates {
        CallCandidates::SamConstructor(_) => true,
        CallCandidates::Extensions(candidates) | CallCandidates::Functions(candidates) => {
            candidates.iter().any(|candidate| {
                potentially_applicable(ctx, candidate, args)
                    && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
            })
        }
        CallCandidates::Inaccessible(_) => false,
    }
}
