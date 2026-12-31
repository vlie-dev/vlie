// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate matching, parameter adaptation (omitted defaults, `vararg`,
//! `Unit` return coercion, `suspend` conversion), and selection for Kotlin
//! callable references.

use smallvec::SmallVec;
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::candidates::{CallableKind, RefCandidate};
use super::target::{BaseReflectionKind, ExpectedCallable, TargetKind};

/// A candidate that matched an expected target, with its instantiated and
/// adapted signature.
pub(super) struct MatchedCandidate<'db> {
    pub(super) candidate: RefCandidate<'db>,
    pub(super) params: Vec<Type<'db>>,
    pub(super) ret: Type<'db>,
    pub(super) suspend: bool,
    pub(super) adapted: bool,
    pub(super) omitted_defaults: usize,
}

/// Outcome of selecting among matched candidates for a Kotlin callable
/// reference.
pub(super) enum SelectionOutcome<'db> {
    Unique(Box<MatchedCandidate<'db>>),
    Ambiguous,
    None,
}

struct AlignedReceiver<'a, 'db> {
    receiver_param: Option<Type<'db>>,
    rest: &'a [Type<'db>],
    receiver_pair: Option<(Type<'db>, Type<'db>)>,
}

struct AlignedParams<'db> {
    formals: Vec<Type<'db>>,
    adapted: bool,
    omitted_defaults: usize,
}

pub(super) fn standalone_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
) -> Vec<Type<'db>> {
    let vararg_idx = vararg_index(candidate);
    let mut params = Vec::with_capacity(
        candidate.value_params.len() + usize::from(candidate.receiver_param.is_some()),
    );
    if let Some(recv) = candidate.receiver_param {
        params.push(recv);
    }
    for (i, &ty) in candidate.value_params.iter().enumerate() {
        if vararg_idx == Some(i) {
            let (_, array_ty) = vararg_elem_and_array(ctx, ty, candidate.vararg_is_element);
            params.push(array_ty);
        } else {
            params.push(ty);
        }
    }
    params
}

pub(super) fn match_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidate: RefCandidate<'db>,
    expected: &ExpectedCallable<'db>,
) -> Option<MatchedCandidate<'db>> {
    if !kind_fits_target(candidate.kind, &expected.kind) {
        return None;
    }

    let Some(exp_params) = expected.params.as_deref() else {
        return match_base_reflection(ctx, candidate, expected);
    };

    let AlignedReceiver {
        receiver_param,
        rest,
        receiver_pair,
    } = align_receiver(ctx, &candidate, exp_params)?;
    let alignments = align_params(ctx, &candidate, rest);
    for aligned in alignments {
        if let Some(matched) = match_aligned(
            ctx,
            candidate.clone(),
            expected,
            receiver_param,
            rest,
            receiver_pair,
            aligned,
        ) {
            return Some(matched);
        }
    }
    None
}

fn kind_fits_target(kind: CallableKind, target: &TargetKind<'_>) -> bool {
    match target {
        TargetKind::ReflectionProperty { mutable: req_mut } => {
            matches!(kind, CallableKind::Property { mutable } if !req_mut || mutable)
        }
        TargetKind::ReflectionFunction => !matches!(kind, CallableKind::Property { .. }),
        TargetKind::BaseReflection(base_kind) => match base_kind {
            BaseReflectionKind::KCallable => true,
            BaseReflectionKind::KFunction | BaseReflectionKind::KotlinFunction => {
                !matches!(kind, CallableKind::Property { .. })
            }
            BaseReflectionKind::KProperty => matches!(kind, CallableKind::Property { .. }),
            BaseReflectionKind::KMutableProperty => {
                matches!(kind, CallableKind::Property { mutable: true })
            }
        },
        TargetKind::Function | TargetKind::Sam(_) | TargetKind::CallbackInputs => true,
    }
}

fn match_base_reflection<'db>(
    ctx: &InferenceContext<'db>,
    candidate: RefCandidate<'db>,
    expected: &ExpectedCallable<'db>,
) -> Option<MatchedCandidate<'db>> {
    let db = ctx.db;
    if candidate.type_params.is_some() {
        return None;
    }
    if let Some((ext_recv, bound_recv)) = candidate.extension_receiver.zip(candidate.bound_receiver)
        && is_concrete_type(ctx, bound_recv)
        && !ext_recv.has_error(db)
        && !target_checker(ctx).is_assignable(bound_recv, ext_recv)
    {
        return None;
    }
    let params = standalone_params(ctx, &candidate);
    let ret = candidate.ret.probe();
    if !reflection_type_fits(ctx, &candidate, &params, ret, candidate.suspend, expected) {
        return None;
    }
    if let Some(exp_ret) = expected.ret
        && is_concrete_type(ctx, exp_ret)
        && !ret.has_error(db)
        && !target_checker(ctx).is_assignable(ret, exp_ret)
    {
        return None;
    }
    Some(MatchedCandidate {
        params,
        ret,
        suspend: candidate.suspend,
        adapted: false,
        omitted_defaults: 0,
        candidate,
    })
}

fn align_receiver<'a, 'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
    exp_params: &'a [Type<'db>],
) -> Option<AlignedReceiver<'a, 'db>> {
    let db = ctx.db;
    if let Some(recv_ty) = candidate.receiver_param {
        let (&first, rest) = exp_params.split_first()?;
        if is_concrete_type(ctx, first)
            && !recv_ty.has_error(db)
            && !target_checker(ctx).is_assignable(first, recv_ty)
        {
            return None;
        }
        let pair = candidate
            .extension_receiver
            .filter(|_| is_concrete_type(ctx, first))
            .map(|ext_recv| (ext_recv, first));
        Some(AlignedReceiver {
            receiver_param: Some(recv_ty),
            rest,
            receiver_pair: pair,
        })
    } else {
        let pair = candidate
            .extension_receiver
            .zip(candidate.bound_receiver)
            .filter(|(_, bound)| is_concrete_type(ctx, *bound));
        Some(AlignedReceiver {
            receiver_param: None,
            rest: exp_params,
            receiver_pair: pair,
        })
    }
}

fn match_aligned<'db>(
    ctx: &InferenceContext<'db>,
    candidate: RefCandidate<'db>,
    expected: &ExpectedCallable<'db>,
    receiver_param: Option<Type<'db>>,
    rest: &[Type<'db>],
    receiver_pair: Option<(Type<'db>, Type<'db>)>,
    aligned: AlignedParams<'db>,
) -> Option<MatchedCandidate<'db>> {
    let db = ctx.db;
    let mut paired_formals = aligned.formals;
    let mut adapted = aligned.adapted;
    let mut ret = candidate.ret.probe();

    if let Some(own) = &candidate.type_params {
        let mut pairs = Vec::with_capacity(paired_formals.len() + 1);
        if let Some(rp) = receiver_pair {
            pairs.push(rp);
        }
        for (&formal, &given) in paired_formals.iter().zip(rest) {
            if is_concrete_type(ctx, given) {
                pairs.push((formal, given));
            }
        }
        let coerce_unit = expected.ret.is_some_and(|exp_ret| {
            is_concrete_type(ctx, exp_ret)
                && crate::kotlin_view::is_unit(db, ctx.view, exp_ret)
                && !expected.kind.is_reflection()
        });
        let return_target = expected
            .ret
            .filter(|&exp_ret| is_concrete_type(ctx, exp_ret))
            .map(|exp_ret| (ret, exp_ret));
        let solve_with = |pairs: Vec<(Type<'db>, Type<'db>)>,
                          return_target: Option<(Type<'db>, Type<'db>)>| {
            super::super::solve::solve(
                ctx,
                &super::super::solve::Problem {
                    call: None,
                    owner: own.owner,
                    declared_bounds: own.bounds.clone(),
                    pairs,
                    return_target,
                    recorded: Vec::new(),
                    exact: Vec::new(),
                    mode: crate::infer::CompletionMode::Kotlin(
                        crate::infer::KotlinCompletionMode::Full,
                    ),
                    exceptions: Default::default(),
                },
            )
        };
        let sol = if coerce_unit {
            let first = solve_with(pairs.clone(), return_target);
            if first.inconsistent {
                adapted = true;
                solve_with(pairs, None)
            } else {
                first
            }
        } else {
            solve_with(pairs, return_target)
        };
        if sol.inconsistent {
            return None;
        }
        let solved = sol.types_or_error(db);
        paired_formals = paired_formals
            .into_iter()
            .map(|p| super::super::call::substitute_type_params(ctx, own.owner, p, &solved))
            .collect();
        ret = super::super::call::substitute_type_params(ctx, own.owner, ret, &solved);
    } else {
        let mut checker = target_checker(ctx);
        if let Some((ext_recv, actual_recv)) = receiver_pair
            && !ext_recv.has_error(db)
            && !checker.is_assignable(actual_recv, ext_recv)
        {
            return None;
        }
        for (&given, &formal) in rest.iter().zip(&paired_formals) {
            if is_concrete_type(ctx, given)
                && !formal.has_error(db)
                && !checker.is_assignable(given, formal)
            {
                return None;
            }
        }
    }

    for (&given, &formal) in rest.iter().zip(&paired_formals) {
        if is_concrete_type(ctx, given)
            && !formal.has_error(db)
            && super::super::call::type_contains_any_postponed(ctx, formal)
        {
            let mut bounds = Vec::new();
            super::super::call::extract_postponed_bindings(ctx, formal, given, &mut bounds);
            if !ctx.pcla.receiver_fits(db, &bounds) {
                return None;
            }
        }
    }

    if let Some(exp_ret) = expected.ret
        && is_concrete_type(ctx, exp_ret)
        && !ret.has_error(db)
    {
        let mut checker = target_checker(ctx);
        if !checker.is_assignable(ret, exp_ret) {
            if crate::kotlin_view::is_unit(db, ctx.view, exp_ret) && !expected.kind.is_reflection()
            {
                ret = exp_ret;
                adapted = true;
            } else {
                return None;
            }
        }
    }

    let mut suspend = candidate.suspend;
    if suspend && !expected.suspend {
        return None;
    }
    if !suspend && expected.suspend {
        if expected.kind.is_reflection() {
            return None;
        }
        suspend = true;
        adapted = true;
    }

    if expected.kind.is_reflection() && adapted {
        return None;
    }

    let params: Vec<Type<'db>> = receiver_param.into_iter().chain(paired_formals).collect();
    if expected.kind.is_reflection()
        && !reflection_type_fits(ctx, &candidate, &params, ret, suspend, expected)
    {
        return None;
    }

    Some(MatchedCandidate {
        candidate,
        params,
        ret,
        suspend,
        adapted,
        omitted_defaults: aligned.omitted_defaults,
    })
}

fn reflection_type_fits<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
    expected: &ExpectedCallable<'db>,
) -> bool {
    let db = ctx.db;
    let Some(target_ty) = expected.target_ty else {
        return true;
    };
    // Enforce invariant value type `V` on `KMutableProperty*` even when a
    // receiver type parameter in `target_ty` is still open.
    if matches!(
        expected.kind,
        TargetKind::ReflectionProperty { mutable: true }
            | TargetKind::BaseReflection(BaseReflectionKind::KMutableProperty)
    ) && let TypeKind::Applied { args, .. } = target_ty.kind(db)
        && let Some(TypeArg::Invariant(exp_v)) = args.last()
        && is_concrete_type(ctx, *exp_v)
        && !ret.has_error(db)
    {
        let mut checker = target_checker(ctx);
        if !checker.is_subtype(ret, *exp_v) || !checker.is_subtype(*exp_v, ret) {
            return false;
        }
    }
    if !is_concrete_type(ctx, target_ty) {
        return true;
    }
    let Some(reflected) = reflected_class_for(ctx, candidate, params, ret, suspend) else {
        return true;
    };
    target_checker(ctx).is_assignable(reflected, target_ty)
}

fn reflected_class_for<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Option<Type<'db>> {
    match candidate.kind {
        CallableKind::Property { mutable } => crate::subtype_checker::reflected_property_class(
            ctx.db,
            ctx.view,
            candidate.receiver_param,
            ret,
            mutable,
        ),
        CallableKind::Function | CallableKind::Constructor => {
            let fn_ty = Type::new(
                ctx.db,
                TypeKind::Function {
                    receiver: None,
                    params: params.into(),
                    ret,
                    suspend,
                },
                Nullability::NotNull,
            );
            crate::subtype_checker::reflected_function_class(ctx.db, ctx.view, fn_ty)
        }
    }
}

/// Produce candidate parameter alignments in priority order:
/// 1. The full declared signature (with any `vararg` slot taking its array
///    type, and trailing defaulted parameters optionally omitted).
/// 2. When a `vararg` parameter is present and every parameter after it has a
///    default value, element-wise `vararg` expansion (including zero elements).
fn align_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &RefCandidate<'db>,
    rest: &[Type<'db>],
) -> SmallVec<[AlignedParams<'db>; 2]> {
    let mut out = SmallVec::new();
    let vp = &candidate.value_params;
    let meta = candidate.param_meta.as_deref();
    let has_default = |i: usize| meta.and_then(|m| m.get(i)).is_some_and(|p| p.has_default);

    let Some((v_idx, &vararg_formal)) =
        vararg_index(candidate).and_then(|i| vp.get(i).map(|t| (i, t)))
    else {
        if rest.len() <= vp.len() && (rest.len()..vp.len()).all(has_default) {
            let omitted = vp.len() - rest.len();
            out.push(AlignedParams {
                formals: vp[..rest.len()].to_vec(),
                adapted: omitted > 0,
                omitted_defaults: omitted,
            });
        }
        return out;
    };

    let (elem, array_ty) = vararg_elem_and_array(ctx, vararg_formal, candidate.vararg_is_element);

    // Alignment 1: declared signature with `vararg` slot as its Kotlin array
    // type (handles non-trailing `vararg` with required or defaulted trailing
    // parameters, as well as direct `Array`/`IntArray` passing).
    if rest.len() <= vp.len() && (rest.len()..vp.len()).all(has_default) {
        let vararg_slot_ok = rest.get(v_idx).is_none_or(|&given| {
            !is_concrete_type(ctx, given)
                || crate::kotlin_view::array_element(ctx.db, ctx.view, given).is_some()
        });
        if vararg_slot_ok {
            let mut formals = Vec::with_capacity(rest.len());
            for (i, &ty) in vp[..rest.len()].iter().enumerate() {
                formals.push(if i == v_idx { array_ty } else { ty });
            }
            let omitted = vp.len() - rest.len();
            out.push(AlignedParams {
                formals,
                adapted: omitted > 0,
                omitted_defaults: omitted,
            });
        }
    }

    // Alignment 2: vararg element adaptation (0, 1, or N elements). Requires
    // every parameter after `v_idx` to have a default value.
    if ((v_idx + 1)..vp.len()).all(has_default) {
        let trailing_defaults = vp.len().saturating_sub(v_idx + 1);
        if rest.len() <= v_idx {
            if (rest.len()..v_idx).all(has_default) {
                let omitted_before = v_idx - rest.len();
                out.push(AlignedParams {
                    formals: vp[..rest.len()].to_vec(),
                    adapted: true,
                    omitted_defaults: omitted_before + trailing_defaults,
                });
            }
        } else {
            let mut formals = Vec::with_capacity(rest.len());
            formals.extend_from_slice(&vp[..v_idx]);
            formals.resize(rest.len(), elem);
            out.push(AlignedParams {
                formals,
                adapted: true,
                omitted_defaults: trailing_defaults,
            });
        }
    }

    out
}

fn vararg_index(candidate: &RefCandidate<'_>) -> Option<usize> {
    candidate
        .param_meta
        .as_deref()
        .and_then(|m| m.iter().position(|p| p.is_vararg))
        .filter(|&i| i < candidate.value_params.len())
        .or_else(|| {
            candidate
                .varargs
                .then(|| candidate.value_params.len().checked_sub(1))
                .flatten()
        })
}

fn vararg_elem_and_array<'db>(
    ctx: &InferenceContext<'db>,
    formal: Type<'db>,
    vararg_is_element: bool,
) -> (Type<'db>, Type<'db>) {
    if vararg_is_element {
        let array = crate::kotlin_view::vararg_parameter(ctx.db, ctx.view, formal);
        (formal, array)
    } else {
        let elem = crate::kotlin_view::array_element(ctx.db, ctx.view, formal).unwrap_or(formal);
        let array = crate::kotlin_view::vararg_parameter(ctx.db, ctx.view, elem);
        (elem, array)
    }
}

pub(super) fn select_matched<'db>(
    ctx: &InferenceContext<'db>,
    mut matched: Vec<MatchedCandidate<'db>>,
) -> SelectionOutcome<'db> {
    if matched.is_empty() {
        return SelectionOutcome::None;
    }
    if matched.len() == 1 {
        return match matched.pop() {
            Some(winner) => SelectionOutcome::Unique(Box::new(winner)),
            None => SelectionOutcome::None,
        };
    }
    if matched.iter().any(|m| !m.adapted) {
        matched.retain(|m| !m.adapted);
    }
    if matched.iter().any(|m| !m.candidate.is_extension) {
        matched.retain(|m| !m.candidate.is_extension);
    }
    if let Some(min_omitted) = matched.iter().map(|m| m.omitted_defaults).min() {
        matched.retain(|m| m.omitted_defaults == min_omitted);
    }
    if matched.len() == 1 {
        return match matched.pop() {
            Some(winner) => SelectionOutcome::Unique(Box::new(winner)),
            None => SelectionOutcome::None,
        };
    }
    let rank = |m: &MatchedCandidate<'db>| (m.candidate.type_params.is_some(), m.candidate.varargs);
    let selected = matched.iter().enumerate().position(|(i, a)| {
        matched.iter().enumerate().all(|(j, b)| {
            if i == j {
                return true;
            }
            if a.candidate.member.is_some() && a.candidate.member == b.candidate.member {
                return true;
            }
            let a_ge_b = at_least_as_specific(ctx, a, b);
            let b_ge_a = at_least_as_specific(ctx, b, a);
            a_ge_b && (!b_ge_a || rank(a) < rank(b))
        })
    });
    match selected {
        Some(idx) => SelectionOutcome::Unique(Box::new(matched.swap_remove(idx))),
        None => SelectionOutcome::Ambiguous,
    }
}

fn at_least_as_specific<'db>(
    ctx: &InferenceContext<'db>,
    a: &MatchedCandidate<'db>,
    b: &MatchedCandidate<'db>,
) -> bool {
    if a.params.len() != b.params.len() {
        return false;
    }
    let base_rigid = crate::walk::resolve::rigid_type_param_owners(ctx);
    let rigid = if let Some(own) = &a.candidate.type_params {
        let mut cloned = rustc_hash::FxHashSet::clone(base_rigid);
        cloned.insert(own.owner);
        std::sync::Arc::new(cloned)
    } else {
        std::sync::Arc::clone(base_rigid)
    };
    let mut checker = SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid);
    // The written qualifier supplies the reference's first parameter, but
    // the declarations' extension receivers still compete in specificity.
    let receiver = a
        .candidate
        .extension_receiver
        .zip(b.candidate.extension_receiver);
    super::super::kotlin_call::signature_types_at_least_as_specific(
        ctx,
        &mut checker,
        b.candidate.type_params.as_ref(),
        receiver
            .into_iter()
            .chain(a.params.iter().copied().zip(b.params.iter().copied())),
    )
}

pub(super) fn result_type_for<'db>(
    ctx: &InferenceContext<'db>,
    matched: &MatchedCandidate<'db>,
    expected: Option<&ExpectedCallable<'db>>,
) -> Type<'db> {
    let db = ctx.db;
    let takes_receiver = expected.is_some_and(|e| e.takes_receiver);
    let mut params_iter = matched.params.iter().copied();
    let receiver = takes_receiver.then(|| params_iter.next()).flatten();
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: params_iter.collect(),
            ret: matched.ret,
            suspend: matched.suspend,
        },
        Nullability::NotNull,
    );
    match expected.map(|expected| &expected.kind) {
        Some(TargetKind::Sam(sam_ty)) => {
            if super::super::func::sam_return_is_unsolved(ctx, *sam_ty) {
                fn_ty
            } else {
                *sam_ty
            }
        }
        None => standalone_type(ctx, matched, fn_ty),
        Some(
            TargetKind::ReflectionFunction
            | TargetKind::ReflectionProperty { .. }
            | TargetKind::BaseReflection(_),
        ) => reflected_class_for(
            ctx,
            &matched.candidate,
            &matched.params,
            matched.ret,
            matched.suspend,
        )
        .unwrap_or(fn_ty),
        Some(TargetKind::Function | TargetKind::CallbackInputs) => fn_ty,
    }
}

/// Check a reference against its target with enclosing declaration variables
/// fixed, as required by Kotlin callable reference applicability. Only the
/// referenced declaration's own inference variables can be instantiated.
pub(super) fn target_checker<'db>(ctx: &InferenceContext<'db>) -> SubtypeChecker<'db> {
    SubtypeChecker::with_rigid(
        ctx.db,
        ctx.view,
        std::sync::Arc::clone(super::super::resolve::rigid_type_param_owners(ctx)),
    )
}

/// The type of a reference that no target converts: its reflection class. A
/// reference to an extension function is an extension function type too,
/// `KFunction2<Int, String, String> & Int.(String) -> String`: it has the
/// members of the one and is called on a receiver as the other.
fn standalone_type<'db>(
    ctx: &InferenceContext<'db>,
    matched: &MatchedCandidate<'db>,
    function: Type<'db>,
) -> Type<'db> {
    let Some(reflected) = reflected_class_for(
        ctx,
        &matched.candidate,
        &matched.params,
        matched.ret,
        matched.suspend,
    ) else {
        return function;
    };
    let candidate = &matched.candidate;
    let is_extension = candidate.is_extension
        && candidate.kind == CallableKind::Function
        && candidate.receiver_param.is_some();
    let mut params = matched.params.iter().copied();
    let receiver = is_extension.then(|| params.next()).flatten();
    if receiver.is_none() {
        return reflected;
    }
    let extension = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver,
            params: params.collect(),
            ret: matched.ret,
            suspend: matched.suspend,
        },
        Nullability::NotNull,
    );
    Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([reflected, extension])),
        Nullability::NotNull,
    )
}

pub(super) fn is_concrete_type<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    !super::super::func::type_is_unsolved(ctx, ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_fits_target_enforces_reflection_families() {
        let fn_kind = CallableKind::Function;
        let ctor_kind = CallableKind::Constructor;
        let val_prop = CallableKind::Property { mutable: false };
        let var_prop = CallableKind::Property { mutable: true };

        assert!(kind_fits_target(fn_kind, &TargetKind::ReflectionFunction));
        assert!(kind_fits_target(ctor_kind, &TargetKind::ReflectionFunction));
        assert!(!kind_fits_target(val_prop, &TargetKind::ReflectionFunction));
        assert!(!kind_fits_target(var_prop, &TargetKind::ReflectionFunction));

        let ro_prop = TargetKind::ReflectionProperty { mutable: false };
        let mut_prop = TargetKind::ReflectionProperty { mutable: true };
        assert!(!kind_fits_target(fn_kind, &ro_prop));
        assert!(!kind_fits_target(ctor_kind, &ro_prop));
        assert!(kind_fits_target(val_prop, &ro_prop));
        assert!(kind_fits_target(var_prop, &ro_prop));
        assert!(!kind_fits_target(val_prop, &mut_prop));
        assert!(kind_fits_target(var_prop, &mut_prop));

        let k_callable = TargetKind::BaseReflection(BaseReflectionKind::KCallable);
        let k_fn = TargetKind::BaseReflection(BaseReflectionKind::KFunction);
        let kt_fn = TargetKind::BaseReflection(BaseReflectionKind::KotlinFunction);
        let k_prop = TargetKind::BaseReflection(BaseReflectionKind::KProperty);
        let k_mut_prop = TargetKind::BaseReflection(BaseReflectionKind::KMutableProperty);

        for kind in [fn_kind, ctor_kind, val_prop, var_prop] {
            assert!(kind_fits_target(kind, &k_callable));
        }
        assert!(kind_fits_target(fn_kind, &k_fn));
        assert!(kind_fits_target(ctor_kind, &k_fn));
        assert!(!kind_fits_target(val_prop, &k_fn));
        assert!(!kind_fits_target(var_prop, &k_fn));
        assert!(kind_fits_target(fn_kind, &kt_fn));
        assert!(!kind_fits_target(val_prop, &kt_fn));
        assert!(!kind_fits_target(fn_kind, &k_prop));
        assert!(kind_fits_target(val_prop, &k_prop));
        assert!(kind_fits_target(var_prop, &k_prop));
        assert!(!kind_fits_target(fn_kind, &k_mut_prop));
        assert!(!kind_fits_target(val_prop, &k_mut_prop));
        assert!(kind_fits_target(var_prop, &k_mut_prop));
    }

    #[test]
    fn unbound_extension_ref_rejects_unrelated_first_param() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubA) -> SubA = SubA::ext }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "open class Base\n\
             class SubA : Base\n\
             class SubB : Base\n\
             fun Base.ext(): SubA = SubA()\n\
             fun use() { val f: (SubB) -> SubA = SubA::ext }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::KTypeMismatch),
            "expected SubA::ext to reject (SubB) -> SubA, got {bad_diags:?}"
        );
    }

    #[test]
    fn unparameterized_list_member_ref_rejects_nullable_receiver() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>) -> Size = BoxList::size }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Item\n\
             class Size\n\
             interface BoxList<out E> { val size: Size }\n\
             fun use() { val f: (BoxList<Item>?) -> Size = BoxList::size }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags
                .iter()
                .any(|d| d.kind == vlie_common::DiagnosticKind::KTypeMismatch),
            "expected BoxList::size to reject (BoxList<Item>?) -> Size, got {bad_diags:?}"
        );
    }

    #[test]
    fn bound_nullable_receiver_prefers_nullable_extension() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResA = s::ext }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected no diagnostics, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "class Target\n\
             class ResA\n\
             class ResB\n\
             fun Target?.ext(): ResA = ResA()\n\
             fun Target.ext(): ResB = ResB()\n\
             fun use(s: Target?) { val f: () -> ResB = s::ext }",
        );
        bad_db.seal_workspace();
        let bad_diags = crate::type_diagnostics(bad_db.db(), bad_sf);
        assert!(
            bad_diags.iter().any(|d| matches!(
                d.kind,
                vlie_common::DiagnosticKind::KTypeMismatch
                    | vlie_common::DiagnosticKind::KInapplicableCandidate
            )),
            "expected nullable s::ext to reject () -> ResB (resolving only Target?.ext), got {bad_diags:?}"
        );
    }

    #[test]
    fn annotation_class_with_same_named_function_resolves_callable_candidate() {
        let (mut ok_db, ok_sf) = vlie_salsa::TestDb::single_kotlin(
            "annotation class Foo\n\
             fun Foo(): Int = 1\n\
             fun use(): Int { val f: () -> Int = ::Foo; return f() }",
        );
        ok_db.seal_workspace();
        let ok_diags = crate::type_diagnostics(ok_db.db(), ok_sf);
        assert!(
            ok_diags.is_empty(),
            "expected ::Foo to resolve fun Foo() without K06012, got {ok_diags:?}"
        );

        let (mut bad_db, bad_sf) = vlie_salsa::TestDb::single_kotlin(
            "annotation class Ann\n\
             class Outer { annotation class NestedAnn }\n\
             fun use() { val a = ::Ann; val b = Outer::NestedAnn }",
        );
        bad_db.seal_workspace();
        let k06012_count = crate::type_diagnostics(bad_db.db(), bad_sf)
            .iter()
            .filter(|d| d.kind == vlie_common::DiagnosticKind::KCallableReferenceLhsNotAClass)
            .count();
        assert_eq!(k06012_count, 2);
    }

    #[test]
    fn generic_producer_ref_targeting_unit_infers_cleanly() {
        let (mut tdb, sf) = vlie_salsa::TestDb::single_kotlin(
            "fun <T> make(): T = make()\n\
             fun <T> id(x: T): T = x\n\
             fun use() {\n\
                 val f: () -> Unit = ::make\n\
                 val g: (Int) -> Unit = ::id\n\
             }",
        );
        tdb.seal_workspace();
        let db = tdb.db();
        let func = vlie_hir::FunctionLoc::of_member(
            db,
            sf.file_id(db),
            vlie_def::ItemLoc::top_level(2),
            0,
        );
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::import_map::file_import_map(db, sf);
        let mut ctx = InferenceContext::new(db, func, bwsm, fim);
        super::super::super::entry::walk_body(&mut ctx);
        assert!(
            ctx.in_progress.diagnostics.is_empty(),
            "expected no diagnostics, got {:?}",
            ctx.in_progress.diagnostics
        );

        let mut make_adapted = None;
        let mut id_adapted = None;
        for (id, expr) in ctx.bwsm.body.exprs.iter() {
            if let vlie_hir::Expr::MethodRef { method_name, .. } = expr {
                let meta = ctx.kotlin_callable_refs.get(&id).copied();
                match method_name.as_str() {
                    "make" => make_adapted = meta.map(|m| m.adapted),
                    "id" => id_adapted = meta.map(|m| m.adapted),
                    _ => {}
                }
            }
        }
        assert_eq!(
            make_adapted,
            Some(false),
            "::make targeting () -> Unit should infer T = Unit without Unit coercion"
        );
        assert_eq!(
            id_adapted,
            Some(true),
            "::id targeting (Int) -> Unit should retry without return_target and adapt to Unit"
        );
    }
}
