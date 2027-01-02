// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Filters invocation candidates using callback shapes and known argument types.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, InferVarFlavour, InferVarId, Nullability, Type, TypeKind};

use vlie_inference_constraints::BoundKind;
use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Candidate;

use vlie_inference_callback_attribution::method_reference_attribution::potentially_applicable;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::candidate_by_shape;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::map_kotlin_candidate;
use vlie_inference_candidate_mapping::lambda_candidate_mapping::receiver_member_candidates;
/// The codes a lambda body that misses its target's result is reported under.
use vlie_inference_context::state::CallCandidates;
use vlie_inference_functional::reference_targets::open_compound_input;
use vlie_inference_functional::reference_targets::type_is_unsolved;
use vlie_inference_receiver_lookup::callback_signatures::Callback;
use vlie_inference_receiver_lookup::callback_signatures::CallbackInputAlias;
use vlie_inference_receiver_lookup::callback_signatures::Priority;
use vlie_inference_receiver_lookup::callback_signatures::align_expected_to_args;
use vlie_inference_receiver_lookup::callback_signatures::build_shallow_input_adjacency;
use vlie_inference_receiver_lookup::callback_signatures::shallow_input_dependencies;
use vlie_inference_type_attribution::functional_targets::PartialInstantiation;
use vlie_inference_type_attribution::functional_targets::expected_per_argument;
use vlie_inference_type_attribution::functional_targets::only_enclosing_variables;
use vlie_inference_type_attribution::functional_targets::sam_constructor_parameter;

/// Bind the context parameters written by a local or anonymous function
/// before any default expressions or its body are inferred.
pub fn bind_lambda_context_params<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
) {
    let hir = ctx.bwsm.clone();
    if let Expr::Lambda {
        signature: Some(signature),
        ..
    } = &hir.body.exprs[lambda]
    {
        let at = ctx.expr_position(lambda);
        crate::context_parameter_binding::bind_context_params::<Walk>(
            ctx,
            &signature.context_params,
            at,
        );
    }
}

/// Whether `candidate`'s projected concrete parameter types accept every
/// already-typed plain argument in `known_arg_tys`.
pub fn candidate_fits_known_args<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> bool {
    let params = align_expected_to_args(
        ctx,
        args,
        expected_per_argument(ctx, candidate, args, known_arg_tys),
    );
    let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
    params
        .iter()
        .zip(known_arg_tys.iter())
        .zip(args.iter())
        .all(|((param, known), &arg)| {
            let (Some(param), Some(known)) = (*param, *known) else {
                return true;
            };
            if param.has_error(ctx.db) || known.has_error(ctx.db) {
                return true;
            }
            // Even before solving its type arguments, a generic parameter can
            // have a fixed class or function shape. A value of Sequence cannot
            // supply the function-valued seed of generateSequence, regardless
            // of T. Reject that ordinary overload before it outranks the
            // low-priority overload accepting a seed value.
            let param = if param.has_type_param(ctx.db) {
                if vlie_inference_context::utils::is_java(ctx)
                    || !matches!(
                        param.kind(ctx.db),
                        TypeKind::Applied { .. } | TypeKind::Function { .. }
                    )
                    || !vlie_type_hierarchy::supertypes::comparison_hierarchy_resolved(
                        ctx.db, ctx.view, known,
                    )
                {
                    return true;
                }
                let erased =
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, param);
                if !matches!(erased.kind(ctx.db), TypeKind::Applied { .. }) {
                    return true;
                }
                erased
            } else {
                param
            };
            let actual = match crate::integer_literal::given_type(ctx, arg) {
                InferTy::Resolved(constant)
                    if matches!(constant.kind(ctx.db), TypeKind::IntegerLiteral(_)) =>
                {
                    constant
                }
                _ => known,
            };
            let actual = if !vlie_inference_context::utils::is_java(ctx)
                && matches!(ctx.bwsm.body.exprs[arg], Expr::Spread(_))
                && vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, param).is_none()
                && let Some(element) =
                    vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, actual)
            {
                element
            } else {
                actual
            };
            checker.is_assignable(actual, param)
        })
}

/// Candidates at a declaration level containing functions or a classifier.
/// Functions and accessible constructors compete first; the classifier's SAM
/// constructor or invoke can answer when none applies. Map the candidates into
/// call-site order before comparing their callback targets.
pub fn classifier_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class: Option<TypeId<'db>>,
    mut functions: Vec<Candidate<'db>>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    let mapped = |candidates: Vec<Candidate<'db>>| {
        candidates
            .into_iter()
            .filter_map(|candidate| map_kotlin_candidate(ctx, expr_id, args, candidate))
            .filter(|candidate| candidate.takes_arity(args.len()))
            .collect::<Vec<_>>()
    };
    let fits = |candidate: &Candidate<'db>| {
        potentially_applicable(ctx, candidate, args)
            && candidate_fits_known_args(ctx, candidate, args, known_arg_tys)
    };
    let Some(class) = class else {
        return CallCandidates::Functions(mapped(functions));
    };
    let outer =
        vlie_inference_receiver_constraints::receiver_call_constraints::kotlin_constructor_outer(
            ctx, expr_id, class,
        );
    let constructors =
        vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructor_candidates(
            ctx, class, outer,
        );
    functions.extend(constructors.available);
    let available = mapped(functions);
    if available.iter().any(fits) {
        return CallCandidates::Functions(available);
    }
    if let [_] = args {
        let written = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
            ctx, expr_id,
        );
        if let Some(function) = sam_constructor_parameter(ctx, class, &written) {
            return CallCandidates::SamConstructor(function);
        }
    }
    if let Some(receiver) =
        vlie_inference_type_attribution::invocation_types::classifier_invoke_receiver(ctx, class)
        && let TypeKind::Applied { base, .. } = receiver.kind(ctx.db)
    {
        let name = ConventionName::Invoke.as_str();
        let members: Vec<_> = receiver_member_candidates(ctx, expr_id, receiver, name, args)
            .into_iter()
            .filter(|candidate| {
                candidate.accessible
                    && !matches!(candidate.name, ResolvedName::Member { owner, member_index }
                        if vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_hidden(ctx, *base, owner, member_index))
            })
            .collect();
        if members.iter().any(fits) {
            return CallCandidates::Functions(members);
        }
        let extensions =
            extension_callback_candidates(ctx, expr_id, receiver, name, args, known_arg_tys);
        if extensions.iter().any(fits) {
            return CallCandidates::Extensions(extensions);
        }
    }
    let rejected = mapped(constructors.rejected);
    if rejected.iter().any(fits) || available.is_empty() {
        return CallCandidates::Functions(rejected);
    }
    CallCandidates::Functions(available)
}

/// The extension `name` as a candidate of the call `expr_id` on `receiver`,
/// its parameters in the order of `args`, when the shape of `args` can call
/// it.
pub fn extension_by_shape<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    args: &[ExprId<'db>],
    name: &vlie_inference_overload_applicability::receiver_reachability::Reached<'db>,
) -> Option<Candidate<'db>> {
    if vlie_inference_type_attribution::invocation_types::is_lexical_function_value(ctx, name)
        && let Some(InferTy::Resolved(value)) =
            vlie_inference_candidate_preparation::candidate_preparation::value_callee_type(
                ctx, expr_id, name,
            )
        && (value.nullability(ctx.db) == Nullability::Nullable
            || vlie_inference_member_attribution::function_receiver_calls::receiver_function_params(
                ctx, value, receiver,
            )
            .is_none())
    {
        return None;
    }
    let candidate = Candidate {
        called_on: Some(receiver),
        ..vlie_inference_candidate_preparation::extension_candidate::candidate(ctx, expr_id, name)?
    };
    candidate_by_shape(ctx, expr_id, args, candidate)
}

/// The extension candidates used to schedule a receiver call's callbacks,
/// with the same argument mapping for expected types and disagreements.
/// Per the Kotlin Language Specification ("Overload resolution -> Call with
/// an explicit receiver" / "Scope tower"), walks scopes outward until a scope
/// has at least one extension whose mapped parameters are potentially
/// applicable to `args` (and accept already-typed plain arguments in
/// `known_arg_tys` when any scope does), so an inapplicable explicitly
/// imported extension does not hide a star- or default-imported one.
pub fn extension_callback_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Vec<Candidate<'db>> {
    let map = |name: &vlie_inference_overload_applicability::receiver_reachability::Reached<
        'db,
    >| { extension_by_shape(ctx, expr_id, receiver, args, name) };
    let has_known = known_arg_tys.iter().any(Option::is_some);
    let in_scope = |accepts: &dyn Fn(
        &vlie_inference_overload_applicability::receiver_reachability::Reached<'db>,
    ) -> bool| {
        crate::qualified_call_candidates::extensions_in_scope_matching(
            ctx,
            expr_id,
            method_name,
            receiver,
            accepts,
        )
    };
    let fits =
        |name: &vlie_inference_overload_applicability::receiver_reachability::Reached<'db>| {
            map(name).is_some_and(|candidate| {
                !has_known || candidate_fits_known_args(ctx, &candidate, args, known_arg_tys)
            })
        };
    let names =
        vlie_inference_candidate_mapping::kotlin_call_priority::by_priority(ctx, &fits, &in_scope);
    let candidates: Vec<Candidate<'db>> = names.iter().filter_map(map).collect();
    if !candidates.is_empty() || !has_known {
        return candidates;
    }
    vlie_inference_candidate_mapping::kotlin_call_priority::by_priority(
        ctx,
        &|name| map(name).is_some(),
        &in_scope,
    )
    .iter()
    .filter_map(map)
    .collect()
}

/// Filters `candidates` to those potentially applicable to `args`, then
/// narrows by already-typed plain arguments when at least one candidate fits.
pub fn filter_signature_candidates<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    let potential: Vec<Candidate<'db>> = candidates
        .iter()
        .filter(|c| potentially_applicable(ctx, c, args))
        .cloned()
        .collect();
    // A sole declaration still supplies contextual inputs to a rejected
    // function literal. Applicability is decided separately from recovery.
    if potential.is_empty() && candidates.len() == 1 {
        return candidates;
    }
    narrow_by_known_args(ctx, args, known_arg_tys, potential)
}

/// The [`receiver_member_candidates`] that the body under inference can
/// access through `receiver`, and those it can't. The latter give way to a
/// property, to an extension and to a declaration further out.
pub fn members_by_access<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> (Vec<Candidate<'db>>, Vec<Candidate<'db>>) {
    // A type parameter or an intersection has the members of several classes.
    let classes: Vec<TypeId<'db>> =
        vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver)
            .into_iter()
            .filter_map(|class| match class.kind(ctx.db) {
                TypeKind::Applied { base, .. } => Some(*base),
                _ => None,
            })
            .collect();
    receiver_member_candidates(ctx, expr_id, receiver, method_name, args)
        .into_iter()
        .partition(|member| {
            classes
                .iter()
                .any(|&class| vlie_inference_member_attribution::member_access_and_type_resolution::reaches_candidate(ctx, class, member))
        })
}

/// Keeps only candidates whose concrete non-generic parameters accept the
/// already-typed plain arguments in `known_arg_tys`, falling back to
/// `candidates` unchanged if none fit or no plain arguments are known yet.
pub fn narrow_by_known_args<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
    candidates: Vec<Candidate<'db>>,
) -> Vec<Candidate<'db>> {
    if candidates.len() <= 1 || known_arg_tys.iter().all(Option::is_none) {
        return candidates;
    }
    let fitting: Vec<Candidate<'db>> = candidates
        .iter()
        .filter(|c| candidate_fits_known_args(ctx, c, args, known_arg_tys))
        .cloned()
        .collect();
    if fitting.is_empty() {
        candidates
    } else {
        fitting
    }
}

/// Partial completion of a Kotlin candidate: instantiate its type parameters
/// from the bounds accumulated so far (ordinary arguments, joined nested
/// calls, attributed atoms, and target) in K2's `UntilFirstLambda` completion
/// mode:
/// each variable's type, or `None` for one left to the callbacks, whose
/// parameter types identify the needed inputs. A Java call types no argument
/// against a candidate before selection and has no such phase (ADR-0707).
///
/// Variables with no proper call-site bound stay open, and a variable that is
/// exclusively a callback output bounded only by a non-function upper bound
/// stays open so the callback body can still narrow it.
pub fn partial_instantiation<'db>(
    ctx: &InferenceContext<'db>,
    problem: &vlie_inference_overload_applicability::call_constraints::Problem<'db>,
    return_type: Type<'db>,
    callbacks: &[Callback<'db>],
    joined: &[vlie_inference_context::state::Joined<'db>],
) -> PartialInstantiation<'db> {
    let owner = problem.owner;
    let count = problem.declared_bounds.len();
    // Each callback's input and output variables: those its function type
    // takes as parameters, and those its result mentions.
    let vars_of = |t: Type<'db>| -> Vec<usize> {
        (0..count)
            .filter(|&i| t.mentions_type_param(ctx.db, owner, u16::try_from(i).unwrap_or(u16::MAX)))
            .collect()
    };
    let shapes: Vec<(Vec<usize>, Vec<usize>)> = callbacks
        .iter()
        .map(|c| {
            let inputs = if c.has_inputs {
                c.input_types(ctx).into_iter().flat_map(&vars_of).collect()
            } else {
                Vec::new()
            };
            let outputs = crate::qualified_call_candidates::callback_return_type(ctx, c.param)
                .map(vars_of)
                .unwrap_or_default();
            (inputs, outputs)
        })
        .collect();
    let postponed_outputs: Vec<u16> = (0..count)
        .filter(|i| {
            let input = shapes.iter().any(|(inputs, _)| inputs.contains(i));
            let output = shapes.iter().any(|(_, outputs)| outputs.contains(i));
            output && !input
        })
        .filter_map(|i| u16::try_from(i).ok())
        .collect();
    let sol = vlie_inference_overload_applicability::call_constraints::solve_until_first_lambda(
        ctx,
        problem,
        joined,
        return_type,
        &postponed_outputs,
    );
    let mut types = sol.types;
    let mut input_fixations = Vec::new();
    let mut input_aliases = Vec::new();
    // Elvis contextualizes its nullable left branch with `Unit?`. The
    // nested callable result can use this proper upper bound even while
    // its input variables remain open, without performing Unit coercion
    // or fixing the enclosing result to the nullable bound.
    if !sol.inconsistent
        && let Some((result, target)) = problem.return_target
        && target.nullability(ctx.db) == Nullability::Nullable
        && target.is_bare(ctx.db, vlie_salsa::WellKnownType::KotlinUnit)
        && let TypeKind::TypeParam {
            owner: result_owner,
            index,
        } = *result.kind(ctx.db)
        && result_owner == owner
        && postponed_outputs.contains(&index)
        && let Some(slot) = types.get_mut(usize::from(index))
        && slot.is_none_or(|ty| type_is_unsolved(ctx, ty))
    {
        *slot = Some(target);
    }
    if let Some(call) = problem.call
        && !sol.inconsistent
        && !sol.unsettled
    {
        // A callback that returns another lambda needs the shape of that
        // lambda's expected function type even if its enclosing variables
        // are not proper yet. Preserve these variables in the function
        // upper bound rather than substituting an unconstrained result.
        for &index in &postponed_outputs {
            if types.get(usize::from(index)).is_none_or(Option::is_some) {
                continue;
            }
            let root = ctx.pcla.variable(call, index);
            // A non-null Unit upper bound requires the lambda's Unit
            // coercion, even when the result type variable is still open.
            // Publish that target before walking the callback so nested
            // calls in value position also receive it.
            let unit = |ty: Type<'db>| {
                ty.nullability(ctx.db) == Nullability::NotNull
                    && vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ty)
            };
            let literal_output = callbacks
                .iter()
                .zip(&shapes)
                .any(|(callback, (_, outputs))| {
                    outputs.contains(&usize::from(index))
                        && matches!(ctx.bwsm.body.exprs[callback.arg], Expr::Lambda { .. })
                });
            if problem
                .declared_bounds
                .get(usize::from(index))
                .is_some_and(|bounds| bounds.iter().copied().any(unit))
                || literal_output
                    && (problem.return_target.is_some_and(|(result, target)| {
                        unit(target)
                            && matches!(result.kind(ctx.db), TypeKind::TypeParam {
                        owner: result_owner, index: result_index,
                    } if *result_owner == owner && *result_index == index)
                    }) || sol.pcla_bounds.iter().any(|(id, bound)| {
                        *id == root
                            && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                            && unit(bound.ty)
                    }))
            {
                if let Some(slot) = types.get_mut(usize::from(index)) {
                    *slot = Some(ctx.unit_type());
                }
                continue;
            }
            let mut functions = sol.pcla_bounds.iter().filter_map(|(id, bound)| {
                (*id == root
                    && matches!(bound.kind, BoundKind::Upper | BoundKind::Equal)
                    && matches!(bound.ty.kind(ctx.db), TypeKind::Function { .. })
                    && only_enclosing_variables(ctx, call, bound.ty))
                .then_some(bound.ty)
            });
            if let Some(function) = functions.next()
                && functions.all(|other| other == function)
                && let Some(slot) = types.get_mut(usize::from(index))
            {
                *slot = Some(function);
            }
        }
        // A bare callback input can depend on an already constrained body
        // variable through a shallow lower/equality relation. A nominal
        // input does not require fixing its own type arguments for lookup.
        let mut shallow_adj: Option<FxHashMap<InferVarId, Vec<InferVarId>>> = None;
        for callback in callbacks.iter().filter(|c| c.has_inputs) {
            if ctx.in_progress.expr_tys.get(callback.arg).is_some() {
                continue;
            }
            for input in callback.input_types(ctx) {
                let TypeKind::TypeParam {
                    owner: input_owner,
                    index,
                } = *input.kind(ctx.db)
                else {
                    continue;
                };
                if input_owner != owner {
                    continue;
                }
                let root = ctx.pcla.variable(call, index);
                if let Some(compound) = open_compound_input(ctx, call, &sol.pcla_bounds, root) {
                    if let Some(slot) = types.get_mut(usize::from(index)) {
                        *slot = Some(compound);
                    }
                    continue;
                }
                let adj = shallow_adj
                    .get_or_insert_with(|| build_shallow_input_adjacency(ctx.db, &sol.pcla_bounds));
                let dependencies = shallow_input_dependencies(adj, root);
                let enclosing: Vec<_> = dependencies
                    .iter()
                    .copied()
                    .filter(|&id| {
                        ctx.pcla.local_call(id).map_or_else(
                            || ctx.pcla.ancestor_variable(id),
                            |outer| outer != call && ctx.encloses(outer, call),
                        )
                    })
                    .collect();
                let Some(target) = types.get_mut(usize::from(index)) else {
                    continue;
                };
                if let Some(ty) = *target {
                    for &id in &enclosing {
                        if ctx.pcla.callback_input_type(ctx.db, id) == Some((ty, true))
                            && !input_fixations.contains(&(callback.arg, id, ty))
                        {
                            input_fixations.push((callback.arg, id, ty));
                        }
                    }
                    // If the sole enclosing lower dependency has only an
                    // upper-grounded representative, the input retains that
                    // variable. Other ordinary lower bounds can establish
                    // an independent input type and prevent this alias.
                    if let [id] = enclosing.as_slice()
                        && ctx.pcla.callback_input_type(ctx.db, *id) == Some((ty, false))
                        && !sol.pcla_bounds.iter().any(|(id, bound)| {
                            dependencies.contains(id)
                                && ctx.pcla.local_call(*id) == Some(call)
                                && matches!(bound.kind, BoundKind::Lower | BoundKind::Equal)
                                && !matches!(
                                    bound.ty.kind(ctx.db),
                                    TypeKind::InferVar {
                                        flavour: InferVarFlavour::BuilderReceiver,
                                        ..
                                    }
                                )
                        })
                    {
                        let alias = CallbackInputAlias {
                            arg: callback.arg,
                            index,
                            variable: *id,
                            representative: ty,
                        };
                        if !input_aliases.contains(&alias) {
                            input_aliases.push(alias);
                        }
                    }
                } else if let [id] = enclosing.as_slice() {
                    // The single open body variable is already the input's
                    // informative bound. Keep that value visible to the
                    // callback so forwarding it contributes ordinary bounds
                    // to the enclosing candidate, even without member scope.
                    *target = Some(Type::new(
                        ctx.db,
                        TypeKind::InferVar {
                            id: *id,
                            flavour: InferVarFlavour::BuilderReceiver,
                        },
                        Nullability::NotNull,
                    ));
                }
            }
        }
    }
    PartialInstantiation {
        types,
        input_fixations,
        input_aliases,
    }
}

/// The [`receiver_member_candidates`] that the body under inference can
/// access through `receiver`.
pub(crate) fn reachable_members<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
) -> Vec<Candidate<'db>> {
    members_by_access(ctx, expr_id, receiver, method_name, args).0
}

/// Mapped member and extension candidates for a call on a receiver of the type
/// `recv`: accessible members, then extensions, then inaccessible members.
/// Classifier and constructor lookup takes place before this receiver walk.
pub fn receiver_call_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    recv: Type<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> CallCandidates<'db> {
    let (members, inaccessible) = members_by_access(ctx, expr_id, recv, method_name, args);
    let applies = |candidate: &Candidate<'db>| potentially_applicable(ctx, candidate, args);
    let priority = shape_priority(ctx, &members, args, known_arg_tys);
    if priority == Some(Priority::Ordinary) {
        return CallCandidates::Functions(members);
    }
    let recovers = members.is_empty() && inaccessible.iter().any(applies);
    let has_callback = args.iter().any(|&arg| {
        vlie_inference_receiver_lookup::call_site::is_callback_argument(ctx, arg)
            || ctx.kotlin_suspended.contains_key(&arg)
            || ctx.nested_calls.contains_key(&arg)
            || matches!(ctx.bwsm.body.exprs[arg], Expr::Call { .. })
    });
    if !vlie_inference_context::utils::is_java(ctx) && (has_callback || recovers) {
        let extensions =
            extension_callback_candidates(ctx, expr_id, recv, method_name, args, known_arg_tys);
        let extension_priority = shape_priority(ctx, &extensions, args, known_arg_tys);
        let answers = match priority {
            Some(_) => extension_priority == Some(Priority::Ordinary),
            None => {
                extension_priority.is_some()
                    || shape_priority(ctx, &members, args, &[]).is_none() && !extensions.is_empty()
            }
        };
        if answers {
            return if has_callback {
                CallCandidates::Extensions(extensions)
            } else {
                // An extension says nothing about plain arguments before
                // its receiver's type is inferred together with theirs.
                CallCandidates::Functions(Vec::new())
            };
        }
        if shape_priority(ctx, &members, args, &[]).is_some() {
            return CallCandidates::Functions(members);
        }
        let mut java_applicable: Vec<Candidate<'db>> = Vec::new();
        let mut seen_members: FxHashSet<(TypeId<'db>, u32)> = FxHashSet::default();
        for class in vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, recv) {
            if let Some(java) =
                vlie_inference_candidate_preparation::mapped_member_projection::java_receiver(
                    ctx,
                    class,
                    method_name,
                )
            {
                for candidate in receiver_member_candidates(ctx, expr_id, java, method_name, args) {
                    if potentially_applicable(ctx, &candidate, args) {
                        let is_new = match candidate.name {
                            ResolvedName::Member {
                                owner,
                                member_index,
                            } => seen_members.insert((owner, member_index)),
                            _ => !java_applicable
                                .iter()
                                .any(|existing| existing.name == candidate.name),
                        };
                        if is_new {
                            java_applicable.push(candidate);
                        }
                    }
                }
            }
        }
        if !java_applicable.is_empty() {
            return CallCandidates::Functions(java_applicable);
        }
    }
    if recovers {
        CallCandidates::Inaccessible(inaccessible)
    } else {
        CallCandidates::Functions(members)
    }
}

/// The priority of those `candidates` that take the shape of `args` and its
/// already-typed plain arguments, `None` when none does.
pub fn shape_priority<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[Candidate<'db>],
    args: &[ExprId<'db>],
    known_arg_tys: &[Option<Type<'db>>],
) -> Option<Priority> {
    let mut low = None;
    let has_known = known_arg_tys.iter().any(Option::is_some);
    for candidate in candidates {
        if potentially_applicable(ctx, candidate, args)
            && (!has_known || candidate_fits_known_args(ctx, candidate, args, known_arg_tys))
        {
            if !vlie_inference_candidate_mapping::kotlin_call_priority::has_low_priority(
                ctx,
                &candidate.name,
            ) {
                return Some(Priority::Ordinary);
            }
            low = Some(Priority::Low);
        }
    }
    low
}
