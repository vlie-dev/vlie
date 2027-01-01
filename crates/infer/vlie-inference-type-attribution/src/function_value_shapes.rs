// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Identifies callable and extension-function types and their parameter shapes.

use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.
use vlie_inference_receiver_lookup::callable_type::unwrap_callable_type;

/// The function type as which a value of the type `value` is called on a
/// receiver: for a reference to an extension function, the one it is besides
/// its reflection class, and the flexible lower bound or the value itself otherwise.
pub fn extension_function_of<'db>(ctx: &InferenceContext<'db>, value: Type<'db>) -> Type<'db> {
    let unwrapped = unwrap_callable_type(ctx.db, value);
    let TypeKind::Intersection(parts) = unwrapped.kind(ctx.db) else {
        return unwrapped;
    };
    let nullable = unwrapped.nullability(ctx.db) == Nullability::Nullable;
    parts
        .iter()
        .copied()
        .map(|part| unwrap_callable_type(ctx.db, part))
        .find(|part| {
            matches!(
                part.kind(ctx.db),
                TypeKind::Function {
                    receiver: Some(_),
                    ..
                }
            )
        })
        .map(|part| {
            if nullable && part.nullability(ctx.db) != Nullability::Nullable {
                part.with_top_nullability(ctx.db, Nullability::Nullable)
            } else {
                part
            }
        })
        .unwrap_or(unwrapped)
}

/// The parameters and result of the function type `value` as a call at
/// `expr` with `count` arguments gives them: its receiver is the first
/// parameter when the call writes it as an argument, and otherwise an
/// implicit receiver has to supply it. `None` when `value` is no function
/// type, or neither holds.
pub fn function_value_params<'db>(
    ctx: &InferenceContext<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    value: Type<'db>,
    count: usize,
) -> Option<(Vec<Type<'db>>, Type<'db>)> {
    let value = unwrap_callable_type(ctx.db, value);
    let TypeKind::Function {
        receiver,
        params,
        ret,
        ..
    } = value.kind(ctx.db)
    else {
        return None;
    };
    let receiver_written = receiver.is_some() && count == params.len() + 1;
    if count != params.len() + usize::from(receiver_written) {
        return None;
    }
    let mut params = params.to_vec();
    if let Some(formal) = receiver {
        if receiver_written {
            params.insert(0, *formal);
        } else if !vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr)
            .into_iter()
            .any(|actual| {
                vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view)
                    .is_assignable(actual, *formal)
            })
        {
            return None;
        }
    }
    Some((params, *ret))
}

/// Whether `ty` is a function type with a receiver.
pub fn is_receiver_function<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    matches!(
        unwrap_callable_type(ctx.db, ty).kind(ctx.db),
        TypeKind::Function {
            receiver: Some(_),
            ..
        }
    )
}
