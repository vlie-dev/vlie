// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type parameters by the declaration that owns them: which ones the body
//! treats as rigid, what bounds them, and their replacement.

use rustc_hash::FxHashSet;
use vlie_salsa::TypeId;
use vlie_type_hierarchy::declared_bounds;
use vlie_type_model::{Type, TypeKind};

use crate::context::InferenceContext;

/// Collect rigid type-parameter owners in scope for `ctx.func`.
fn collect_rigid_type_param_owners<'db>(ctx: &InferenceContext<'db>) -> FxHashSet<TypeId<'db>> {
    let mut out: FxHashSet<TypeId<'db>> =
        vlie_name_resolution::enclosing_type_ids(ctx.db, ctx.func)
            .into_iter()
            .collect();
    for body_func in std::iter::successors(Some(ctx.func), |f| {
        f.inner_step(ctx.db).map(|_| f.parent(ctx.db))
    }) {
        if let Some((_, owner)) =
            vlie_type_hierarchy::declared_bounds::function_type_params(ctx.db, body_func)
        {
            out.insert(owner);
        }
        if let Some(vlie_hir_queries::InnerClass::Local(idx)) = body_func.inner_class(ctx.db) {
            let decl = vlie_hir_queries::declaring_function(ctx.db, body_func);
            let body = &vlie_hir_queries::function_body(ctx.db, decl).body;
            out.extend(vlie_hir_queries::local_class_type_id(
                ctx.db, body, decl, idx,
            ));
        }
    }
    out
}

/// Cached rigid type-parameter owners for `ctx.func`.
pub(super) fn rigid_type_param_owners<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
) -> &'a std::sync::Arc<FxHashSet<TypeId<'db>>> {
    ctx.rigid_owners
        .get_or_init(|| std::sync::Arc::new(collect_rigid_type_param_owners(ctx)))
}

/// Substitute solved type-param values back into a `Type` that may contain
/// `TypeKind::TypeParam { owner, .. }` placeholders for `owner`.
///
/// A placeholder with no solved entry becomes `Error`: these are *method*
/// type parameters after solving, so a gap means inference genuinely failed
/// to determine one, not that the type is raw.
pub fn substitute_type_params<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
) -> Type<'db> {
    vlie_type_views::owner_subst::substitute_owner_type_params(
        ctx.db,
        owner,
        ty,
        solved,
        Some(Type::new_error(ctx.db)),
    )
}

/// Whether the `index`-th type parameter of `owner` is F-bounded on `owner`
/// itself — `SELF extends AbstractAssert<SELF, ACTUAL>` (AssertJ's own
/// self-typed builder pattern) declares its bound in terms of `AbstractAssert`
/// (`owner`), unlike an ordinary type parameter such as `java.lang.ref
/// .Reference<T>`'s unbounded `T`. Only an F-bounded parameter makes "a bare
/// wildcard-covered class type parameter resolves to the receiver's own type"
/// the correct substitution; for every other type parameter that shape must
/// go through ordinary JLS §5.1.10 capture conversion instead.
pub fn is_self_bounded_type_param<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> bool {
    declared_bounds::type_param_bound_classes(ctx.db, ctx.view, owner, index).contains(&owner)
}

/// The classes that bound the type variable `owner`'s `index`-th, each with
/// its own type arguments: `<U extends Seq<T>>` gives `Seq<T>`, so the
/// element of a `V extends Seq<U>` is a `U`. Source and class-file signatures
/// go through the shared reader of declared bounds
/// ([`declared_bounds::declared_bound_types`]); an owner whose declaration
/// can't be read gives none.
pub fn resolve_type_param_bound_types<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Vec<Type<'db>> {
    declared_bounds::declared_bound_types(ctx.db, ctx.view, owner, index).unwrap_or_default()
}

/// Whether the supertypes of the class of `receiver_t`, or of each class of an
/// intersection, all resolve. A type that names no class itself, such as a type
/// variable, has none to resolve.
pub fn supertypes_fully_resolved<'db>(ctx: &InferenceContext<'db>, receiver_t: Type<'db>) -> bool {
    declared_bounds::applied_bound_parts_in_view(ctx.db, ctx.view, receiver_t)
        .into_iter()
        .filter_map(|part| match part.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .all(|base| vlie_type_hierarchy::supertypes::supertypes_resolved(ctx.db, ctx.view, base))
}
