// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes around the body, as types and as implicit receivers.

use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::{is_java, object_type};
use crate::context::InferenceContext;

/// Identity class type for `tid` with its own type parameters as arguments.
pub fn identity_class_type<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> Type<'db> {
    let type_param_count =
        u16::try_from(vlie_hir_queries::class_type_params(ctx.db, ctx.view, tid).len())
            .unwrap_or(u16::MAX);
    let nullability = if !is_java(ctx)
        && vlie_declaration_index::declaring_language(ctx.db, ctx.view, tid)
            == Some(vlie_core::Language::Kotlin)
    {
        Nullability::NotNull
    } else {
        Nullability::Unknown
    };
    let args: Box<[TypeArg<'db>]> = (0..type_param_count)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam { owner: tid, index },
                nullability,
            ))
        })
        .collect();
    let outer = crate::context::enclosing_type_of(ctx.db, ctx.view, tid, None, Some(tid));
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: tid,
            args,
            outer,
        },
        Nullability::NotNull,
    )
}

/// The [`TypeId`] of the class directly enclosing `ctx.func`.
pub fn enclosing_owner_type_id<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    let file_id = ctx.func.file(ctx.db);
    let sf = ctx.db.lookup_file(file_id)?;
    let tree = ctx.declarations(sf);
    let fqn = vlie_declaration_index::compute_fqn(file_id, tree, ctx.func.item_loc(ctx.db)?);
    if fqn.class_path.is_empty() {
        return None;
    }
    Some(TypeId::new(ctx.db, DeclOrigin::Source(file_id), fqn))
}

/// Inner local/anonymous class type for `func`.
pub fn inner_class_type<'db>(
    ctx: &InferenceContext<'db>,
    func: FunctionLoc<'db>,
) -> Option<Type<'db>> {
    vlie_hir_queries::inner_class_type_id(ctx.db, func).map(|class| identity_class_type(ctx, class))
}

/// The innermost class around the body: the local or anonymous class it is a
/// member of, or else the declared one. `None` at file scope.
pub(super) fn innermost_class<'db>(ctx: &InferenceContext<'db>) -> Option<TypeId<'db>> {
    vlie_hir_queries::inner_class_type_id(ctx.db, ctx.func).or_else(|| enclosing_owner_type_id(ctx))
}

/// The type of `this` in the body: the innermost class with its own type
/// parameters as arguments, and the top class at file scope.
pub fn enclosing_class_type_with_identity_args<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    innermost_class(ctx).map_or_else(
        || object_type(ctx.db, ctx.view),
        |class| identity_class_type(ctx, class),
    )
}

/// The item-tree declared classes enclosing `ctx.func`, innermost first, each
/// with its own type parameters as arguments.
pub fn declared_enclosing_classes<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let Some(declared) = enclosing_owner_type_id(ctx) else {
        return Vec::new();
    };
    let fqn = declared.fqn(ctx.db);
    (1..=fqn.class_path.len())
        .rev()
        .map(|len| {
            let prefix = FqName::new(fqn.package.clone(), fqn.class_path[..len].into());
            let origin = DeclOrigin::Source(ctx.func.file(ctx.db));
            identity_class_type(ctx, TypeId::new(ctx.db, origin, prefix))
        })
        .collect()
}

/// The implicit receivers a class around the body gives it, innermost first:
/// the local and anonymous classes around it, then the declared ones. The top
/// class stands first for a body at file scope.
pub fn implicit_receiver_candidates<'db>(ctx: &InferenceContext<'db>) -> Vec<Type<'db>> {
    let mut candidates = vec![enclosing_class_type_with_identity_args(ctx)];
    let mut func = ctx.func;
    while func.inner_class(ctx.db).is_some() {
        func = vlie_hir_queries::declaring_function(ctx.db, func);
        candidates.extend(inner_class_type(ctx, func));
    }
    let skip = usize::from(ctx.func.inner_class(ctx.db).is_none());
    candidates.extend(declared_enclosing_classes(ctx).into_iter().skip(skip));
    candidates
}
