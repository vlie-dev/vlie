// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local-function and constructor candidate collection for Kotlin callable
//! references.

use vlie_binary_declarations::KotlinValueParam;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_item_tree::{Modifiers, TypeRef, Visibility};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, resolve_type_ref_with_type_params_scoped};
use vlie_inference_context::state::{CandidateResult, OwnTypeParams};

use crate::callable_ref_candidates::{
    CallableKind, RefCandidate, compute_signature_known, from_function_candidate,
};

/// Build a candidate for a declared Kotlin local or captured function
/// (including generic local functions), returning `None` for local extension
/// functions or unreadable bindings.
pub(crate) fn local_function_candidate<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
) -> Option<RefCandidate<'db>> {
    let db = ctx.db;
    let (owner_func, bws, binding) = match *resolved {
        ResolvedName::Local(binding) => (ctx.func, ctx.bwsm.clone(), binding),
        ResolvedName::Captured { owner, binding } => {
            (owner, vlie_hir_queries::function_body(db, owner), binding)
        }
        _ => return None,
    };
    let local_expr = vlie_inference_receiver_lookup::call_site::local_function(&bws, binding)?;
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
            vlie_inference_candidate_preparation::candidate_preparation::declared_value_callee_type(
                ctx, resolved,
            )
        }
        _ => None,
    };
    let (fallback_params, fallback_ret, suspend) = match fn_ty {
        Some(InferTy::Resolved(ty)) => match ty.kind(db) {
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
    let param_meta = Some(
        vlie_inference_type_attribution::invocation_types::local_function_parameters(
            &bws,
            binding,
            params.len(),
        ),
    );
    if let Some(sig) = signature.as_deref()
        && !sig.type_params.is_empty()
    {
        let at = matches!(resolved, ResolvedName::Local(_))
            .then(|| ctx.expr_position(local_expr))
            .flatten();
        return generic_local_function_candidate(
            ctx,
            owner_func,
            binding,
            at,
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
        ctor_class: None,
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
    owner_func: vlie_hir_queries::FunctionLoc<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    at: Option<rowan::TextSize>,
    name: &str,
    param_types: &[Option<TypeRef>],
    return_type: Option<&TypeRef>,
    sig: &vlie_hir_queries::FunctionSignature<'db>,
    param_meta: Option<Vec<KotlinValueParam>>,
    fallback_ret: Type<'db>,
    suspend: bool,
) -> Option<RefCandidate<'db>> {
    let db = ctx.db;
    let scope_key = format!(
        "{:?}/{:?}/{:?}/{:?}/{}",
        owner_func.file(db),
        owner_func.item_loc(db),
        owner_func.owner(db),
        owner_func.inner(db),
        binding.into_raw().into_u32(),
    );
    let owner = TypeId::new(
        db,
        DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("<kt-local-fun-ref>", &[scope_key.as_str(), name]),
    );
    let tp_names: Vec<(&str, u16)> = sig
        .type_params
        .iter()
        .enumerate()
        .map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect::<Option<_>>()?;
    let enclosing_owner =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
    let cls_tp_arc = enclosing_owner
        .map(|o| vlie_hir_queries::class_type_params(db, ctx.view, o))
        .unwrap_or_default();
    let cls_tp_names: Vec<(&str, u16)> = cls_tp_arc
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let enclosing = enclosing_owner.map(|o| (cls_tp_names.as_slice(), o));
    let parameters = vlie_declaration_index::TypeParameterScope::for_file(db, ctx.fim().file);
    let local_lookup = |ident: &str| {
        if let Some(found) = vlie_type_hierarchy::supertypes::body_scope_name(
            db,
            ctx.view,
            ctx.func,
            &ctx.bwsm.body,
            parameters,
            ident,
            at,
        ) {
            return Some(found);
        }
        let probe = TypeRef::named([], vlie_item_tree::Name::new(ident));
        match vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, &probe, at)
            .kind(db)
        {
            TypeKind::TypeParam { owner, index } => {
                Some(vlie_inference_context::context::BodyTypeName::TypeVariable {
                    owner: *owner,
                    index: *index,
                })
            }
            _ => None,
        }
    };
    let resolve_ty = |tr: &TypeRef| {
        let ty = resolve_type_ref_with_type_params_scoped(
            db,
            ctx.fim(),
            tr,
            &tp_names,
            owner,
            enclosing,
            Some(&local_lookup),
        );
        vlie_inference_context::context::canonicalize_type_in_view(db, ctx.view, ty)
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
        ctor_class: None,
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
pub(crate) enum ConstructorFailure<'db> {
    Inaccessible {
        owner: TypeId<'db>,
        member_index: Option<u32>,
        visibility: Visibility,
    },
    NonInstantiable(DiagnosticKind),
}

/// Collect accessible constructor references for `class`, attaching `outer`
/// for inner classes and preserving constructor-owned and class type
/// parameters via `vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructor_candidates`.
/// Return the reason a known constructor was rejected for diagnostics.
pub(crate) fn collect_class_constructors_with_outer<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    receiver_param: Option<Type<'db>>,
    outer: Option<Type<'db>>,
    out: &mut Vec<RefCandidate<'db>>,
) -> Option<ConstructorFailure<'db>> {
    let db = ctx.db;
    let decl = ctx.type_decl(class);
    let local = vlie_hir_queries::local_class_item(db, class);
    let kind = local
        .as_ref()
        .map_or_else(|| decl.kind(db), |c| c.kind.into());
    let modifiers = local
        .as_ref()
        .map_or_else(|| decl.modifiers(db), |c| c.modifiers);
    if kind == DeclKind::AnnotationDecl {
        return Some(ConstructorFailure::NonInstantiable(
            DiagnosticKind::KCallableReferenceLhsNotAClass,
        ));
    }
    if !matches!(
        kind,
        DeclKind::Class | DeclKind::Record | DeclKind::ValueClass
    ) {
        return None;
    }
    let constructors =
        vlie_inference_candidate_preparation::candidate_preparation::kotlin_constructor_candidates(
            ctx, class, outer,
        );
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
            cand.result = CandidateResult::declared(
                vlie_inference_type_attribution::member_type_projection::identity_class_type(
                    ctx, class,
                ),
            );
        }
        if let Some(outer_ty) = outer {
            cand.result = cand.result.map(|ty| {
                let ty =
                    vlie_inference_context::context::substitute_enclosing(db, Some(outer_ty), ty);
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
