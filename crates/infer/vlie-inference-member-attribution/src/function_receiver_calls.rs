// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finds callable receiver invocations and checks their receiver parameters.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::{Candidate, CandidateResult, TypeArgFit};

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;

/// The ways the call `call` can call a value of the function type `value`,
/// each as a candidate: `T.(P) -> R` takes its receiver as the first argument
/// and, where an implicit receiver is a `T`, from there. A call that writes
/// `invoke` calls the member of that name every function type has.
pub fn function_invocations<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    value: Type<'db>,
) -> Vec<Candidate<'db>> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return Vec::new();
    };
    let class =
        vlie_declaration_index::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, "Function")
            .map_or_else(
                || ResolvedName::Package(vlie_item_tree::PackageName(Box::default())),
                ResolvedName::Type,
            );
    let invoke = |params: Vec<Type<'db>>| Candidate {
        dispatch: None,
        extended: None,
        name: class.clone(),
        method_name: smol_str::SmolStr::new_static(ConventionName::Invoke.as_str()),
        type_params: None,
        params,
        kotlin_mapping: None,
        result: CandidateResult::declared(*ret),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        called_on: Some(value),
    };
    let Some(receiver) = receiver else {
        return vec![invoke(params.to_vec())];
    };
    let written = std::iter::once(*receiver).chain(params.iter().copied());
    let mut invocations = vec![invoke(written.collect())];
    if let Some(actual) =
        vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, call)
            .into_iter()
            .find(|&actual| {
                vlie_inference_receiver_constraints::extension_receiver_match::receiver_accepts(
                    ctx, *receiver, actual,
                )
            })
    {
        let mut implicit = invoke(params.to_vec());
        implicit.extended = Some(*receiver);
        implicit.called_on = Some(actual);
        invocations.push(implicit);
    }
    invocations
}

/// The parameters and result of a receiver-function value when its receiver
/// slot accepts `receiver`. The value's own nullability is checked by the
/// invocation path.
pub fn receiver_function_params<'db>(
    ctx: &InferenceContext<'db>,
    value: Type<'db>,
    receiver: Type<'db>,
) -> Option<(&'db [Type<'db>], Type<'db>)> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver: Some(formal),
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return None;
    };
    let may_be_null = |ty: Type<'db>| {
        ty.nullability(ctx.db) == Nullability::Nullable
            || vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, ty)
    };
    if may_be_null(receiver) && !may_be_null(*formal) {
        return None;
    }
    let unread = |ty: Type<'db>| ty.has_error(ctx.db) || ty.has_solver_state(ctx.db);
    // The classes of the receiver's bounds, and then its type arguments.
    let accepts = vlie_inference_receiver_constraints::extension_receiver_match::receiver_accepts(
        ctx, *formal, receiver,
    ) && (unread(receiver)
        || unread(*formal)
        || vlie_type_relations::SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                .clone(),
        )
        .is_assignable(receiver, *formal));
    accepts.then_some((&params[..], *ret))
}

/// Whether `value` can be called as `receiver.value(...)` on a receiver of
/// type `actual`: its type is a function type with a receiver that takes it,
/// which no class can have for a supertype, or isn't known.
pub fn takes_receiver<'db>(
    ctx: &InferenceContext<'db>,
    value: &InferTy<'db>,
    actual: Type<'db>,
) -> bool {
    let InferTy::Resolved(ty) = value else {
        return matches!(value, InferTy::Var(_));
    };
    let mut pending: smallvec::SmallVec<[Type<'db>; 4]> = smallvec::smallvec![*ty];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if visited.len() >= 64 || !visited.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Function {
                receiver: Some(receiver),
                ..
            } if vlie_inference_receiver_constraints::extension_receiver_match::receiver_accepts(
                ctx, *receiver, actual,
            ) =>
            {
                return true;
            }
            TypeKind::Flexible { lower, upper } => pending.extend([*lower, *upper]),
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Error | TypeKind::InferVar { .. } => return true,
            _ => {}
        }
    }
    false
}
