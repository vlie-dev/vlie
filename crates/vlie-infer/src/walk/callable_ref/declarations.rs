// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local-function and constructor candidate collection for Kotlin callable
//! references.

use vlie_common::DiagnosticKind;
use vlie_def::{DeclKind, KotlinValueParam, Modifiers, TypeRef, Visibility};
use vlie_hir::Expr;
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::{InferenceContext, resolve_type_ref_with_type_params};
use crate::walk::candidate::{CandidateResult, OwnTypeParams};

use super::candidates::{
    CallableKind, RefCandidate, compute_signature_known, from_function_candidate,
};

/// Build a candidate for a declared Kotlin local or captured function
/// (including generic local functions), returning `None` for local extension
/// functions or unreadable bindings.
pub(super) fn local_function_candidate<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
) -> Option<RefCandidate<'db>> {
    let db = ctx.db;
    let (bws, binding) = match *resolved {
        ResolvedName::Local(binding) => (ctx.bwsm.clone(), binding),
        ResolvedName::Captured { owner, binding } => (vlie_hir::function_body(db, owner), binding),
        _ => return None,
    };
    let local_expr = super::super::call::local_function(&bws, binding)?;
    let Expr::Lambda {
        params,
        param_types,
        return_type,
        signature,
        ..
    } = &bws.body.exprs[local_expr]
    else {
        return None;
    };
    if signature
        .as_ref()
        .is_some_and(|s| s.receiver_type.is_some())
    {
        return None;
    }
    let fn_ty = match resolved {
        ResolvedName::Local(b) => ctx.binding_types.get(b).cloned(),
        ResolvedName::Captured { .. } => {
            super::super::call::declared_value_callee_type(ctx, resolved)
        }
        _ => None,
    };
    let (fallback_params, fallback_ret, suspend) = match fn_ty {
        Some(InferTy::Resolved(ty)) => match super::peel_alias(db, ty).kind(db) {
            TypeKind::Function {
                receiver: None,
                params,
                ret,
                suspend,
            } => (Some(params.to_vec()), *ret, *suspend),
            _ => return None,
        },
        _ => (None, Type::new_error(db), false),
    };
    let param_meta = Some(super::super::call::local_function_parameters(
        &bws,
        binding,
        params.len(),
    ));
    if let Some(sig) = signature.as_deref()
        && !sig.type_params.is_empty()
    {
        return generic_local_function_candidate(
            ctx,
            &bws.body.bindings[binding].name,
            param_types,
            return_type.as_ref(),
            sig,
            param_meta,
            fallback_ret,
            suspend,
        );
    }
    let value_params = fallback_params?;
    let varargs = param_meta
        .as_ref()
        .is_some_and(|ps| ps.iter().any(|p| p.is_vararg));
    let signature_known =
        !fallback_ret.has_error(db) && !value_params.iter().any(|p| p.has_error(db));
    Some(RefCandidate {
        member: None,
        receiver_param: None,
        value_params,
        param_meta,
        vararg_is_element: false,
        varargs,
        ret: CandidateResult::declared(fallback_ret),
        type_params: None,
        extension_receiver: None,
        bound_receiver: None,
        suspend,
        kind: CallableKind::Function,
        is_extension: false,
        signature_known,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "unpacks local generic function HIR signature parts into a RefCandidate"
)]
fn generic_local_function_candidate<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
    param_types: &[Option<TypeRef>],
    return_type: Option<&TypeRef>,
    sig: &vlie_hir::FunctionSignature<'db>,
    param_meta: Option<Vec<KotlinValueParam>>,
    fallback_ret: Type<'db>,
    suspend: bool,
) -> Option<RefCandidate<'db>> {
    let db = ctx.db;
    let owner = TypeId::new(
        db,
        DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("<kt-local-fun-ref>", &[name]),
    );
    let tp_names_owned: Vec<(String, u16)> = sig
        .type_params
        .iter()
        .enumerate()
        .map(|(i, tp)| (tp.name.to_string(), i as u16))
        .collect();
    let tp_names: Vec<(&str, u16)> = tp_names_owned
        .iter()
        .map(|(n, i)| (n.as_str(), *i))
        .collect();
    let resolve_ty = |tr: &TypeRef| {
        let ty = resolve_type_ref_with_type_params(db, ctx.fim(), tr, &tp_names, owner, None);
        crate::context::canonicalize_type_in_view(db, ctx.view, ty)
    };
    let bounds: Vec<Vec<Type<'db>>> = sig
        .type_params
        .iter()
        .map(|tp| tp.bounds.iter().map(&resolve_ty).collect())
        .collect();
    let own = OwnTypeParams {
        owner,
        names: sig
            .type_params
            .iter()
            .map(|tp| smol_str::SmolStr::new(tp.name.as_str()))
            .collect(),
        bounds,
        rigid_params: None,
    };
    let value_params: Vec<Type<'db>> = param_types
        .iter()
        .map(|opt| {
            opt.as_ref()
                .map_or_else(|| Type::new_error(db), &resolve_ty)
        })
        .collect();
    let ret = return_type.map_or(fallback_ret, &resolve_ty);
    let varargs = sig.vararg.is_some();
    let signature_known = compute_signature_known(db, ret, &value_params, None, None, Some(&own));
    Some(RefCandidate {
        member: None,
        receiver_param: None,
        value_params,
        param_meta,
        vararg_is_element: true,
        varargs,
        ret: CandidateResult::declared(ret),
        type_params: Some(own),
        extension_receiver: None,
        bound_receiver: None,
        suspend,
        kind: CallableKind::Function,
        is_extension: false,
        signature_known,
    })
}

/// Why a known constructor declaration cannot answer a callable reference.
#[derive(Copy, Clone)]
pub(super) enum ConstructorFailure<'db> {
    Inaccessible {
        owner: TypeId<'db>,
        member_index: Option<u32>,
        visibility: Visibility,
    },
    NonInstantiable(DiagnosticKind),
}

/// Collect accessible constructor references for `class`, attaching `outer`
/// for inner classes and preserving constructor-owned and class type
/// parameters via `call::kotlin_constructor_candidates`.
/// Return the reason a known constructor was rejected for diagnostics.
pub(super) fn collect_class_constructors_with_outer<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    receiver_param: Option<Type<'db>>,
    outer: Option<Type<'db>>,
    out: &mut Vec<RefCandidate<'db>>,
) -> Option<ConstructorFailure<'db>> {
    let db = ctx.db;
    let decl = ctx.type_decl(class);
    let local = vlie_hir::local_class_item(db, class);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(db), |c| c.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(db), |c| c.modifiers);
    if !matches!(
        kind,
        DeclKind::Class | DeclKind::Record | DeclKind::ValueClass
    ) {
        return None;
    }
    let constructors = super::super::call::kotlin_constructor_candidates(ctx, class, outer);
    let non_instantiable = if modifiers.is_sealed() {
        Some(DiagnosticKind::KSealedClassInstantiated)
    } else if modifiers.contains(Modifiers::ABSTRACT) {
        Some(DiagnosticKind::KAbstractClassInstantiated)
    } else {
        None
    };
    let mut hidden = None;
    let mut non_instantiable_failure = None;
    for mut cand in constructors
        .available
        .into_iter()
        .chain(constructors.rejected)
    {
        if let Some((_, visibility)) = constructors
            .reference_hidden
            .iter()
            .find(|(name, _)| *name == cand.name)
        {
            hidden.get_or_insert(ConstructorFailure::Inaccessible {
                owner: class,
                member_index: match cand.name {
                    ResolvedName::Member { member_index, .. } => Some(member_index),
                    _ => None,
                },
                visibility: *visibility,
            });
            continue;
        }
        if let Some(kind) = non_instantiable {
            non_instantiable_failure = Some(ConstructorFailure::NonInstantiable(kind));
            continue;
        }
        // `Candidate::of` on a non-generic constructor leaves `ret` as `Error`
        // (source) or `Unit` (bytecode `<init>`); replace any non-class result
        // with the constructed class type while preserving
        // `diamond_constructor_candidates` results.
        if !matches!(cand.result.probe().kind(db), TypeKind::Applied { base, .. } if *base == class)
        {
            cand.result =
                CandidateResult::declared(super::super::resolve::identity_class_type(ctx, class));
        }
        if let Some(outer_ty) = outer {
            cand.result = cand.result.map(|ty| {
                let ty = crate::context::substitute_enclosing(db, Some(outer_ty), ty);
                match ty.kind(db) {
                    TypeKind::Applied { base, args, .. } => Type::new(
                        db,
                        TypeKind::Applied {
                            base: *base,
                            args: args.clone(),
                            outer: Some(outer_ty),
                        },
                        ty.nullability(db),
                    ),
                    _ => ty,
                }
            });
        }
        out.push(from_function_candidate(
            ctx,
            cand,
            receiver_param,
            None,
            CallableKind::Constructor,
            false,
        ));
    }
    non_instantiable_failure.or(hidden)
}
