// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes invocations and reports rejected arguments and constructors.

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;
use vlie_inference_type_attribution::application_diagnostics::CallDiagnosisOps as _;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::operator_overload_selection;
use vlie_inference_context::context::{Expected, InferenceContext};

use vlie_inference_overload_applicability::receiver_reachability::Reached;

use vlie_inference_call_completion::call_result_completion::report_refused_value;
use vlie_inference_call_completion::call_result_completion::resolve_generic_method;
use vlie_inference_candidate_mapping::receiver_call_candidates::has_static_property;
use vlie_inference_candidate_preparation::candidate_preparation::erased_invocation_type;
use vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructors;
use vlie_inference_candidate_preparation::candidate_preparation::made_diamond_selection;
use vlie_inference_candidate_preparation::candidate_preparation::typing_diamond_selection;
use vlie_inference_context::state::DiamondSelection;
use vlie_inference_context::utils::owner_is_java;
use vlie_inference_context::utils::resolve_type_param_bound_types;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_expression_disambiguation::qualified_call_candidates::argument_types;
use vlie_inference_expression_disambiguation::qualified_call_candidates::diagnose_receiver_call;
use vlie_inference_expression_disambiguation::qualified_call_candidates::record_builder_bounds;
use vlie_inference_expression_disambiguation::qualified_call_candidates::record_kotlin_invocation_facts;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::SelectionLookup;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::creation_constructors;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::sam_constructor_applicable;
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_receiver_constraints::receiver_call_constraints::check_self_recursion;
use vlie_inference_receiver_constraints::receiver_call_constraints::erased_type_params;
use vlie_inference_receiver_constraints::receiver_call_constraints::kotlin_constructor_outer;
use vlie_inference_receiver_constraints::receiver_call_constraints::record_dispatch_receiver;
use vlie_inference_receiver_constraints::receiver_call_constraints::report_inaccessible_constructor;
use vlie_inference_receiver_lookup::call_site::AnonymousDiamond;
use vlie_inference_receiver_lookup::call_site::CreationConstructors;
use vlie_inference_receiver_lookup::call_site::DiamondSolve;
use vlie_inference_receiver_lookup::call_site::instantiated_parameters;
use vlie_inference_receiver_lookup::call_site::invocation_is_unchecked;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_inference_type_attribution::invocation_types::classifier_invoke_receiver;
use vlie_inference_type_attribution::invocation_types::is_unchecked_invocation;
use vlie_inference_type_attribution::invocation_types::members_are_known;
use vlie_inference_type_attribution::invocation_types::object_or_interface_call_is_illegal;
use vlie_inference_type_attribution::invocation_types::report_unavailable_api_constructors;

/// The check phase of the Java invocation `call` of `selected`, a method or
/// constructor whose own inference didn't check its arguments, as seen from
/// `site`, the receiver's or the created class's type, or from the enclosing
/// class for an implicit `this` call (JLS 15.12.2.6): each argument at a
/// formal its site makes proper is checked against it
/// (`crate::java_member_attribution::check_arguments`). A member reached through a raw
/// type takes its erased formals (JLS 4.8). Returns whether a structurally
/// rejected poly callback prevents the invocation from having a valid type.
pub fn check_selected_arguments<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    selected: (TypeId<'db>, u32),
    is_implicit_self: bool,
    site: Option<Type<'db>>,
    args: &[ExprId<'db>],
) -> bool {
    let member = ResolvedName::Member {
        owner: selected.0,
        member_index: selected.1,
    };
    let Some(candidate) =
        vlie_inference_overload_applicability::overload_selection::candidate_param_lists(
            ctx,
            std::slice::from_ref(&member),
            is_implicit_self,
            site,
        )
        .into_iter()
        .next()
    else {
        return false;
    };
    // The class's own type variables the site didn't substitute are no
    // target either. When `candidate.cls_subst` is `Some`, the site already
    // supplied `selected.0`'s type arguments, so any remaining `TypeParam`
    // owned by `selected.0` is an in-scope type variable of the caller (such
    // as `new Box<T>(...)`, `this(...)`, or `other.accept(...)` inside
    // `Box<T>`).
    let erased = vlie_inference_invocation_checks::invocation_checks::is_erased_by_raw_type(
        ctx,
        &member,
        is_implicit_self,
        site,
    );
    let open: Vec<TypeId<'db>> = candidate
        .own_type_params()
        .map(|(owner, _)| owner)
        .into_iter()
        .chain(
            (!is_implicit_self && !erased && candidate.cls_subst.is_none()).then_some(selected.0),
        )
        .collect();
    // A written witness supplies the same proper target to a lambda
    // as an inferred instantiation does to a method reference.
    let method_owner = candidate.own_type_params().map(|(owner, _)| owner);
    let varargs = candidate.varargs;
    let mut formals = instantiated_parameters(
        ctx,
        method_owner,
        candidate.params,
        ctx.in_progress.method_type_args.get(&call),
    );
    for formal in &mut formals {
        if open
            .iter()
            .any(|o| formal.mentions_type_param_of(ctx.db, *o))
        {
            *formal = Type::new_error(ctx.db);
        }
    }
    let expanded = varargs
        .then(|| {
            vlie_inference_receiver_lookup::overload_inputs::expanded_params(
                ctx,
                &formals,
                args.len(),
            )
        })
        .flatten();
    let rejected_poly =
        !vlie_inference_overload_applicability::overload_selection::result_shapes_match(
            ctx,
            &vlie_inference_overload_applicability::overload_selection::result_shapes(ctx, args),
            expanded.as_deref().unwrap_or(&formals),
            method_owner,
        );
    crate::java_member_attribution::check_arguments::<Walk>(
        ctx, call, &formals, varargs, None, args,
    );
    if rejected_poly {
        // The rejected invocation still attributes the result leaves against
        // their recovered descriptor. Retain the converted callback types.
        for &arg in args {
            if matches!(
                ctx.bwsm.body.exprs[arg],
                Expr::If { .. } | Expr::Match { .. }
            ) {
                for leaf in vlie_inference_functional::java_poly_arguments::split_leaves(ctx, arg) {
                    if let Some(&target) = ctx.functional_targets.get(&leaf) {
                        ctx.in_progress.record_expr(leaf, InferTy::Resolved(target));
                    }
                }
            }
        }
        ctx.in_progress.call_resolutions.remove(call);
        ctx.in_progress.invocations.remove(&call);
        ctx.call_arg_targets.remove(&call);
    }
    rejected_poly
}

/// Report K04002 or K06004 when `call`, which runs a constructor of the Kotlin
/// class `class` with `args` on the instance under construction, selects a
/// hidden constructor or finds every constructor unavailable at the effective
/// Kotlin API version.
pub fn check_supertype_constructor<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    class: Type<'db>,
    args: &[ExprId<'db>],
) {
    let TypeKind::Applied { base, .. } = class.kind(ctx.db) else {
        return;
    };
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let Some(constructors) = creation_constructors(ctx, *base, false) else {
        return;
    };
    let arg_tys = argument_types(ctx, args);
    // The type arguments the supertype writes decide what its constructors
    // take: that of `Named<String?>` takes null.
    let site = vlie_inference_context::state::Site::Receiver(
        vlie_inference_context::state::Receiver::written(class),
    );
    let candidates: Vec<_> = constructors
        .candidates
        .iter()
        .filter_map(|name| vlie_inference_context::state::Candidate::of(ctx, name, site))
        .collect();
    let select =
        |arg_tys: &[InferTy<'db>]| {
            vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<
                Walk,
            >(ctx, candidates.clone(), call, arg_tys, args, &[])
        };
    let selection =
        vlie_inference_call_selection::unstable_smartcast::search(ctx, args, &arg_tys, |arg_tys| {
            let selection = select(arg_tys);
            selection
                .applicable_candidate()
                .is_some()
                .then_some(selection)
        })
        .unwrap_or_else(|| select(&arg_tys));
    if let Some(constructor) = selection.applicable_candidate() {
        let settled = vlie_inference_call_selection::unstable_smartcast::settle_arguments::<Walk>(
            ctx,
            call,
            constructor,
            args,
            &arg_tys,
        );
        if selection.is_unique(ctx) {
            record_builder_bounds(ctx, call, constructor, &settled, args);
        }
    }
    let source_class = matches!(base.origin(ctx.db), DeclOrigin::Source(_));
    let call = ReceiverCall {
        expr_id: call,
        method_name: vlie_item_tree::CONSTRUCTOR_NAME,
        args,
        arg_tys: &arg_tys,
        type_args: &[],
        pass: Pass::Final,
    };
    if source_class {
        selection.record_navigation_candidates(
            ctx,
            call.expr_id,
            constructors.candidates.iter().cloned(),
        );
        let selected = selection
            .is_unique(ctx)
            .then(|| selection.applicable_candidate())
            .flatten()
            .map(|candidate| candidate.name.clone());
        if let Some(ResolvedName::Member {
            owner,
            member_index,
        }) = selected
        {
            ctx.in_progress
                .delegated_constructors
                .insert(call.expr_id, (owner, member_index));
        } else {
            ctx.in_progress.delegated_constructors.remove(&call.expr_id);
        }
    }
    let accessible = selection.applicable_candidate().is_some();
    if !accessible {
        let class_name = base
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_else(|| smol_str::SmolStr::new_static(vlie_item_tree::CONSTRUCTOR_NAME));
        if report_unavailable_api_constructors(
            ctx,
            ctx.expr_diagnostic_range(call.expr_id),
            class_name.as_str(),
            &constructors,
        ) {
            return;
        }
        if source_class {
            report_hidden_constructors::<Walk>(ctx, &call, *base, &constructors);
        }
    }
}

/// The Kotlin call `call` through the name of a class without a companion
/// object, of type `class`, that no static member takes as it is written: a
/// static function of the name takes it with its arguments diagnosed, and
/// otherwise the name is unresolved, a static value of the name included, as
/// kotlinc reports it.
pub fn class_name_miss<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: Type<'db>,
) -> InferTy<'db> {
    if let Some(result) = SelectionLookup::at_class_name(ctx, call, class).and_then(|lookup| {
        vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call::<Walk>(
            ctx,
            &lookup,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
        )
    }) {
        return finish_receiver_call::<Walk>(ctx, call, class, result);
    }
    let range = ctx.expr_diagnostic_range(call.expr_id);
    if !range.is_empty() && members_are_known(ctx, class) {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                range,
                [smol_str::SmolStr::new(call.method_name)],
            ));
    }
    ctx.error_ty()
}

/// JLS 15.9.3 and 8.8.7.1 for Java: the constructors of `class_type`, chosen
/// for the arguments in the three phases of JLS 15.12.2 through the same
/// diagnosis a method call gets (ADR-0409), with the class's type arguments
/// substituted into each constructor's parameters. A source class that
/// declares no constructor has only the default one, which takes no
/// argument.
pub fn diagnose_constructor_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class_type: Type<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    // A class instance creation that declares no class body, as opposed to
    // `super(...)` or `this(...)`.
    simple_creation: bool,
    // A diamond creation of a generic class, whose failed selection is the
    // diamond's (`diagnose_call_application`).
    diamond: bool,
) {
    if !vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let TypeKind::Applied { base, .. } = class_type.kind(ctx.db) else {
        return;
    };
    let base = *base;
    let class_name = base
        .fqn(ctx.db)
        .class_path
        .last()
        .cloned()
        .unwrap_or_default();
    // kotlinc makes each constructor of a value class synthetic, so Java
    // finds none.
    if ctx.type_decl(base).is_kotlin_value_class() {
        let range = ctx.expr_diagnostic_range(expr_id);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                range,
                [class_name],
            ));
        return;
    }
    let Some(CreationConstructors {
        mut candidates,
        hidden,
        first_visibility,
        default_only,
        had_unavailable_api: _,
    }) = creation_constructors(ctx, base, simple_creation)
    else {
        return;
    };
    // When the creation can access no constructor, selection is among the
    // hidden ones: javac checks access only of a constructor that applies
    // (`Resolve.selectBest`).
    let inaccessible = first_visibility
        .filter(|_| candidates.is_empty())
        .map(
            |visibility| vlie_inference_receiver_lookup::overload_inputs::InaccessibleCreation {
                class: base,
                class_name: class_name.clone(),
                visibility,
                diamond,
            },
        );
    if inaccessible.is_some() {
        candidates = hidden.into_iter().map(|(name, _)| name).collect();
    }
    if candidates.is_empty() {
        if default_only
            && !args.is_empty()
            && !vlie_inference_receiver_lookup::overload_inputs::has_missing_argument(ctx, args)
            && !vlie_inference_type_attribution::application_diagnostics::has_erroneous_argument(
                ctx, args, arg_tys,
            )
        {
            let range = ctx.expr_diagnostic_range(expr_id);
            let was_were = if args.len() == 1 { "was" } else { "were" };
            let diagnostic = if diamond {
                vlie_diagnostics::Diagnostic::new(
                    vlie_diagnostics::DiagnosticKind::DiamondInferenceFailure,
                    range,
                )
            } else {
                vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::InvalidArgumentCount,
                    range,
                    [
                        class_name,
                        smol_str::SmolStr::new("0 arguments"),
                        smol_str::SmolStr::new(format!("{} {was_were}", args.len())),
                    ],
                )
            };
            ctx.in_progress.diagnostics.push(diagnostic);
        }
        return;
    }
    // A diamond's diagnosis reads the one selection its inference made
    // among its constructors read as generic methods (JLS 15.9.3).
    let diagnosis = if diamond {
        let Some(made) = made_diamond_selection(ctx, expr_id, base, args) else {
            return;
        };
        made.selection
            .record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
        if let Some(creation) = &inaccessible
            && vlie_inference_candidate_preparation::candidate_diagnostics::report_inaccessible_creation(
                ctx,
                expr_id,
                creation,
                &made.selection,
                args,
                arg_tys,
            )
        {
            ctx.diamond_selections.insert(expr_id, made);
            return;
        }
        let diagnosis =
            vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application(
                ctx,
                expr_id,
                &class_name,
                &candidates,
                &made.selection,
                &vlie_inference_context::state::CallArguments {
                    exprs: args,
                    types: arg_tys,
                },
                Some(class_type),
            );
        ctx.diamond_selections.insert(expr_id, made);
        diagnosis
    } else {
        // The constructor type arguments of `new <T>C(..)`, `<T>this(..)` or
        // `<T>super(..)` select among the constructors as a method call's do
        // (JLS 15.9.3, 15.12.2.1).
        let type_args = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
            ctx, expr_id,
        );
        let selection = vlie_inference_context::state::CallSelection::of_call(
            ctx,
            &candidates,
            arg_tys,
            args,
            false,
            Some(class_type),
            &type_args,
        );
        selection.record_navigation_candidates(ctx, expr_id, candidates.iter().cloned());
        if let Some(creation) = &inaccessible
            && vlie_inference_candidate_preparation::candidate_diagnostics::report_inaccessible_creation(
                ctx, expr_id, creation, &selection, args, arg_tys,
            )
        {
            return;
        }
        vlie_inference_candidate_preparation::candidate_diagnostics::diagnose_call_application(
            ctx,
            expr_id,
            &class_name,
            &candidates,
            &selection,
            &vlie_inference_context::state::CallArguments {
                exprs: args,
                types: arg_tys,
            },
            None,
        )
    };
    // A creation that reaches no constructor invokes none.
    if inaccessible.is_some() {
        return;
    }
    // The constructor the creation invokes, which a later pass reads for
    // whether it is deprecated.
    let mut typed = None;
    if let Some(candidate) = diagnosis.selected.clone()
        && let ResolvedName::Member {
            owner,
            member_index,
        } = candidate.name
    {
        ctx.in_progress
            .constructor_resolutions
            .insert(expr_id, (owner, member_index));
        // A diamond's class and constructor type arguments are inferred and
        // its poly arguments checked by `solve_diamond` (JLS 15.9.3), from
        // the same selection.
        let is_diamond_expr = diamond
            || matches!(
                ctx.bwsm.body.exprs[expr_id],
                Expr::New { diamond: true, .. }
            );
        if !is_diamond_expr {
            if candidate.is_generic() {
                let resolved_arg_tys: Vec<Type<'db>> = arg_tys
                    .iter()
                    .map(|t| ctx.table.resolve_completely(t.clone(), None, ctx.db))
                    .collect();
                typed = vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation::<Walk>(
                    ctx,
                    expr_id,
                    &candidate,
                    &resolved_arg_tys,
                    args,
                    vlie_inference_context::state::Applicability::Applies,
                )
                .map(|inferred| inferred.ty);
            } else {
                check_selected_arguments::<Walk>(
                    ctx,
                    expr_id,
                    (owner, member_index),
                    false,
                    Some(class_type),
                    args,
                );
            }
        }
    }
    diagnosis.check_typed(ctx, args, typed.as_ref());
}

/// The type of the diamond creation `expr_id` of the generic class `tid`
/// when it applies only by an unchecked conversion, or `None` when it
/// doesn't. The creation is an invocation of a generic method returning the
/// class (JLS 15.9.3), so such a one infers the class's arguments from its
/// own arguments alone, whatever its target, and has the erased class as its
/// type (JLS 15.12.2.6, 18.5.2.1). The inferred arguments, which the lints
/// read the constructor's parameters with, are recorded.
pub fn erased_unchecked_diamond<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<Type<'db>> {
    if !vlie_inference_context::utils::is_java(ctx)
        || !ctx.in_progress.invocations.contains_key(&expr_id)
        || !invocation_is_unchecked(ctx, expr_id)
    {
        return None;
    }
    ctx.push_expected(Expected::Nothing);
    let inferred = resolve_diamond_constructor_type_args::<Walk>(ctx, expr_id, tid, args);
    ctx.pop_expected();
    let solved = match inferred {
        Some(inferred) => inferred.iter().filter_map(TypeArg::inner).collect(),
        None => erased_type_params(ctx, tid),
    };
    if let Some(invocation) = ctx.in_progress.invocations.get_mut(&expr_id) {
        invocation.method_type_params = Some(tid);
    }
    ctx.in_progress
        .method_type_args
        .insert(expr_id, (tid, solved));
    Some(vlie_type_hierarchy::supertypes::erased_class_type(
        ctx.db,
        ctx.view,
        tid,
        Nullability::NotNull,
    ))
}

/// The type of a call `lookup_method_in_type` typed `result` on the class
/// type `site`, the receiver's type or the bound of a type variable,
/// captured variable or intersection it has the members of (JLS 4.4, 4.9):
/// selection is diagnosed and recorded against `site`, and the invocation
/// typed again and erased where JLS 4.8 and 15.12.2.6 say.
pub fn finish_receiver_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
    result: InferTy<'db>,
) -> InferTy<'db> {
    let TypeKind::Applied { base: tid, .. } = site.kind(ctx.db) else {
        return result;
    };
    let tid = *tid;
    let expr_id = call.expr_id;
    diagnose_receiver_call(ctx, call, tid, site, &result);
    let best = ctx
        .in_progress
        .call_resolutions
        .get(expr_id)
        .copied()
        .flatten()
        .map(|(owner, member_index)| ResolvedName::Member {
            owner,
            member_index,
        });
    let mut result = result;
    if let Some(best) = best {
        match ctx.bwsm.body.exprs[expr_id] {
            Expr::Call { receiver: None, .. } => {
                check_self_recursion(ctx, expr_id, &best);
            }
            Expr::Call {
                receiver: Some(r), ..
            } if matches!(ctx.bwsm.body.exprs[r], Expr::This { .. }) => {
                check_self_recursion(ctx, expr_id, &best);
            }
            _ => {}
        }
        record_dispatch_receiver(ctx, expr_id, &best, Some(site));
        if let Expr::Call {
            receiver: Some(r), ..
        } = ctx.bwsm.body.exprs[expr_id]
        {
            let recv_ty = ctx.access_receiver_ty(expr_id, r);
            vlie_inference_nullability_kotlin::check_enhanced_dispatch_receiver(
                ctx,
                expr_id,
                r,
                &recv_ty,
                &vlie_inference_nullability_kotlin::SelectedReceiverTarget {
                    resolved: &best,
                    member_name: call.method_name,
                    arity: call.args.len(),
                    is_property: false,
                },
            );
        }
        // An unchecked conversion may become known during attribution, so
        // infer the type arguments again from the arguments alone (JLS
        // 18.5.2.1); the first typing already reported its diagnostics.
        if is_unchecked_invocation(ctx, expr_id, &best)
            && !matches!(result, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Error))
            && let ResolvedName::Member {
                owner,
                member_index,
            } = best
        {
            let reported = ctx.in_progress.diagnostics.len();
            ctx.push_expected(Expected::Nothing);
            if let Some(lookup) = SelectionLookup::at_site(ctx, call, site)
                && let Some(own) = crate::java_member_attribution::type_member_through::<Walk>(
                    ctx,
                    &lookup,
                    owner,
                    member_index,
                )
            {
                result = own;
            }
            ctx.pop_expected();
            ctx.in_progress.diagnostics.truncate(reported);
        }
        if let Some(erased) = erased_invocation_type(ctx, expr_id, &best, Some(site), &result) {
            return InferTy::Resolved(erased);
        }
    }
    // A return type naming an enclosing class's parameter takes its argument
    // from the receiver's enclosing type.
    match (result, site.kind(ctx.db)) {
        (InferTy::Resolved(t), TypeKind::Applied { outer, .. }) => InferTy::Resolved(
            vlie_inference_context::context::substitute_enclosing(ctx.db, *outer, t),
        ),
        (result, _) => result,
    }
}

/// The type of the Kotlin constructor call `call` of the generic class
/// `tid`, using the chosen `constructor`. Its type arguments are the ones
/// the call writes, or those its arguments and its target give. One that
/// they leave unknown is the error type in its place, so the others are kept:
/// Kotlin has no raw types, and `Pair("a", emptyList())` is a `Pair` of a
/// `String` and a `List` whatever the list holds. `None` when `tid` isn't
/// generic or the call writes another number of type arguments.
pub fn generic_class_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
    constructor: &vlie_inference_context::state::Candidate<'db>,
) -> Option<InferTy<'db>> {
    let count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len();
    if count == 0 || !call.type_args.is_empty() && call.type_args.len() != count {
        return None;
    }
    resolve_generic_method::<Walk>(
        ctx,
        call.expr_id,
        constructor,
        call.arg_tys,
        call.args,
        call.type_args,
        vlie_inference_context::state::Applicability::Applies,
    )
}

/// What the diamond of the anonymous class creation `expr_id` infers for
/// `named`, the class or interface it names, from the arguments and the
/// target as a plain diamond does (JLS 15.9.3). javac requires each inferred
/// argument to be denotable, because the anonymous class takes the type as
/// its supertype (`Attr.visitNewClass`, `Check.checkDiamondDenotable`). The
/// erased type of an unchecked creation has no argument to check.
pub fn infer_anonymous_diamond<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    named: Type<'db>,
    args: &[ExprId<'db>],
) -> Option<AnonymousDiamond<'db>> {
    let TypeKind::Applied { base, outer, .. } = named.kind(ctx.db) else {
        return None;
    };
    let (base, outer) = (*base, *outer);
    let made = typing_diamond_selection(ctx, expr_id, base, args)?;
    let solved = solve_diamond::<Walk>(ctx, expr_id, made, args)?;
    if let Some(erased) = erased_unchecked_diamond::<Walk>(ctx, expr_id, base, args) {
        return Some(AnonymousDiamond::Supertype(erased));
    }
    if !solved.denotable {
        return Some(AnonymousDiamond::Rejected);
    }
    Some(AnonymousDiamond::Supertype(Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: solved.args,
            outer,
        },
        Nullability::NotNull,
    )))
}

/// The type of `call`, a Kotlin call of the name of the class `tid`.
///
/// An accessible constructor that takes the arguments comes first, then the
/// functional-interface constructor, then the `invoke` operator of the
/// object the name stands for: the class's companion, or the class itself
/// when it is an object. When none takes them, the call is a wrong use of
/// the class:
///
/// - K14032 for a sealed class and K14031 for an abstract one, which a call
///   can't create even with a constructor that fits
///   (`ObjectConstructorError`'s abstract-class facet).
/// - K14035 for an object or an interface whose companion has no `invoke`
///   either. A `fun interface`, or a Java interface with one abstract
///   method, is called with the function that implements it.
/// - K04002 for a class whose every constructor is hidden from here.
pub fn infer_constructor_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
    selected: Option<&vlie_inference_context::state::Candidate<'db>>,
) -> InferTy<'db> {
    let expr_id = call.expr_id;
    // A reattributed call can reach the class after taking a factory.
    ctx.in_progress.call_resolutions.remove(expr_id);
    let name = ctx.selected_name_range(expr_id);
    vlie_inference_member_attribution::member_access_and_type_resolution::report_inaccessible_type(
        ctx, tid, name,
    );
    let decl = ctx.type_decl(tid);
    let local = vlie_hir_queries::local_class_item(ctx.db, tid);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(ctx.db), |class| class.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(ctx.db), |class| class.modifiers);
    let is_class = matches!(
        kind,
        vlie_declaration_types::DeclKind::Class
            | vlie_declaration_types::DeclKind::ValueClass
            | vlie_declaration_types::DeclKind::Record
    );
    let annotation =
        kind == vlie_declaration_types::DeclKind::AnnotationDecl && !owner_is_java(ctx, tid);
    let constructible = is_class || annotation;
    let outer = kotlin_constructor_outer(ctx, expr_id, tid);
    let class = InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer,
        },
        Nullability::NotNull,
    ));
    let constructors = constructible
        .then(|| creation_constructors(ctx, tid, true))
        .flatten();
    let selection =
        selected.is_none().then(|| {
            let candidates = kotlin_constructors(ctx, tid, outer);
            let witnesses =
                vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types(
                    ctx,
                    call.type_args,
                    ctx.expr_position(call.expr_id),
                );
            vlie_inference_call_selection::kotlin_call_selection::KotlinSelection::of_candidates::<
                Walk,
            >(
                ctx,
                candidates,
                call.expr_id,
                call.arg_tys,
                call.args,
                &witnesses,
            )
        });
    if let Some(selection) = &selection {
        vlie_inference_call_selection::kotlin_call_diagnostics::kotlin_overload_ambiguity(
            ctx,
            call.expr_id,
            call.method_name,
            selection,
            call.arg_tys,
            None,
        );
    }
    let selected = selected.or_else(|| {
        selection
            .as_ref()
            .and_then(|selection| selection.applicable_candidate())
    });
    let constructs = selected.is_some_and(|candidate| candidate.accessible);
    if !constructs && sam_constructor_applicable(ctx, call, tid) {
        settle_sam_argument(ctx, call, tid);
        let expected = ctx.current_expected().cloned();
        let has_interface_target = expected
            .and_then(|ty| match ctx.table.shallow_resolve(ty) {
                InferTy::Resolved(ty) => Some(ty),
                _ => None,
            })
            .is_some_and(|ty| {
                matches!(
                    ty.kind(ctx.db),
                    TypeKind::Applied { base, args, .. } if *base == tid && !args.is_empty()
                )
            });
        let inferred = if has_interface_target {
            class
        } else {
            infer_sam_constructor_type::<Walk>(ctx, tid, call.type_args, call.args).unwrap_or(class)
        };
        return vlie_inference_call_selection::java_nullability_sam::infer_sam_constructor_call(
            ctx,
            expr_id,
            tid,
            inferred,
            call.type_args,
            call.args,
        );
    }
    if !constructs
        && let Some(value) = classifier_invoke_receiver(ctx, tid)
        && vlie_inference_call_completion::function_value_dispatch::invoke_applicable::<Walk>(
            ctx, call, value,
        )
        && let Some(result) = vlie_inference_call_completion::function_value_dispatch::value_call::<
            Walk,
        >(ctx, call, value)
    {
        return result;
    }
    let wrong_use = match kind {
        _ if is_class && modifiers.is_sealed() => {
            Some(vlie_diagnostics::DiagnosticKind::KSealedClassInstantiated)
        }
        _ if is_class && modifiers.contains(vlie_item_tree::Modifiers::ABSTRACT) => {
            Some(vlie_diagnostics::DiagnosticKind::KAbstractClassInstantiated)
        }
        vlie_declaration_types::DeclKind::Object
        | vlie_declaration_types::DeclKind::CompanionObject
        | vlie_declaration_types::DeclKind::Interface
            if object_or_interface_call_is_illegal(ctx, tid, &class) =>
        {
            Some(vlie_diagnostics::DiagnosticKind::KObjectOrInterfaceInstantiated)
        }
        _ => None,
    };
    if let Some(kind) = wrong_use {
        let args = if kind == vlie_diagnostics::DiagnosticKind::KObjectOrInterfaceInstantiated {
            tid.fqn(ctx.db).class_path.last().cloned()
        } else {
            None
        };
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                kind,
                ctx.expr_diagnostic_range(expr_id),
                args,
            ));
        return ctx.error_ty();
    }
    if let Some(selection) = &selection {
        selection.record_navigation_candidates(
            ctx,
            expr_id,
            selection
                .candidates()
                .map(|candidate| candidate.name.clone()),
        );
    }
    let Some(constructors) = constructors else {
        if matches!(
            kind,
            vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::FunInterface
        ) && !vlie_inference_context::utils::is_java(ctx)
        {
            let inferred = infer_sam_constructor_type::<Walk>(ctx, tid, call.type_args, call.args);
            let has_error_arg = call.arg_tys.iter().any(|arg| {
                vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, arg)
                    .has_error(ctx.db)
            });
            if inferred.is_none()
                && !has_error_arg
                && let Some(target) =
                    vlie_inference_type_attribution::functional_targets::sam_constructor_parameter(
                        ctx,
                        tid,
                        &vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
                            ctx,
                            call.expr_id,
                        ),
                    )
                && !target.has_error(ctx.db)
            {
                let diagnostic = if call.args.len() != 1 {
                    let supplied = smol_str::format_smolstr!("{} were", call.args.len());
                    vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KInvalidArgumentCount,
                        ctx.expr_diagnostic_range(expr_id),
                        [
                            smol_str::SmolStr::new(call.method_name),
                            smol_str::SmolStr::new_static("1 argument"),
                            supplied,
                        ],
                    )
                } else {
                    vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                        ctx.expr_diagnostic_range(expr_id),
                        [smol_str::SmolStr::new(call.method_name)],
                    )
                };
                ctx.in_progress.diagnostics.push(diagnostic);
            }
            return vlie_inference_call_selection::java_nullability_sam::infer_sam_constructor_call(
                ctx,
                call.expr_id,
                tid,
                inferred.unwrap_or(class),
                call.type_args,
                call.args,
            );
        }
        return class;
    };
    if let Some(constructor) = selected {
        let arg_tys = vlie_inference_call_selection::unstable_smartcast::settle_arguments::<Walk>(
            ctx,
            expr_id,
            constructor,
            call.args,
            call.arg_tys,
        );
        let call = &ReceiverCall {
            arg_tys: &arg_tys,
            ..*call
        };
        vlie_inference_nullability_kotlin::check_call_arguments_for_warning_mismatch(
            ctx,
            &constructor.params,
            constructor.varargs,
            call.args,
            call.arg_tys,
        );
        if !ctx.in_progress.call_candidates.contains_key(&expr_id) {
            match constructor.name {
                ResolvedName::Member {
                    owner,
                    member_index,
                } => {
                    ctx.in_progress
                        .constructor_resolutions
                        .insert(expr_id, (owner, member_index));
                }
                ResolvedName::Type(owner) => {
                    ctx.in_progress
                        .path_resolutions
                        .insert(expr_id, ResolvedName::Type(owner));
                }
                _ => {}
            }
        }
        let generic = generic_class_type::<Walk>(ctx, call, tid, constructor);
        if !vlie_inference_context::utils::is_java(ctx) {
            record_builder_bounds(ctx, expr_id, constructor, call.arg_tys, call.args);
        }
        if let Some(generic) = generic {
            return generic;
        }
        if !vlie_inference_context::utils::is_java(ctx) {
            record_kotlin_invocation_facts(ctx, call.expr_id, constructor, call.args, None, None);
        }
        return class;
    }
    if report_unavailable_api_constructors(ctx, name, call.method_name, &constructors) {
        return ctx.error_ty();
    }
    if !report_hidden_constructors::<Walk>(ctx, call, tid, &constructors)
        && let Some(selection) = &selection
        && !vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_mapping_errors::<Walk>(
            ctx,
            call.expr_id,
            call.method_name,
            selection,
            call.args,
            call.arg_tys,
        )
    {
        vlie_inference_call_selection::kotlin_call_diagnostics::diagnose_kt_nullability_arg_errors(
            ctx,
            selection,
            call.args,
            call.arg_tys,
        );
    }
    class
}

/// Infer the interface type arguments from a Kotlin SAM constructor's function
/// argument. Inapplicable expected types cannot dictate this solution.
pub fn infer_sam_constructor_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    tid: TypeId<'db>,
    type_args: &[vlie_item_tree::TypeRef],
    args: &[ExprId<'db>],
) -> Option<InferTy<'db>> {
    if !type_args.is_empty() {
        return None;
    }
    let Ok(count) = u16::try_from(vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len())
    else {
        return None;
    };
    if count == 0 {
        return None;
    }
    let [lambda_expr] = args else {
        return None;
    };
    let identity =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, tid);
    let function = vlie_inference_overload_applicability::functional_descriptors::function_type(
        identity, ctx,
    )?;
    let sam_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: function.receiver,
            params: function.params.into_boxed_slice(),
            ret: function.ret,
            suspend: function.suspend,
        },
        Nullability::NotNull,
    );
    let lambda_ty = ctx
        .table
        .resolve_completely(ctx.expr_ty(*lambda_expr), None, ctx.db);
    if lambda_ty.has_error(ctx.db) {
        return None;
    }
    let declared_bounds: Vec<Vec<Type<'db>>> = (0..count)
        .map(|i| resolve_type_param_bound_types(ctx, tid, i))
        .collect();
    let joined: Vec<_> = vlie_inference_call_selection::postponed_argument_facts::joint_argument::<
        Walk,
    >(ctx, *lambda_expr, sam_fn)
    .map(|kind| vlie_inference_context::state::Joined { pair: 0, kind })
    .into_iter()
    .collect();
    let problem = vlie_inference_overload_applicability::call_constraints::Problem {
        call: None,
        owner: tid,
        declared_bounds,
        pairs: vec![(sam_fn, lambda_ty)],
        return_target: None,
        recorded: Vec::new(),
        exact: Vec::new(),
        mode: vlie_inference_constraints::CompletionMode::Kotlin(
            vlie_inference_constraints::KotlinCompletionMode::Full,
        ),
        exceptions: Default::default(),
    };
    let sol = vlie_inference_overload_applicability::call_constraints::solve_kotlin_call(
        ctx,
        &problem,
        &joined,
        identity,
        vlie_inference_overload_applicability::call_constraints::KotlinCallMode::Full,
    );
    if sol.inconsistent || sol.unsettled {
        return None;
    }
    let solved = sol.types_or_error(ctx.db);
    if solved.iter().any(|t| t.has_error(ctx.db)) {
        return None;
    }
    Some(InferTy::Resolved(substitute_type_params(
        ctx, tid, identity, &solved,
    )))
}

/// Select a Kotlin member call among all the class components of its receiver.
/// The winning class is the site through which the selected declaration is
/// reached, and carries the type arguments used in that selection.
pub fn kotlin_call_on_classes<
    'db,
    Walk: vlie_inference_context::ExprWalk<'db>,
    WalkIter: IntoIterator<Item = Type<'db>>,
>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    classes: WalkIter,
    fallback: vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback,
) -> Option<(Type<'db>, InferTy<'db>)> {
    let lookups: Vec<_> = classes
        .into_iter()
        .filter_map(|class| SelectionLookup::at_site(ctx, call, class))
        .collect();
    let (selected, result) =
        vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call_among::<Walk>(
            ctx, &lookups, fallback,
        )?;
    Some((lookups.get(selected)?.site, result))
}

/// Lookup method in type.
pub fn lookup_method_in_type<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
    receiver_args: &[TypeArg<'db>],
    site: Option<Type<'db>>,
) -> Option<InferTy<'db>> {
    let lookup = SelectionLookup::new(ctx, call, tid, receiver_args, site);
    type_through_receiver::<Walk>(ctx, &lookup)
}

/// The type of the call `method_name(args)` on a receiver whose members are
/// those of the class type `site`: the receiver's own type, an intersection
/// component, a type variable's bound or a captured variable's upper bound
/// (JLS 4.4, 4.9). The lookup reads `site`, so it sees a member reached
/// through a raw type erased (JLS 4.8); [`finish_receiver_call`] diagnoses
/// the call against the same `site`. `None` when `site` is no class type or
/// declares no such method.
pub fn lookup_receiver_method<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    site: Type<'db>,
) -> Option<InferTy<'db>> {
    let lookup = SelectionLookup::at_site(ctx, call, site)?;
    type_through_receiver::<Walk>(ctx, &lookup)
}

/// Report K04002 at `call` for the constructor of `class` hidden from it that
/// takes its arguments, or for the first one when each is hidden.
pub fn report_hidden_constructors<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
    constructors: &CreationConstructors<'db>,
) -> bool {
    let takes_arguments = |name: &ResolvedName<'db>| {
        vlie_inference_context::state::Candidate::of(
            ctx,
            name,
            vlie_inference_context::state::Site::ImplicitSelf,
        )
        .is_some_and(|candidate| {
            vlie_inference_call_completion::bare_call_applicability::takes_arguments::<Walk>(
                ctx, call, candidate,
            )
        })
    };
    let selected = constructors
        .hidden
        .iter()
        .find(|(name, _)| takes_arguments(name))
        .or_else(|| {
            constructors
                .hidden
                .first()
                .filter(|_| constructors.candidates.is_empty())
        });
    if let Some(&(_, visibility)) = selected
        && matches!(
            visibility,
            vlie_item_tree::Visibility::Private
                | vlie_item_tree::Visibility::Internal
                | vlie_item_tree::Visibility::Protected
        )
    {
        report_inaccessible_constructor(ctx, call.expr_id, class, visibility);
        return true;
    }
    false
}

/// Solve a diamond `new Foo<>(args)`'s omitted class-level type arguments
/// (JLS §15.9.3): the diamond is inferred as a generic method whose type
/// parameters are the class's, whose parameters are the constructor's and
/// whose return type is the class itself, so the arguments and the target,
/// the expected type in `ctx`, both inform it. `new TreeSet<>(names)` takes
/// `E` from `names`, and `List<String> l = new ArrayList<>()` from the target.
///
/// The constructor is selected as a generic method is (§15.12.2), per
/// candidate and phase, a class that declares none having its default
/// constructor (§8.8.9), and its check phase is a generic method's
/// (§18.5.2): its lambdas and method references are attributed against it.
/// A type parameter nothing informs resolves as a generic method's does: to
/// its declared bound, or unresolved when it has none, but never left raw.
///
/// Returns `None` when `tid` has no class-level type parameters, no
/// constructor's arity matches, or `tid` is neither a source nor a class-file
/// class, leaving the creation without type arguments.
pub fn resolve_diamond_constructor_type_args<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    tid: TypeId<'db>,
    args: &[ExprId<'db>],
) -> Option<Box<[TypeArg<'db>]>> {
    let made = typing_diamond_selection(ctx, expr_id, tid, args)?;
    solve_diamond::<Walk>(ctx, expr_id, made, args).map(|d| d.args)
}

/// Settles the unstable smart cast of the argument of `call` against the
/// function type that the SAM constructor of `class` takes.
pub fn settle_sam_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: TypeId<'db>,
) {
    let [argument] = call.args else {
        return;
    };
    let written = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
        ctx,
        call.expr_id,
    );
    // A target of unknown parts can't tell whether it needs the smart cast.
    if let Some(target) =
        vlie_inference_type_attribution::functional_targets::sam_constructor_parameter(
            ctx, class, &written,
        )
        && !target.has_error(ctx.db)
    {
        vlie_inference_call_selection::unstable_smartcast::settle_for_target(
            ctx, *argument, target,
        );
    }
}

/// The class type arguments of the diamond creation `expr_id`, inferred
/// through the constructor its selection `made` chose against the expected
/// type in `ctx`, with whether the constructor's bound set was consistent.
/// `made` is put back in the context.
pub fn solve_diamond<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    made: DiamondSelection<'db>,
    args: &[ExprId<'db>],
) -> Option<DiamondSolve<'db>> {
    let arg_tys: Vec<Type<'db>> = args
        .iter()
        .map(|a| {
            let ty = ctx.expr_ty(*a);
            ctx.table.resolve_completely(ty, None, ctx.db)
        })
        .collect();
    // With no applicable constructor, which the creation reports, the one
    // recovery takes among the same candidates still gives the class's type
    // arguments, so the creation is never left raw.
    let cls_count = made.cls_count;
    let selected = made.selection.typed_candidate(args.len()).cloned();
    ctx.diamond_selections.insert(expr_id, made);
    let selected = selected?;
    // The check phase is a generic method's (JLS 18.5.2): its lambdas and
    // method references are attributed against the chosen constructor, and
    // in argument position with no proper target it keeps its context open
    // for the enclosing invocation.
    let inferred =
        vlie_inference_call_completion::java_invocation_completion::infer_generic_invocation::<Walk>(
            ctx,
            expr_id,
            &selected,
            &arg_tys,
            args,
            vlie_inference_context::state::Applicability::Applies,
        )?;
    Some(DiamondSolve {
        args: inferred
            .type_args
            .into_iter()
            .take(cls_count)
            .map(TypeArg::Invariant)
            .collect(),
        denotable: inferred.denotable.into_iter().take(cls_count).all(|d| d),
    })
}

/// The Kotlin call `call` through the name of the class of type `class` as its
/// static scope alone diagnoses it: a static function of the name takes it
/// with its arguments diagnosed, and a static value of the name that can't be
/// invoked is K06007. `None` when the scope has neither.
pub fn static_miss<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    class: Type<'db>,
) -> Option<InferTy<'db>> {
    if let Some(result) = SelectionLookup::at_class_name(ctx, call, class).and_then(|lookup| {
        vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call::<Walk>(
            ctx,
            &lookup,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
        )
    }) {
        return Some(finish_receiver_call::<Walk>(ctx, call, class, result));
    }
    if !has_static_property(ctx, class, call.method_name) {
        return None;
    }
    let (_, ty) = vlie_inference_candidate_mapping::extension_member_lookup::member_property(
        ctx,
        class,
        call.method_name,
        vlie_declaration_types::FieldScope::StaticOnly,
    )?;
    let callee_ty = InferTy::Resolved(ty);
    report_refused_value::<Walk>(ctx, call, &callee_ty);
    Some(ctx.error_ty())
}

/// [`infer_constructor_call`] for the class `tid` a call names. `None` when
/// [`Pass::Declared`] finds that neither a constructor nor an `invoke` takes
/// the arguments.
pub fn type_class_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    call: &ReceiverCall<'_, 'db>,
    tid: TypeId<'db>,
) -> Option<InferTy<'db>> {
    let takes_call = call.pass == Pass::Final
        || vlie_inference_call_completion::bare_call_applicability::is_applicable::<Walk>(
            ctx,
            call,
            &Reached::declared(ResolvedName::Type(tid)),
        );
    takes_call.then(|| infer_constructor_call::<Walk>(ctx, call, tid, None))
}

/// The type of the call `lookup` through its receiver, by its language's
/// selection among the methods of the name the receiver's class has: a
/// class's methods of a name are its own and the ones it inherits and
/// doesn't override, all candidates together (JLS 15.12.2.1), so the call
/// selects once among them all and types the method selected, with the
/// arguments its declaring supertype takes. fastutil's `Long2LongMap`
/// declares a deprecated `put(Long, Long)` and inherits `put(long, long)`,
/// which a `put(key, value)` of two `long`s calls in the strict phase, and
/// of abstract methods of one signature the one with the most specific
/// return type is selected (JLS 15.12.2.5), as the AWS SDK's
/// `GetObjectResponse.Builder.build()` is a `GetObjectResponse`. A Java
/// call's diagnosis reads the same selection; a Kotlin call that finds no
/// member it applies to answers with the best-effort type
/// [`vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed`] gives.
pub fn type_through_receiver<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    lookup: &SelectionLookup<'_, 'db>,
) -> Option<InferTy<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        crate::java_member_attribution::type_receiver_selection::<Walk>(ctx, lookup)
    } else {
        vlie_inference_call_completion::kotlin_receiver_completion::type_receiver_call::<Walk>(
            ctx,
            lookup,
            vlie_inference_receiver_lookup::kotlin_member_signatures::ArityFallback::Allowed,
        )
    }
}

/// Kotlin augmented assignment on a non-variable requires an applicable
/// assignment operator. An unknown receiver or an incomplete class hierarchy
/// cannot prove that the operator is absent.
pub fn value_lacks_operators<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    conventions: &[ConventionName],
) -> bool {
    use crate::operator_overload_selection::Selection;

    let recv_ty = ctx.expr_ty(target);
    if operator_overload_selection::is_unknown(ctx.db, &recv_ty) {
        return false;
    }
    let receiver = vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &recv_ty);
    let member_classes =
        vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, receiver);
    if member_classes.is_empty()
        || !member_classes.iter().all(|&class| {
            vlie_inference_receiver_lookup::visible_type_closure::member_closure_complete(
                ctx, class,
            )
        })
    {
        return false;
    }
    let args = [value];
    let arg_tys = operator_overload_selection::argument_types(ctx, &args);
    for &convention in conventions {
        let call = ReceiverCall {
            expr_id,
            method_name: convention.as_str(),
            args: &args,
            arg_tys: &arg_tys,
            type_args: &[],
            pass: Pass::Final,
        };
        match operator_overload_selection::select::<Walk>(ctx, &call, target, &recv_ty) {
            Selection::Unique(selected) => {
                let result = selected.probed_result();
                if result.has_error(ctx.db)
                    || vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, result)
                {
                    return false;
                }
            }
            Selection::Ambiguous | Selection::Unknown => return false,
            Selection::Absent(_) => {}
        }
    }
    true
}
