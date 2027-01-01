// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin callable references (`::f`, `x::f`, `T::f`, properties, extensions,
//! and constructors) resolved as postponed atoms against the expected callable
//! type.
//!
//! Bound, unbound, unqualified, generic, and adapted references (omitted
//! default arguments, `vararg` expansion, `Unit` return coercion, `suspend`
//! conversion, and receiver-to-first-parameter alignment) resolve against the
//! expected function, reflection, or SAM type once the enclosing call supplies
//! its input types.

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::{Item, MemberItem, TypeRef};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::{CallableRefMeta, Expected, InferenceContext};

use crate::callable_ref_candidates::{
    CallableCandidates, CallableKind, RefCandidate, RefSite, collect_candidates,
};
use crate::callable_ref_declarations::ConstructorFailure;
use crate::callable_ref_matching::{
    MatchedCandidate, SelectionOutcome, is_concrete_type, match_candidate, result_type_for,
    select_matched, standalone_params, target_checker,
};
use vlie_inference_callback_attribution::callable_ref_target::{
    ExpectedCallable, TargetKind, current_expected_callable, expected_callable_of,
};

/// How a Kotlin callable reference matches a candidate parameter's target type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CallableRefFit<'db> {
    /// Matches without callable-reference adaptation.
    Direct(Type<'db>),
    /// Matches with adaptation (omitted defaults, `vararg`, `Unit`, `suspend`).
    Adapted(Type<'db>),
    /// Proven inapplicable against the target type.
    Inapplicable,
    /// Cannot be decided (unresolved qualifier, candidate, or target type, or
    /// ambiguous overload set).
    Unknown,
}

impl<'db> CallableRefFit<'db> {
    /// Type evidence for the candidate's constraint system. A successful
    /// adaptation supplies its matched signature, even when the expression
    /// was provisionally typed against a different target.
    pub fn constraint_type(
        self,
        ctx: &InferenceContext<'db>,
        arg: ExprId<'db>,
        param: Type<'db>,
        actual: Type<'db>,
    ) -> Type<'db> {
        match self {
            Self::Adapted(ty) => ty,
            Self::Direct(ty) if actual.has_error(ctx.db) => ty,
            _ => reflected_type_for_target(ctx, arg, param, actual),
        }
    }
}

/// What the name of a Kotlin reference with no receiver resolves to in the
/// scope of the reference `expr_id`.
pub fn referenced_names<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    name: &str,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    vlie_name_resolution::resolve_reference_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        Namespace::Value,
        &ctx.resolution_facts(),
    )
}

/// Extract the expected input types `(receiver, params)` for postponed-atom
/// readiness checks (`walk/kotlin_call/postponed.rs`) and overload usability
/// checks (`walk/func.rs`).
pub fn expected_callable_inputs<'db>(
    ctx: &InferenceContext<'db>,
    target: &Expected<'db>,
) -> Option<(Option<Type<'db>>, Vec<Type<'db>>)> {
    expected_callable_input_shape(ctx, target).map(|(receiver, params, _)| (receiver, params))
}

/// Input-only target evidence, including the suspension kind, for a
/// reference whose enclosing generic result is still revisable.
pub fn expected_callable_input_shape<'db>(
    ctx: &InferenceContext<'db>,
    target: &Expected<'db>,
) -> Option<(Option<Type<'db>>, Vec<Type<'db>>, bool)> {
    match target {
        Expected::CallbackInputs(inputs) => {
            Some((inputs.receiver, inputs.params.to_vec(), inputs.suspend))
        }
        Expected::Type(InferTy::Resolved(ty)) => {
            let expected = expected_callable_of(ctx, *ty)?;
            let mut params = expected.params?;
            let receiver = if expected.takes_receiver && !params.is_empty() {
                Some(params.remove(0))
            } else {
                None
            };
            Some((receiver, params, expected.suspend))
        }
        _ => None,
    }
}

/// The return type of a callable parameter type `ty`, covering `Function`,
/// `KFunctionN`, `KProperty*`, and SAM interfaces.
pub fn callable_target_return<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    expected_callable_of(ctx, ty).and_then(|e| e.ret)
}

/// Resolve and type a Kotlin callable reference (`::f`, `x::f`, `T::f`)
/// against the expected callable type on the context stack.
pub fn infer_kotlin_callable_ref<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    type_ref: Option<&TypeRef>,
    method_name: &str,
) -> InferTy<'db> {
    let expected = current_expected_callable(ctx);
    infer_with_expected::<Walk>(
        ctx,
        expr_id,
        receiver,
        type_ref,
        method_name,
        expected.as_ref(),
        true,
    )
}

/// Finalize any Kotlin callable-reference arguments of a call against the
/// winning candidate's mapped parameter types once overload selection finishes.
pub fn finalize_callable_ref_args<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    params: &[Type<'db>],
    is_vararg: bool,
    args: &[ExprId<'db>],
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    for (index, &arg) in args.iter().enumerate() {
        let Expr::MethodRef {
            receiver,
            type_ref,
            method_name,
            ..
        } = &hir.body.exprs[arg]
        else {
            continue;
        };
        let Some(formal) = formal_for_arg(ctx, params, is_vararg, index) else {
            continue;
        };
        if formal.has_error(ctx.db) || formal.has_infer_var(ctx.db) {
            continue;
        }
        let Some(expected) = expected_callable_of(ctx, formal) else {
            continue;
        };
        let current = ctx.expr_ty(arg);
        let fits_formal = matches!(
            current,
            InferTy::Resolved(t)
                if !t.has_error(ctx.db)
                    && target_checker(ctx).is_assignable(t, formal)
        );
        let needs_retype = !fits_formal
            || expected.kind.is_reflection()
            || matches!(expected.kind, TargetKind::Sam(_))
            || ctx.in_progress.method_ref_resolutions.get(arg).is_none();
        if !needs_retype {
            continue;
        }
        let ty = infer_with_expected::<Walk>(
            ctx,
            arg,
            *receiver,
            type_ref.as_ref(),
            method_name,
            Some(&expected),
            false,
        );
        if !matches!(ty, InferTy::Resolved(t) if t.has_error(ctx.db)) {
            ctx.in_progress.record_expr(arg, ty);
        }
    }
}

/// Formal for arg.
pub fn formal_for_arg<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    is_vararg: bool,
    index: usize,
) -> Option<Type<'db>> {
    if let Some(&ty) = params.get(index) {
        if is_vararg && index + 1 == params.len() {
            return Some(
                vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty).unwrap_or(ty),
            );
        }
        return Some(ty);
    }
    if is_vararg && let Some(&last) = params.last() {
        return Some(
            vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, last).unwrap_or(last),
        );
    }
    None
}

/// Lift an unadapted Kotlin callable reference's function type to its exact
/// reflective class (`KFunctionN` / `KSuspendFunctionN` / `KPropertyN` /
/// `KMutablePropertyN`). Adapted references stay plain function types.
fn reflected_type_of_reference<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if let Some(meta) = ctx.kotlin_callable_refs.get(&expr_id) {
        if meta.adapted {
            return ty;
        }
        if let Some(mutable) = meta.property_mutable {
            return property_reflected_class_from_fn(ctx, ty, mutable).unwrap_or(ty);
        }
    }
    vlie_type_views::function_class::reflected_function_class(ctx.db, ctx.view, ty).unwrap_or(ty)
}

fn property_reflected_class_from_fn<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    mutable: bool,
) -> Option<Type<'db>> {
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = ty.kind(ctx.db)
    else {
        return None;
    };
    let mut all = receiver.iter().chain(params.iter()).copied();
    let recv = all.next();
    if all.next().is_some() {
        return None;
    }
    vlie_type_views::function_class::reflected_property_class(ctx.db, ctx.view, recv, *ret, mutable)
}

/// Lift an unadapted callable-reference `TypeKind::Function` to its reflective
/// `KFunctionN` / `KSuspendFunctionN` / `KPropertyN` / `KMutablePropertyN`
/// class unless the formal parameter converts it to a function type. A type
/// parameter takes the reference as it is, so `id(::p)` gives back a
/// `KMutableProperty0`.
pub fn reflected_type_for_target<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    param: Type<'db>,
    actual: Type<'db>,
) -> Type<'db> {
    if !matches!(ctx.bwsm.body.exprs[arg], Expr::MethodRef { .. })
        || !matches!(actual.kind(ctx.db), TypeKind::Function { .. })
    {
        return actual;
    }
    let keeps_reference = match param.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            vlie_type_views::function_class::is_kotlin_reflection_callable_class(ctx.db, *base)
        }
        TypeKind::TypeParam { .. } => true,
        _ => false,
    };
    if keeps_reference {
        reflected_type_of_reference(ctx, arg, actual)
    } else {
        actual
    }
}

/// Read-only check of whether the Kotlin callable reference `expr_id` fits a
/// candidate parameter type `target_ty`, distinguishing direct matches from
/// adapted ones.
pub fn check_against_target<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_ty: Type<'db>,
) -> CallableRefFit<'db> {
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return CallableRefFit::Unknown;
    };
    if target_ty.has_error(ctx.db) || target_ty.has_infer_var(ctx.db) {
        return CallableRefFit::Unknown;
    }
    let Some(expected) = expected_callable_of(ctx, target_ty) else {
        if vlie_type_views::kotlin_view::primitive_of(ctx.db, target_ty).is_some()
            || vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, target_ty).is_some()
            || vlie_inference_overload_applicability::functional_descriptors::is_non_object_class(
                target_ty, ctx,
            )
            || vlie_inference_overload_applicability::functional_descriptors::takes_no_callable_ref(
                target_ty, ctx,
            )
        {
            return CallableRefFit::Inapplicable;
        }
        return CallableRefFit::Unknown;
    };
    let expected_first = expected.params.as_deref().and_then(|p| p.first().copied());
    let resolved_receiver = receiver.and_then(|r| ctx.table.peek_resolved(&ctx.expr_ty(r), ctx.db));
    let collected = collect_candidates::<Walk>(
        ctx,
        &RefSite {
            expr_id,
            receiver: *receiver,
            resolved_receiver,
            type_ref: type_ref.as_ref(),
            method_name,
            expected_first_param: expected_first,
        },
    );
    if collected.candidates.is_empty() || !collected.candidates_complete {
        return CallableRefFit::Unknown;
    }
    let all_candidates_known = collected.candidates.iter().all(|c| c.signature_known);
    let generic_base_reflection =
        expected.params.is_none() && collected.candidates.iter().any(|c| c.type_params.is_some());
    let matched: Vec<_> = collected
        .candidates
        .into_iter()
        .filter_map(|c| match_candidate(ctx, c, &expected))
        .collect();
    // When an expected input parameter is still an unsolved type variable,
    // multiple candidates can match only because the parameter subtype check
    // was skipped; committing to a narrower or non-extension overload before
    // that variable is known can contradict a later constraint.
    let has_unsolved_input = expected
        .params
        .as_deref()
        .is_some_and(|ps| ps.iter().any(|&p| !is_concrete_type(ctx, p)));
    if has_unsolved_input && matched.len() > 1 {
        return CallableRefFit::Unknown;
    }
    match select_matched(ctx, matched) {
        SelectionOutcome::Unique(best) => {
            let ty = result_type_for(ctx, &best, Some(&expected));
            if best.adapted {
                CallableRefFit::Adapted(ty)
            } else {
                CallableRefFit::Direct(ty)
            }
        }
        SelectionOutcome::Ambiguous => CallableRefFit::Unknown,
        SelectionOutcome::None => {
            // Every subtyping check in `match_candidate` skips unsolved type
            // parameters, so an empty match set with complete, known
            // candidates proves no instantiation of `target_ty` can match.
            if all_candidates_known
                && !generic_base_reflection
                && !matches!(expected.kind, TargetKind::CallbackInputs)
            {
                CallableRefFit::Inapplicable
            } else {
                CallableRefFit::Unknown
            }
        }
    }
}

/// Whether the Kotlin callable reference `expr_id` has a fully resolved
/// qualifier and candidate set so an inapplicable call can soundly report
/// `K11003`.
pub fn is_judgeable<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> bool {
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return false;
    };
    let resolved_receiver = receiver.and_then(|r| ctx.table.peek_resolved(&ctx.expr_ty(r), ctx.db));
    let collected = collect_candidates::<Walk>(
        ctx,
        &RefSite {
            expr_id,
            receiver: *receiver,
            resolved_receiver,
            type_ref: type_ref.as_ref(),
            method_name,
            expected_first_param: None,
        },
    );
    collected.candidates_complete
        && !collected.candidates.is_empty()
        && collected.candidates.iter().all(|c| c.signature_known)
}

fn infer_with_expected<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    type_ref: Option<&TypeRef>,
    method_name: &str,
    expected: Option<&ExpectedCallable<'db>>,
    diagnose: bool,
) -> InferTy<'db> {
    if let Some(receiver) = receiver {
        vlie_inference_context::pcla::semi_fix_receiver(ctx, receiver);
    }
    let resolved_receiver = receiver.map(|r| {
        let ty = ctx.expr_ty(r);
        ctx.table.resolve_completely(ty, None, ctx.db)
    });
    let expected_first = expected
        .and_then(|e| e.params.as_deref())
        .and_then(|p| p.first().copied());
    let site = RefSite {
        expr_id,
        receiver,
        resolved_receiver,
        type_ref,
        method_name,
        expected_first_param: expected_first,
    };
    let CallableCandidates {
        candidates,
        constructor_failure,
        candidates_complete,
    } = collect_candidates::<Walk>(ctx, &site);

    if candidates.is_empty() {
        if diagnose
            && (candidates_complete
                || crate::callable_ref_candidates::has_api_hidden_target(ctx, &site))
        {
            match constructor_failure {
                Some(ConstructorFailure::Inaccessible {
                    owner,
                    member_index,
                    visibility,
                }) => {
                    if let Some(member_index) = member_index {
                        ctx.in_progress
                            .method_ref_resolutions
                            .insert(expr_id, Some((owner, member_index)));
                    } else {
                        ctx.in_progress
                            .path_resolutions
                            .insert(expr_id, ResolvedName::Type(owner));
                    }
                    vlie_inference_receiver_constraints::receiver_call_constraints::report_inaccessible_constructor(
                        ctx, expr_id, owner, visibility,
                    );
                }
                Some(ConstructorFailure::NonInstantiable(kind)) => {
                    let range = if matches!(
                        kind,
                        vlie_diagnostics::DiagnosticKind::KSealedClassInstantiated
                            | vlie_diagnostics::DiagnosticKind::KCallableReferenceLhsNotAClass
                    ) {
                        ctx.expr_diagnostic_range(expr_id)
                    } else {
                        ctx.selected_name_range(expr_id)
                    };
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::new(kind, range));
                }
                None => {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_diagnostics::Diagnostic::with_args(
                            vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                            ctx.selected_name_range(expr_id),
                            [SmolStr::new(method_name)],
                        ));
                }
            }
        }
        return ctx.error_ty();
    }

    if diagnose
        && let Some(range) =
            receiver.and_then(|r| vlie_inference_context::pcla::unfixed_explicit_receiver(ctx, r))
    {
        vlie_inference_context::pcla::report_stub_receiver(ctx, range);
    }

    let record_kt_ref_site = |ctx: &mut InferenceContext<'db>| {
        if !ctx.record_lowering_facts {
            return;
        }
        let (qual, bound) = if receiver.is_none() && type_ref.is_none() {
            (None, false)
        } else if let Some((q, is_bound)) =
            vlie_inference_invocation_checks::functional_argument_checks::method_ref_qualifier(
                ctx,
                expr_id,
                resolved_receiver,
            )
        {
            (Some(q), is_bound)
        } else {
            (resolved_receiver, receiver.is_some())
        };
        ctx.kotlin_reference_sites
            .insert(expr_id, (qual, bound, SmolStr::new(method_name)));
    };

    let Some(expected) = expected else {
        let ty = infer_standalone(ctx, expr_id, candidates);
        if !matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Error)) {
            record_kt_ref_site(ctx);
        }
        return ty;
    };

    let candidate_count = candidates.len();
    let all_known = candidates.iter().all(|c| c.signature_known);
    let fallback_single = (candidate_count == 1).then(|| candidates[0].clone());

    let matched: Vec<_> = candidates
        .into_iter()
        .filter_map(|c| match_candidate(ctx, c, expected))
        .collect();

    match select_matched(ctx, matched) {
        SelectionOutcome::Unique(winner) => {
            // A bound callable reference supplies a contravariant input
            // constraint to the referenced receiver's open type parameter.
            // Publish the selected relation while its target and original
            // parameter still have their distinct identities.
            if let Some(inputs) = &expected.params {
                for (&input, &formal) in inputs.iter().zip(&winner.params) {
                    if vlie_inference_context::utils::type_contains_any_postponed(ctx, formal)
                        && !vlie_inference_context::utils::type_contains_any_postponed(ctx, input)
                    {
                        vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected(
                            ctx, expr_id, input, formal, None,
                        );
                    }
                }
            }
            record_winner(ctx, expr_id, &winner);
            record_kt_ref_site(ctx);
            return InferTy::Resolved(result_type_for(ctx, &winner, Some(expected)));
        }
        SelectionOutcome::Ambiguous => {
            if diagnose && candidates_complete && all_known && target_is_concrete(ctx, expected) {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KOverloadResolutionAmbiguity,
                        ctx.expr_diagnostic_range(expr_id),
                        [SmolStr::new(method_name)],
                    ));
            }
            return ctx.error_ty();
        }
        SelectionOutcome::None => {}
    }

    // A single non-generic candidate that fails target matching still has
    // its declared reflective type. Only a successful match may adapt its
    // signature to the expected callable type.
    if let Some(single) = fallback_single
        && single.type_params.is_none()
    {
        let ty = infer_standalone(ctx, expr_id, vec![single]);
        record_kt_ref_site(ctx);
        return ty;
    }

    // Overloaded callable reference where concrete candidates fit no overload
    // of a concrete expected function type: report K11003 (`NONE_APPLICABLE`).
    if diagnose
        && candidate_count > 1
        && candidates_complete
        && all_known
        && target_is_concrete(ctx, expected)
    {
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::KInapplicableCandidate,
                ctx.expr_diagnostic_range(expr_id),
                [SmolStr::new(method_name)],
            ));
    }

    ctx.error_ty()
}

fn target_is_concrete<'db>(ctx: &InferenceContext<'db>, expected: &ExpectedCallable<'db>) -> bool {
    let params_concrete = expected
        .params
        .as_deref()
        .is_none_or(|ps| ps.iter().all(|p| is_concrete_type(ctx, *p)));
    let ret_concrete = expected.ret.is_none_or(|r| {
        is_concrete_type(ctx, r) || vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, r)
    });
    params_concrete && ret_concrete && !matches!(expected.kind, TargetKind::CallbackInputs)
}

fn record_winner<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    winner: &MatchedCandidate<'db>,
) {
    let _ret = winner.candidate.ret.read(ctx);
    if let Some(member) = winner.candidate.member {
        ctx.in_progress
            .method_ref_resolutions
            .insert(expr_id, Some(member));
    } else if let Some(class) = winner.candidate.ctor_class {
        ctx.in_progress
            .path_resolutions
            .insert(expr_id, ResolvedName::Type(class));
    }
    ctx.kotlin_callable_refs.insert(
        expr_id,
        meta_of_candidate(ctx, &winner.candidate, winner.adapted),
    );
}

fn meta_of_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
    adapted: bool,
) -> CallableRefMeta {
    let property_mutable = match candidate.kind {
        CallableKind::Property { mutable } => Some(mutable),
        CallableKind::Function | CallableKind::Constructor => None,
    };
    let accepts_nullable_receiver = candidate.extension_receiver.is_some_and(|r| {
        r.nullability(ctx.db) == vlie_type_model::Nullability::Nullable
            || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, r)
    });
    CallableRefMeta {
        property_mutable,
        adapted,
        accepts_nullable_receiver,
    }
}

fn infer_standalone<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    mut candidates: Vec<RefCandidate<'db>>,
) -> InferTy<'db> {
    if candidates.len() != 1 {
        let members: Vec<_> = candidates
            .iter()
            .filter(|c| !c.is_extension)
            .cloned()
            .collect();
        if members.len() == 1 {
            candidates = members;
        } else {
            return ctx.error_ty();
        }
    }
    let candidate = candidates.swap_remove(0);
    if candidate.type_params.is_some() {
        return ctx.error_ty();
    }
    let winner = MatchedCandidate {
        params: standalone_params(ctx, &candidate),
        ret: candidate.ret.probe(),
        suspend: candidate.suspend,
        candidate,
        adapted: false,
        omitted_defaults: 0,
    };
    record_winner(ctx, expr_id, &winner);
    InferTy::Resolved(result_type_for(ctx, &winner, None))
}

/// Whether the function `name` is a `suspend` one; `None` when neither its
/// source nor Kotlin metadata says.
pub(crate) fn is_suspend<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<bool> {
    if let Some((_, function)) = vlie_inference_context::utils::source_function(ctx, name) {
        return Some(
            function
                .modifiers
                .contains(vlie_item_tree::Modifiers::SUSPEND),
        );
    }
    let (owner, index) = member_of(ctx, name)?;
    let decl = ctx.type_decl(owner);
    decl.kotlin_member(index)?.function()?;
    let member = decl.member(ctx.db, index)?;
    Some(
        member
            .modifiers
            .contains(vlie_item_tree::Modifiers::SUSPEND),
    )
}

/// The class and member index a call of `function` records: a top-level
/// function is a member of its file's facade class.
pub(crate) fn member_of<'db>(
    ctx: &InferenceContext<'db>,
    function: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match *function {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => {
            let facade = vlie_declaration_index::source_facade(ctx.db, ctx.db.lookup_file(file)?)?;
            Some((facade, item_index))
        }
        _ => None,
    }
}

/// Whether `name` is an extension function or property, which is reached only
/// through its receiver, `String::f` or `x.p`, and never by its simple name.
pub fn is_extension<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    let Some((owner, index)) = member_of(ctx, name) else {
        return matches!(name, ResolvedName::Extension { .. });
    };
    match owner.origin(ctx.db) {
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => {
            let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) else {
                return false;
            };
            match members.get(index as usize) {
                Some(MemberItem::Method(function)) => function.receiver_type.is_some(),
                Some(MemberItem::Property(property)) => property.receiver_type.is_some(),
                _ => false,
            }
        }
        DeclOrigin::Source(file) => {
            let Some(file) = ctx.db.lookup_file(file) else {
                return false;
            };
            let decl = ctx.type_decl(owner);
            let tree = ctx.declarations(file);
            let receiver = if decl.is_kotlin_file_facade(ctx.db) {
                match tree.items.get(index as usize) {
                    Some(Item::Function(function)) => function.receiver_type.as_ref(),
                    Some(Item::Property(property)) => property.receiver_type.as_ref(),
                    _ => None,
                }
            } else {
                match vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))
                    .and_then(|class| class.members.get(index as usize))
                {
                    Some(MemberItem::Method(function)) => function.receiver_type.as_ref(),
                    Some(MemberItem::Property(property)) => property.receiver_type.as_ref(),
                    _ => None,
                }
            };
            receiver.is_some()
        }
        _ => ctx.type_decl(owner).kotlin_receiver_type(index).is_some(),
    }
}
