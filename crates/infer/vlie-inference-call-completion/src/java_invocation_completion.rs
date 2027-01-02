// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completes Java generic invocations against deferred argument and target constraints.

use vlie_hir_queries::{Expr, ExprId};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{JoinedKind, JoinedLambda, JoinedReference, NestedCall};

use vlie_inference_candidate_mapping::java_argument_mapping::Arguments;
use vlie_inference_candidate_mapping::java_argument_mapping::applies_unchecked;
use vlie_inference_candidate_mapping::java_argument_mapping::apply_attribution;
use vlie_inference_candidate_mapping::java_argument_mapping::complete_unchecked_nested_calls;
use vlie_inference_candidate_mapping::java_argument_mapping::owner_of;
use vlie_inference_candidate_mapping::java_argument_mapping::raw_generic_constructor_reference;
use vlie_inference_candidate_mapping::java_argument_mapping::record_split_arguments;
use vlie_inference_candidate_mapping::java_argument_mapping::type_method_ref;
use vlie_inference_candidate_mapping::java_argument_mapping::waiting_arguments;
/// Schedules the Java invocation `expr_id` in the walk: its outer instance
/// and receiver, each a standalone expression (JLS 15.12, 8.8.7.1), then each
/// argument with no target, then the invocation itself. No argument is typed
/// against a candidate's parameter before one is chosen (JLS 15.12.2.2): an
/// implicitly typed lambda's body waits for the check phase, and a nested
/// generic invocation keeps its inference context open for this one.
use vlie_inference_functional::functional_applicability::AttributionMode;
use vlie_inference_functional::java_poly_arguments::is_poly;
use vlie_inference_functional::java_poly_arguments::mark_if_unchecked;
use vlie_inference_receiver_lookup::java_invocation_parts::Added;
use vlie_inference_receiver_lookup::java_invocation_parts::Inferred;
use vlie_inference_receiver_lookup::java_invocation_parts::Owner;
use vlie_inference_receiver_lookup::java_invocation_parts::mark_invocation_unchecked;
use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
use vlie_inference_receiver_lookup::java_invocation_parts::unknown_where;
use vlie_inference_type_attribution::java_postponed_arguments::Waiting;
use vlie_inference_type_attribution::java_postponed_arguments::variables_in;

/// The check phase of a Java invocation of a generic method (JLS 18.5.2):
/// each implicitly typed lambda and inexact method reference among its
/// arguments, and among those of every nested invocation whose context
/// joined it, an argument's or a joined lambda's result, is attributed once
/// its input variables are resolved, in the order the input and output
/// variables of the whole inference context give (JLS 18.5.2.2): of those
/// whose inputs are resolved, one whose inputs reach no other waiting
/// argument's outputs through the bounds goes first, and in a cycle the
/// first goes. Its inputs keep the instantiation it was attributed with, and
/// its results join the bound set. `problem` builds the invocation's own
/// problem in full mode from its pairs and fixed variables, its target
/// included.
fn attribute_in_order<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    owner: TypeId<'db>,
    count: usize,
    arguments: &mut Arguments<'db>,
    attribution: AttributionMode,
    problem: &dyn Fn(
        &Arguments<'db>,
    ) -> vlie_inference_overload_applicability::call_constraints::Problem<'db>,
) {
    let db = ctx.db;
    // Each argument is attributed once, whatever its attribution added.
    let mut handled: rustc_hash::FxHashSet<ExprId<'db>> = rustc_hash::FxHashSet::default();
    loop {
        let waiting: Vec<Waiting<'db>> = waiting_arguments(arguments)
            .into_iter()
            .filter(|w| !handled.contains(&w.arg))
            .collect();
        if waiting.is_empty() {
            return;
        }
        // Each argument is speculative work a newer revision makes moot.
        db.unwind_if_revision_cancelled();
        let sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
            ctx,
            &problem(arguments),
            &arguments.joined,
            vlie_inference_overload_applicability::call_constraints::Retry::Never,
        );
        if sol.unsettled {
            return;
        }
        if !sol.nested_unchecked.is_empty()
            && complete_unchecked_nested_calls::<Walk>(ctx, arguments, &sol.nested_unchecked)
        {
            continue;
        }
        let owners: Vec<Owner<'db>> = waiting
            .iter()
            .map(|w| owner_of(db, arguments, w, owner, count, &sol))
            .collect();
        let inputs: Vec<Vec<u16>> = owners
            .iter()
            .map(|o| variables_in(ctx, o.owner, o.count, o.formal, true))
            .collect();
        let outputs: Vec<Vec<u16>> = owners
            .iter()
            .map(|o| variables_in(ctx, o.owner, o.count, o.formal, false))
            .collect();
        let ready: Vec<usize> = (0..waiting.len())
            .filter(|&i| {
                inputs[i].iter().all(|&v| {
                    owners[i]
                        .solved
                        .get(usize::from(v))
                        .copied()
                        .flatten()
                        .is_some()
                })
            })
            .collect();
        let decided: Vec<bool> = (0..waiting.len())
            .map(|i| {
                (0..waiting.len()).any(|j| {
                    j != i
                        && inputs[i].iter().any(|&input| {
                            outputs[j].iter().any(|&output| {
                                sol.influence
                                    .reaches((owners[i].call, input), (owners[j].call, output))
                            })
                        })
                })
            })
            .collect();
        // In a cycle, where each waiting argument's inputs reach another's
        // outputs, the first goes, its inputs resolved whatever informed them
        // (JLS 18.5.2.2), as javac picks the first of a strongly connected
        // component. Outside a cycle, return when an input variable is blind
        // rather than substituting its default resolution from `o.resolved`
        // (which would turn an unresolved argument's variable into `Object`
        // and cause cascading member-not-found errors).
        let self_cyclic = |i: usize| {
            inputs[i].iter().any(|&input| {
                outputs[i].iter().any(|&output| {
                    sol.influence
                        .reaches((owners[i].call, input), (owners[i].call, output))
                })
            })
        };
        let cycle = decided.iter().all(|&d| d);
        let (next, use_resolved) = if cycle {
            (0, true)
        } else if let Some(&next) = ready
            .iter()
            .find(|&&i| inputs[i].is_empty() && !decided[i])
            .or_else(|| ready.iter().find(|&&i| !decided[i]))
            .or_else(|| ready.first())
        {
            (next, false)
        } else if let Some(next) = (0..waiting.len()).find(|&i| !decided[i] && self_cyclic(i))
            && arguments.standalone_known(ctx, owners[next].owner)
        {
            (next, true)
        } else {
            return;
        };
        let w = &waiting[next];
        let o = &owners[next];
        if use_resolved
            && !inputs[next]
                .iter()
                .all(|&v| o.resolved.get(usize::from(v)).copied().flatten().is_some())
        {
            return;
        }
        let instantiation = if use_resolved { &o.resolved } else { &o.solved };
        let subst: Vec<Type<'db>> = (0..o.count)
            .map(|i| {
                let index = u16::try_from(i).unwrap_or(u16::MAX);
                match instantiation.get(i).copied().flatten() {
                    Some(t) if inputs[next].contains(&index) => t,
                    _ => placeholder(db, o.owner, index),
                }
            })
            .collect();
        let target =
            vlie_inference_context::utils::substitute_type_params(ctx, o.owner, o.formal, &subst);
        let open = target.mentions_type_param_of(db, o.owner);
        let fixed: Vec<(u16, Type<'db>)> = inputs[next]
            .iter()
            .filter_map(|&v| Some((v, instantiation.get(usize::from(v)).copied().flatten()?)))
            .collect();
        let added = attribute_waiting::<Walk>(ctx, w.arg, target, open, o.owner, attribution);
        let (path, pair, arg) = (w.path.clone(), w.pair, w.arg);
        handled.insert(arg);
        apply_attribution(arguments, &path, pair, arg, added, fixed);
    }
}

/// Attributes the waiting argument `arg` against `target`, its formal with
/// its input variables resolved; `open` when `target`'s result still names
/// the callee's variables, which `owner` owns.
fn attribute_waiting<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    arg: ExprId<'db>,
    target: Type<'db>,
    open: bool,
    owner: TypeId<'db>,
    attribution: AttributionMode,
) -> Added<'db> {
    match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda { body, .. } => {
            let body = *body;
            if !crate::invocation_and_lambda_attribution::attribute_java_lambda_once::<Walk>(
                ctx, arg, target, open,
            ) {
                return Added::Nothing;
            }
            let results = vlie_inference_functional::functional_applicability::lambda_results(
                ctx,
                body,
                attribution,
            );
            Added::Joined(JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: results.unwrap_or_default(),
            }))
        }
        Expr::MethodRef { .. } => {
            let ty = type_method_ref::<Walk>(ctx, arg, target);
            if let Some(created) = raw_generic_constructor_reference(ctx, arg, target) {
                return Added::Joined(JoinedKind::Lambda(JoinedLambda {
                    params: None,
                    results: vec![vlie_inference_context::state::LambdaResult::Call(Box::new(
                        created,
                    ))],
                }));
            }
            if let Some(method) = ctx.nested_method_refs.get(&arg) {
                return Added::Joined(JoinedKind::MethodRef(JoinedReference::Generic(
                    method.clone(),
                )));
            }
            match ty {
                Some(t) if !t.has_error(ctx.db) && !t.mentions_type_param_of(ctx.db, owner) => {
                    match t.kind(ctx.db) {
                        TypeKind::Function { params, ret, .. } => {
                            Added::Joined(JoinedKind::MethodRef(JoinedReference::Signature {
                                params: params.clone(),
                                ret: *ret,
                            }))
                        }
                        _ if t == target => Added::Type(t),
                        _ => Added::Nothing,
                    }
                }
                _ => Added::Nothing,
            }
        }
        _ => Added::Nothing,
    }
}

/// Checks the argument expression `leaf` of the invocation `call` against
/// `formal`, its instantiated formal parameter; `generic` when the declared
/// formal names the callee's own type variables, so a lambda's fault there
/// is the invocation's inference failure (javac's
/// `infer.no.conforming.assignment.exists`).
pub fn check_against_formal<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    leaf: ExprId<'db>,
    formal: Type<'db>,
    generic: bool,
) {
    let proper = !formal.has_error(ctx.db)
        && !vlie_inference_context::utils::type_contains_any_postponed(ctx, formal);
    if ctx.record_lowering_facts && proper {
        let entry = ctx.call_arg_targets.entry(call).or_default();
        if let Some((_, existing)) = entry.iter_mut().find(|(e, _)| *e == leaf) {
            *existing = formal;
        } else {
            entry.push((leaf, formal));
        }
    }
    match &ctx.bwsm.body.exprs[leaf] {
        Expr::Lambda { .. } => finish_lambda::<Walk>(ctx, call, leaf, formal, generic),
        Expr::MethodRef { .. } if proper => {
            type_method_ref::<Walk>(ctx, leaf, formal);
            if !ctx.propagated_invocations.contains(&call)
                && let Some((_, ret)) = vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(formal, ctx)
                && !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret)
                && let Some(own) =
                    vlie_inference_overload_applicability::callable_reference_signatures::exact_method_ref_function_type(ctx, leaf)
                && let TypeKind::Function { ret: mref_ret, .. } = own.kind(ctx.db)
                && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(ctx, *mref_ret, ret)
            {
                mark_invocation_unchecked(ctx, call);
            }
        }
        _ if proper && is_poly(ctx, leaf) => {
            // The type the check gives the argument, read even where a capture
            // of the formal's keeps it from being recorded (ADR-0541).
            if let Some(ty) = vlie_inference_invocation_checks::receiver_and_constructor_selection::retype_and_record_poly_argument::<Walk>(
                ctx, leaf, formal,
            ) {
                mark_if_unchecked(ctx, call, leaf, ty, formal);
            }
        }
        _ if proper => {
            // A standalone argument can require an unchecked conversion to
            // a formal instantiated by the enclosing target (JLS 18.5.2.1).
            // Its selection saw only the open formal, not this instantiation.
            if let InferTy::Resolved(ty) = ctx.expr_ty(leaf) {
                mark_if_unchecked(ctx, call, leaf, ty, formal);
            }
        }
        _ => {}
    }
}

/// The end of the check phase of the Java invocation `call` of a generic
/// method, once its type arguments are `solved` (JLS 18.5.2, 15.12.2.6):
/// each argument is checked against its formal instantiated by them. A
/// lambda still waiting is attributed; an attributed one takes the
/// instantiated function type as its target, and each generic invocation
/// among its results is typed against that type's result; a method
/// reference and each nested invocation or diamond are typed against their
/// formal, so the types recorded for them are this inference's, never a
/// provisional one's (REQ-5831).
fn finish<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
    arguments: &Arguments<'db>,
    solved: &[Type<'db>],
    args: &[ExprId<'db>],
    attribution: AttributionMode,
) {
    let db = ctx.db;
    for (k, &leaf) in arguments.exprs.iter().enumerate() {
        let declared = arguments.formals[k];
        // A variable the joint solve resolved to the capture of this
        // argument's own return type is that capture, which no separate
        // typing of the argument can name: it meets the argument as `?`.
        let own_capture = |t: Type<'db>| {
            matches!(t.kind(db), TypeKind::Captured { site: vlie_type_model::CaptureSite::Argument(p), .. }
                if usize::from(*p) == k)
        };
        let declared = if ctx.nested_calls.contains_key(&leaf) {
            unknown_where(db, owner, declared, &|i| {
                solved.get(usize::from(i)).is_some_and(|t| own_capture(*t))
            })
        } else {
            declared
        };
        let formal =
            vlie_inference_context::utils::substitute_type_params(ctx, owner, declared, solved);
        let generic = declared.mentions_type_param_of(db, owner);
        check_against_formal::<Walk>(ctx, call, leaf, formal, generic);
        if attribution == AttributionMode::Recovery
            && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[leaf]
            && let Some(values) =
                vlie_inference_functional::functional_applicability::incompatible_lambda_return_values(
                    ctx, body,
                )
        {
            // A neither-compatible block still has individual return
            // expressions checked against the recovered callback result.
            if let Some(&target) = ctx.functional_targets.get(&leaf) {
                ctx.in_progress.record_expr(leaf, InferTy::Resolved(target));
            }
            if ctx.record_lowering_facts
                && let Some(&ret) = ctx.lambda_targets.get(&leaf)
                && !vlie_type_views::kotlin_view::is_unit(db, ctx.view, ret)
                && !ret.has_error(db)
            {
                for value in values {
                    ctx.in_progress.assignment_targets.insert(value, ret);
                }
            }
        }
    }
    record_split_arguments(ctx, arguments, args, |ctx, k| {
        Some(vlie_inference_context::utils::substitute_type_params(
            ctx,
            owner,
            arguments.formals[k],
            solved,
        ))
    });
}

/// The end of the check phase for the lambda `lambda`, an argument of
/// `call` whose instantiated formal is `formal`: an implicitly typed lambda
/// still waiting is attributed against it, its parameters keep the types it
/// was attributed with, and its target is the function type's result, which
/// each generic invocation among its results is typed against (JLS 15.27.3,
/// 18.5.2.2). An explicitly typed lambda keeps its declared parameters
/// (JLS 15.27.1). A result that converts to that result only by unchecked
/// conversion makes the invocation unchecked (JLS 15.12.2.6).
fn finish_lambda<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
    generic: bool,
) {
    let mut worklist = vec![(lambda, formal, generic)];
    while let Some((lambda, formal, generic)) = worklist.pop() {
        let Expr::Lambda {
            body, ref params, ..
        } = ctx.bwsm.body.exprs[lambda]
        else {
            continue;
        };
        let written_arity = params.len();
        if ctx.record_lowering_facts {
            ctx.intrinsic_signatures.remove(&lambda);
        }
        let Some((params, ret)) =
            vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(formal, ctx)
        else {
            continue;
        };
        let ret = vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
            ctx.db, ctx.view, ret,
        );
        let descriptor = |ctx: &InferenceContext<'db>, nullability| {
            Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: params.iter().map(|p| {
                        vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
                            ctx.db, ctx.view, *p,
                        )
                    }).collect(),
                    ret,
                    suspend: false,
                },
                nullability,
            )
        };
        // A rejected arity supplies no semantic result target. If the body
        // was already attributed as a standalone function, its contextual
        // descriptor is still observable in the rejected file. Keep the
        // selected descriptor independently of the unsuccessful conversion.
        if params.len() != written_arity {
            if ctx.record_lowering_facts
                && matches!(ctx.recorded_ty(lambda), InferTy::Resolved(ty)
                    if matches!(ty.kind(ctx.db), TypeKind::Function { .. }))
                && !formal.has_error(ctx.db)
                && !vlie_inference_context::utils::type_contains_any_postponed(ctx, formal)
            {
                let signature = descriptor(ctx, vlie_type_model::Nullability::Unknown);
                ctx.intrinsic_signatures.insert(lambda, signature);
            }
            continue;
        }
        let implicit =
            vlie_inference_receiver_lookup::callback_signatures::lambda_is_implicitly_typed(
                ctx, lambda,
            );
        if implicit {
            if params.iter().any(|p| p.has_error(ctx.db))
                && !ctx.attributed_lambdas.contains_key(&lambda)
            {
                continue;
            }
            if !crate::invocation_and_lambda_attribution::attribute_java_lambda_once::<Walk>(
                ctx, lambda, formal, false,
            ) {
                continue;
            }
        }
        let formal = vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
            ctx.db, ctx.view, formal,
        );
        ctx.lambda_targets.insert(lambda, ret);
        ctx.functional_targets.insert(lambda, formal);
        if ctx.record_lowering_facts {
            let fn_ty = descriptor(ctx, vlie_type_model::Nullability::NotNull);
            ctx.sam_conversions.insert(lambda, (fn_ty, formal));
        }
        if implicit {
            ctx.in_progress
                .record_expr(lambda, InferTy::Resolved(formal));
        } else if let InferTy::Resolved(ty) = ctx.recorded_ty(lambda) {
            // Explicit and zero-parameter lambdas have a native function type.
            // Keep their parameter types, but use the result the joint solve
            // established in place of the provisional body result.
            let ty = match ty.kind(ctx.db) {
                TypeKind::Function {
                    receiver,
                    params,
                    suspend,
                    ..
                } if !ret.has_error(ctx.db)
                    && !vlie_inference_context::utils::type_contains_any_postponed(ctx, ret) =>
                {
                    Type::new(
                        ctx.db,
                        TypeKind::Function {
                            receiver: *receiver,
                            params: params.clone(),
                            ret,
                            suspend: *suspend,
                        },
                        ty.nullability(ctx.db),
                    )
                }
                _ => ty,
            };
            let ty = vlie_inference_type_lookup::body_scope_type_lookup::project_callback_type(
                ctx.db, ctx.view, ty,
            );
            ctx.in_progress.record_expr(lambda, InferTy::Resolved(ty));
        }
        if generic {
            ctx.lambda_inference_sites.insert(lambda, call);
        }
        if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, ret)
            || ret.has_error(ctx.db)
            || vlie_inference_context::utils::type_contains_any_postponed(ctx, ret)
        {
            continue;
        }
        let results =
            vlie_inference_type_attribution::functional_targets::lambda_result_expressions(
                ctx, body,
            )
            .unwrap_or_default();
        let mut nested_lambdas = Vec::new();
        for result in results {
            ctx.invocation_lambda_results.insert(result, call);
            for leaf in vlie_inference_receiver_lookup::overload_inputs::result_leaves(ctx, result)
            {
                ctx.invocation_lambda_results.insert(leaf, call);
                // A result is in an assignment context whose target is the
                // function type's result (JLS 15.27.3): a lambda or method
                // reference there takes that type as its target, and a generic
                // invocation is typed against it.
                match &ctx.bwsm.body.exprs[leaf] {
                    Expr::Lambda { .. } => {
                        nested_lambdas.push((leaf, ret, false));
                        continue;
                    }
                    Expr::MethodRef { .. } => {
                        type_method_ref::<Walk>(ctx, leaf, ret);
                        if !ctx.propagated_invocations.contains(&call)
                            && let Some((_, inner_ret)) =
                                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(ret, ctx)
                            && !vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, inner_ret)
                            && let Some(own) =
                                vlie_inference_overload_applicability::callable_reference_signatures::exact_method_ref_function_type(
                                    ctx, leaf,
                                )
                            && let TypeKind::Function { ret: mref_ret, .. } = own.kind(ctx.db)
                            && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(
                                ctx, *mref_ret, inner_ret,
                            )
                        {
                            mark_invocation_unchecked(ctx, call);
                        }
                        continue;
                    }
                    _ => {}
                }
                if is_poly(ctx, leaf) {
                    if let Some(t) = vlie_inference_invocation_checks::receiver_and_constructor_selection::retype_and_record_poly_argument::<
                        Walk,
                    >(ctx, leaf, ret)
                        && !ctx.propagated_invocations.contains(&call)
                        && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(ctx, t, ret)
                    {
                        mark_invocation_unchecked(ctx, call);
                    }
                    continue;
                }
                if let InferTy::Resolved(t) = ctx.expr_ty(leaf)
                    && !ctx.propagated_invocations.contains(&call)
                    && vlie_inference_type_attribution::application_diagnostics::unchecked_conversion(ctx, t, ret)
                {
                    // A lambda argument's result that converts only via unchecked
                    // conversion makes the enclosing invocation unchecked
                    // (`J09017`, JLS §15.12.2.6) rather than reporting `J09011` on
                    // the result expression inside the lambda.
                    mark_invocation_unchecked(ctx, call);
                }
            }
            // A reference conditional or switch expression in the lambda's
            // assignment context has the type of its final target (JLS 15.25.3,
            // 15.28.1). Its earlier attribution could only see open variables.
            let poly_result = match ctx.bwsm.body.exprs[result] {
                Expr::If { .. } => {
                    vlie_inference_type_attribution::invocation_types::conditional_operand_types(
                        ctx, result,
                    )
                    .is_some()
                }
                Expr::Match {
                    is_expression: true,
                    ..
                } => true,
                _ => false,
            };
            if poly_result {
                ctx.in_progress.record_expr(result, InferTy::Resolved(ret));
            }
        }
        worklist.extend(nested_lambdas.into_iter().rev());
    }
}

/// The invocation type of the Java invocation `expr_id` of the generic method
/// `candidate`, with no explicit type arguments (JLS 18.5.2): its arguments,
/// typed `arg_types` before selection, meet the formals in one inference
/// context with the nested invocations whose context joined it and the
/// target; the check phase attributes what waited (`attribute_in_order`)
/// and `finish` types each argument against its instantiated formal. An
/// invocation in argument position with no proper target keeps its context
/// open for the enclosing one, with what still waits, and its type is no
/// answer until that one is inferred.
///
/// A diamond creation is such an invocation of its constructor, a generic
/// method over its class's type parameters (JLS 15.9.3): its failure is the
/// diamond's own, which its creation reports (J10001), and its class's type
/// arguments are recorded with its type.
///
/// `applicability` is what the call's diagnosis, when it ran before the
/// call's typing, found: a call it reported no method applies to is
/// inferred only to recover, and its inference failure isn't reported.
pub fn infer_generic_invocation<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    candidate: &vlie_inference_context::state::Candidate<'db>,
    arg_types: &[Type<'db>],
    args: &[ExprId<'db>],
    applicability: vlie_inference_context::state::Applicability,
) -> Option<Inferred<'db>> {
    vlie_inference_interface::counters::record_generic_call_site();
    let db = ctx.db;
    let is_ctor = candidate.method_name == vlie_item_tree::CONSTRUCTOR_NAME;
    let diamond = is_ctor
        && (matches!(
            ctx.bwsm.body.exprs[expr_id],
            Expr::New { diamond: true, .. }
        ) || matches!(
            ctx.bwsm.body.exprs[expr_id],
            Expr::NewAnonymous {
                anonymous_type_id, ..
            } if vlie_type_hierarchy::supertypes::is_diamond_anonymous(db, anonymous_type_id)
        ));
    let non_diamond_ctor = is_ctor && !diamond;
    let own = candidate.type_params.as_ref()?;
    let owner = own.owner;
    let count = own.names.len();
    let declared_bounds = own.bounds.clone();
    let params = candidate.params.clone();
    let ret = candidate.result.read(ctx);
    let recovering = applicability == vlie_inference_context::state::Applicability::NoneApplies;
    // A generic method whose callback is structurally inapplicable cannot
    // publish a valid invocation result or method type arguments
    // (JLS 15.12.2.1, 15.27.2). Keep typing the callback for recovery, but
    // do not publish an instantiation found without its result constraints.
    let incompatible_callback = recovering && !is_ctor && {
        let expanded = candidate
            .varargs
            .then(|| {
                vlie_inference_receiver_lookup::overload_inputs::expanded_params(
                    ctx,
                    &params,
                    args.len(),
                )
            })
            .flatten();
        !vlie_inference_candidate_preparation::candidate_diagnostics::callback_shapes_fit(
            ctx,
            candidate,
            expanded.as_deref().unwrap_or(&params),
            args,
        )
    };
    // If a poly argument itself failed structural applicability, javac
    // rejects it before checking its leaves against a candidate target.
    if incompatible_callback {
        let expanded = candidate
            .varargs
            .then(|| {
                vlie_inference_receiver_lookup::overload_inputs::expanded_params(
                    ctx,
                    &params,
                    args.len(),
                )
            })
            .flatten();
        let result_shapes =
            vlie_inference_overload_applicability::overload_selection::result_shapes(ctx, args);
        if !vlie_inference_overload_applicability::overload_selection::result_shapes_match(
            ctx,
            &result_shapes,
            expanded.as_deref().unwrap_or(&params),
            Some(owner),
        ) {
            ctx.in_progress.call_resolutions.remove(expr_id);
            let error = Type::new_error(db);
            // The poly expression has no attributed type. Its lambda bodies
            // can still be visited for basic source facts with unknown inputs.
            for (&arg, shapes) in args.iter().zip(&result_shapes) {
                if shapes.is_empty() {
                    continue;
                }
                ctx.in_progress.expr_tys.remove(arg);
                for shape in shapes {
                    let Some(leaf) = shape.literal else { continue };
                    let Expr::Lambda {
                        ref params, body, ..
                    } = ctx.bwsm.body.exprs[leaf]
                    else {
                        continue;
                    };
                    for &pat in params {
                        if let vlie_hir_queries::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
                        {
                            ctx.binding_types.insert(binding, InferTy::Resolved(error));
                        }
                    }
                    ctx.push_expected(vlie_inference_context::context::Expected::Unknown);
                    ctx.push_return_target(None);
                    crate::invocation_and_lambda_attribution::infer_lambda_body::<Walk>(
                        ctx, leaf, body,
                    );
                    ctx.pop_return_target();
                    ctx.pop_expected();
                    ctx.in_progress.expr_tys.remove(leaf);
                }
            }
            return Some(Inferred {
                ty: InferTy::Resolved(error),
                type_args: vec![error; count],
                denotable: vec![false; count],
            });
        }
    }
    let attribution = if incompatible_callback {
        AttributionMode::Recovery
    } else {
        AttributionMode::Normal
    };
    let mut arguments = Arguments::of(
        ctx,
        owner,
        &params,
        candidate.varargs,
        args,
        arg_types,
        attribution,
    );
    // A non-diamond constructor invocation is always standalone (JLS 15.9): its
    // constructor-level type parameters are inferred solely from its arguments,
    // never from an enclosing assignment or call target.
    let target = (!non_diamond_ctor)
        .then(|| {
            ctx.current_expected()
                .cloned()
                .map(|e| ctx.table.resolve_completely(e, None, db))
        })
        .flatten();
    if !diamond {
        vlie_inference_candidate_preparation::candidate_preparation::record_unchecked_inferred_args(
            ctx, expr_id, candidate, arg_types, args,
        );
    }
    // JLS 15.12: a generic method invocation is a poly expression only when
    // its declared return type mentions at least one of its own type
    // parameters (and it is not a non-diamond constructor creation). A generic
    // call returning a ground type such as `boolean` or `long` is standalone
    // and completes immediately so enclosing overload resolution sees its
    // concrete type directly (BUG-1014).
    let mode = if incompatible_callback
        || non_diamond_ctor
        || !ret.mentions_type_param_of(db, owner)
        || vlie_inference_receiver_lookup::call_site::invocation_is_unchecked(ctx, expr_id)
    {
        vlie_inference_constraints::CompletionMode::Full
    } else {
        vlie_inference_overload_applicability::call_constraints::completion_mode(
            ctx, expr_id, target,
        )
    };
    ctx.inferred_invocations.insert(expr_id);
    let problem = |arguments: &Arguments<'db>,
                   mode: vlie_inference_constraints::CompletionMode,
                   exceptions: vlie_inference_overload_applicability::call_constraints::Exceptions<'db>| {
        vlie_inference_overload_applicability::call_constraints::Problem {
            call: None,
            owner,
            declared_bounds: declared_bounds.clone(),
            pairs: arguments.pairs.clone(),
            return_target: target.map(|t| (ret, t)),
            recorded: Vec::new(),
            exact: arguments.exact.clone(),
            mode,
            exceptions,
        }
    };
    if mode == vlie_inference_constraints::CompletionMode::Full {
        let throws = candidate.throws.clone();
        attribute_in_order::<Walk>(
            ctx,
            owner,
            count,
            &mut arguments,
            attribution,
            &|arguments| {
                problem(
                    arguments,
                    vlie_inference_constraints::CompletionMode::Full,
                    vlie_inference_overload_applicability::call_constraints::Exceptions {
                        throws: throws.clone(),
                        callbacks: Vec::new(),
                    },
                )
            },
        );
    }
    let exceptions = vlie_inference_overload_applicability::call_constraints::Exceptions {
        throws: candidate.throws.clone(),
        callbacks: vlie_inference_overload_applicability::call_constraints::callback_exceptions(
            ctx, &params, args,
        ),
    };
    let mut mode = mode;
    let mut sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
        ctx,
        &problem(&arguments, mode, exceptions),
        &arguments.joined,
        vlie_inference_overload_applicability::call_constraints::retry_for(ctx, expr_id),
    );
    while !sol.nested_unchecked.is_empty() && !sol.unsettled {
        if !complete_unchecked_nested_calls::<Walk>(ctx, &mut arguments, &sol.nested_unchecked) {
            break;
        }
        let exceptions = vlie_inference_overload_applicability::call_constraints::Exceptions {
            throws: candidate.throws.clone(),
            callbacks: vlie_inference_overload_applicability::call_constraints::callback_exceptions(
                ctx, &params, args,
            ),
        };
        sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
            ctx,
            &problem(&arguments, mode, exceptions),
            &arguments.joined,
            vlie_inference_overload_applicability::call_constraints::retry_for(ctx, expr_id),
        );
    }
    if sol.unchecked_conversion && !ctx.propagated_invocations.contains(&expr_id) {
        mark_invocation_unchecked(ctx, expr_id);
        if mode == vlie_inference_constraints::CompletionMode::Applicability {
            // An invocation applicable only by unchecked conversion is no poly
            // expression (JLS §18.5.2.1): complete it in Full mode without a
            // target so its erased result meets the enclosing call.
            mode = vlie_inference_constraints::CompletionMode::Full;
            ctx.nested_calls.remove(&expr_id);
            let throws = candidate.throws.clone();
            attribute_in_order::<Walk>(
                ctx,
                owner,
                count,
                &mut arguments,
                AttributionMode::Normal,
                &|arguments| vlie_inference_overload_applicability::call_constraints::Problem {
                    call: None,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    return_target: None,
                    recorded: Vec::new(),
                    exact: arguments.exact.clone(),
                    mode: vlie_inference_constraints::CompletionMode::Full,
                    exceptions:
                        vlie_inference_overload_applicability::call_constraints::Exceptions {
                            throws: throws.clone(),
                            callbacks: Vec::new(),
                        },
                },
            );
            let exceptions = vlie_inference_overload_applicability::call_constraints::Exceptions {
                throws: candidate.throws.clone(),
                callbacks:
                    vlie_inference_overload_applicability::call_constraints::callback_exceptions(
                        ctx, &params, args,
                    ),
            };
            sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
                ctx,
                &vlie_inference_overload_applicability::call_constraints::Problem {
                    call: None,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    return_target: None,
                    recorded: Vec::new(),
                    exact: arguments.exact.clone(),
                    mode: vlie_inference_constraints::CompletionMode::Full,
                    exceptions,
                },
                &arguments.joined,
                vlie_inference_overload_applicability::call_constraints::Retry::WithoutTarget,
            );
            while !sol.nested_unchecked.is_empty() && !sol.unsettled {
                if !complete_unchecked_nested_calls::<Walk>(
                    ctx,
                    &mut arguments,
                    &sol.nested_unchecked,
                ) {
                    break;
                }
                let exceptions = vlie_inference_overload_applicability::call_constraints::Exceptions {
                    throws: candidate.throws.clone(),
                    callbacks: vlie_inference_overload_applicability::call_constraints::callback_exceptions(ctx, &params, args),
                };
                sol = vlie_inference_overload_applicability::call_constraints::solve_joint(
                    ctx,
                    &vlie_inference_overload_applicability::call_constraints::Problem {
                        call: None,
                        owner,
                        declared_bounds: declared_bounds.clone(),
                        pairs: arguments.pairs.clone(),
                        return_target: None,
                        recorded: Vec::new(),
                        exact: arguments.exact.clone(),
                        mode: vlie_inference_constraints::CompletionMode::Full,
                        exceptions,
                    },
                    &arguments.joined,
                    vlie_inference_overload_applicability::call_constraints::Retry::WithoutTarget,
                );
            }
        }
    }
    let first_bounds: Vec<Option<Type<'db>>> = declared_bounds
        .iter()
        .map(|bounds| bounds.first().copied())
        .collect();
    let mut solved = sol.types_or_error(db);
    vlie_inference_receiver_constraints::receiver_call_constraints::resolve_unchecked_unbounded(
        ctx,
        expr_id,
        owner,
        &sol.types,
        &first_bounds,
        &mut solved,
    );
    if sol.unsettled {
        vlie_inference_receiver_lookup::call_site::report_unsettled_inference(ctx, expr_id);
    }
    let known = arguments.standalone_known(ctx, owner);
    // What selection concluded from a context this call kept no longer
    // holds once the call is typed again.
    ctx.formal_fits
        .borrow_mut()
        .retain(|(arg, _, _), _| *arg != expr_id);
    if mode == vlie_inference_constraints::CompletionMode::Applicability {
        if !sol.inconsistent && known {
            ctx.nested_calls.insert(
                expr_id,
                NestedCall {
                    call: expr_id,
                    owner,
                    declared_bounds: declared_bounds.clone(),
                    pairs: arguments.pairs.clone(),
                    joined: arguments.joined.clone(),
                    ret,
                    throws: candidate.throws.clone(),
                    exact: arguments.exact.clone(),
                    recorded: Vec::new(),
                    pending: arguments.pending.clone(),
                },
            );
        } else {
            ctx.nested_calls.remove(&expr_id);
        }
    } else {
        // A call applicable only by an unchecked conversion is no poly
        // argument: its erased result, not its context, is what an enclosing
        // call meets (JLS 18.5.2.1).
        if vlie_inference_receiver_lookup::call_site::invocation_is_unchecked(ctx, expr_id) {
            ctx.nested_calls.remove(&expr_id);
        }
        if !sol.inconsistent {
            for &(nested_call, _) in &sol.nested {
                ctx.propagated_invocations.insert(nested_call);
            }
            // The arguments are checked against the instantiation that
            // keeps each argument's capture, which a lambda's input variables
            // were fixed to (REQ-5835).
            let checked: Vec<Type<'db>> = sol
                .inputs
                .iter()
                .zip(&solved)
                .map(|(input, solved)| input.unwrap_or(*solved))
                .collect();
            finish::<Walk>(ctx, expr_id, owner, &arguments, &checked, args, attribution);
        }
    }

    // J10002 and J10003; an argument javac reduces once its inputs are
    // resolved and finds not to fit is its argument mismatch, J11003, at the
    // invocation's argument list, whose range holds javac's compact form at
    // the argument too. A standalone argument whose type isn't known could
    // be what the contradiction is about, so a call with one reports nothing
    // (invariant 1). A call whose diagnosis already reported that no method
    // applies is inferred only to recover.
    let mismatched = sol.mismatched_argument.and_then(|pair| {
        let pair = usize::from(pair);
        Some((pair, arguments.argument_of_pair(pair)?))
    });
    if sol.inconsistent && known && !diamond && !recovering {
        match mismatched {
            Some((pair, k)) if !sol.violates_declared_bound => {
                let want_ty = arguments
                    .formals
                    .get(pair)
                    .copied()
                    .or_else(|| params.get(k).copied());
                if let Some(want_ty) = want_ty
                    && !want_ty.has_error(ctx.db)
                {
                    let printer = ctx.type_printer();
                    let want = printer.display_type(want_ty);
                    // A lambda or method reference waited for the check phase,
                    // which typed it against its formal: that type is what failed.
                    let attributed = args.get(k).and_then(|&a| match ctx.expr_ty(a) {
                        InferTy::Resolved(t) => Some(t),
                        _ => None,
                    });
                    let got = arg_types
                        .get(k)
                        .copied()
                        .into_iter()
                        .chain(attributed)
                        .find(|t| !t.has_error(ctx.db))
                        .map(|t| printer.display_type(t))
                        .unwrap_or_else(|| "its function type".to_string());
                    let range = match &ctx.bwsm.body.exprs[expr_id] {
                        Expr::New { .. } | Expr::NewAnonymous { .. } => {
                            ctx.creation_head_range(expr_id)
                        }
                        _ => ctx.invocation_range(expr_id),
                    };
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::ArgumentTypeMismatch,
                            range,
                            [
                                smol_str::SmolStr::new((k + 1).to_string()),
                                candidate.method_name.clone(),
                                smol_str::SmolStr::new(want),
                                smol_str::SmolStr::new(got),
                            ],
                        ));
                }
            }
            _ => vlie_inference_receiver_constraints::receiver_call_constraints::report_inference_failure(
                ctx,
                expr_id,
                sol.violates_declared_bound,
            ),
        }
    }
    // A target whose constraint reduced but whose bounds contradict the
    // arguments' is the invocation's inference failure (JLS 18.5.2.1), javac's
    // `incompatible.bounds`, reported here once: the invocation has no type
    // for the assignment to check again (REQ-2464). An invocation applicable
    // only by an unchecked conversion meets its target with its erased
    // result (JLS 18.5.2.1), and javac infers a method whose type parameter
    // has an erroneous bound without its target; the assignment checks the
    // result of either.
    let target_contradicted = sol.target_contradicted
        && known
        && !diamond
        && target.is_some_and(|t| !t.has_error(ctx.db))
        && !applies_unchecked(ctx, expr_id, owner, &arguments, &declared_bounds, &solved)
        && !declared_bounds.iter().any(|b| {
            vlie_type_hierarchy::declared_bounds::bound_is_erroneous(db, ctx.view, owner, b)
        });
    if target_contradicted && !recovering {
        vlie_inference_receiver_constraints::receiver_call_constraints::report_target_contradiction(
            ctx, expr_id,
        );
    }
    // Only a call inferred whole records its type arguments; one whose
    // context stays open is typed again when the enclosing call is.
    if !sol.inconsistent
        && mode != vlie_inference_constraints::CompletionMode::Applicability
        && !diamond
        && !incompatible_callback
    {
        let recorded = solved
            .iter()
            .map(|&ty| {
                vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
                    db, ctx.view, ty,
                )
            })
            .collect();
        ctx.in_progress
            .method_type_args
            .insert(expr_id, (owner, recorded));
    }
    let error = InferTy::Resolved(Type::new_error(db));
    let result = vlie_inference_context::utils::substitute_type_params(ctx, owner, ret, &solved);
    let recovered_signature = incompatible_callback
        && arguments.exprs.iter().any(|&leaf| {
            let Expr::Lambda { params, body, .. } = &ctx.bwsm.body.exprs[leaf] else {
                return false;
            };
            ctx.functional_targets.get(&leaf).is_some_and(|&target| {
                vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(target, ctx)
                    .is_some_and(|(inputs, _)| inputs.len() == params.len())
                    && vlie_inference_functional::functional_applicability::incompatible_lambda_return_values(ctx, *body).is_some()
            })
        });
    if recovered_signature
        && ctx.record_lowering_facts
        && !sol.inconsistent
        && let vlie_name_resolution::ResolvedName::Member {
            owner: declaring,
            member_index,
        } = candidate.name
    {
        // The rejected invocation has a recovery candidate's instantiated
        // signature even though it has no solved invocation type arguments.
        // Retain that signature for lowering consumers.
        // Project the solved variables as for a completed invocation. The
        // lowering-facts extractor projects the instantiated signature again
        // when it crosses the body boundary.
        let projected: Vec<_> = solved
            .iter()
            .map(|&ty| {
                vlie_inference_type_lookup::body_scope_type_lookup::project_invocation_captures(
                    db, ctx.view, ty,
                )
            })
            .collect();
        let signature_parameters = params
            .iter()
            .map(|&param| {
                vlie_inference_context::utils::substitute_type_params(ctx, owner, param, &projected)
            })
            .collect();
        let signature_result =
            vlie_inference_context::utils::substitute_type_params(ctx, owner, ret, &projected);
        ctx.in_progress.invocations.insert(
            expr_id,
            vlie_inference_context::context::Invocation {
                polymorphic_signature: false,
                member: (declaring, member_index),
                vararg_element: None,
                method_type_params: None,
                signature_parameters: Some(signature_parameters),
                signature_result: Some(signature_result),
                unchecked_args: Vec::new(),
                unchecked_bound: false,
            },
        );
    }
    // A recovery candidate whose inference fails supplies no consistent
    // invocation type. The overload diagnosis owns the failure, so an
    // arbitrary fallback instantiation must not reach the assignment or
    // the next call as its result (JLS 15.12.2, 18.5.2.1).
    let ty = if incompatible_callback
        || (sol.inconsistent
            && (recovering || mismatched.is_some() && !sol.violates_declared_bound))
        || target_contradicted
    {
        error
    } else if mode == vlie_inference_constraints::CompletionMode::Applicability
        && result.has_infer_var(db)
    {
        // While its context stays open the call has no type of its own: one
        // that still holds an inference variable of a nested context is
        // unknown, and no such type is recorded (REQ-5831, SPC-0570
        // invariant 2).
        error
    } else {
        InferTy::Resolved(result)
    };
    Some(Inferred {
        ty,
        type_args: solved,
        denotable: sol.denotable,
    })
}
