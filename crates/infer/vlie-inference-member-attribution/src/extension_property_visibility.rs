// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks extension property declaration and receiver visibility at the use site.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// A selected extension property and its type through both receivers.
use vlie_inference_receiver_lookup::extension_property_level::Level;

/// The extension properties named `name` that the code can access among the
/// members of the class `ty`, its inherited ones included unless it is local
/// or anonymous, and that the Kotlin API version has for `use_site`.
pub fn declared_by<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> Vec<ResolvedName<'db>> {
    let TypeKind::Applied { base, .. } = *ty.kind(ctx.db) else {
        return Vec::new();
    };
    vlie_name_resolution::extension_properties_of_dispatch_for_use(
        ctx.db, ctx.file, base, name, use_site,
    )
    .into_iter()
    .filter(|candidate| visible(ctx, candidate))
    .collect()
}

/// The accepted properties of the nearest level and the dispatch receiver
/// that supplies them. The lexical resolver still handles imported and
/// top-level declarations.
pub fn in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    accepts: &dyn Fn(&ResolvedName<'db>, Option<Type<'db>>) -> bool,
) -> Option<Level<'db>> {
    let level = |names: Vec<ResolvedName<'db>>, dispatch| {
        (!names.is_empty()).then_some(Level { names, dispatch })
    };
    let dispatches = vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, expr);
    let through = |dispatch: Type<'db>| {
        let names = of_dispatch(ctx, dispatch, name, use_site, &|candidate| {
            accepts(candidate, Some(dispatch))
        });
        level(names, Some(dispatch))
    };
    // A nullable dispatch receiver answers only when no safe receiver or
    // lexical declaration can be used.
    if let Some(found) = dispatches
        .iter()
        .copied()
        .filter(|ty| ty.nullability(ctx.db) != Nullability::Nullable)
        .find_map(through)
    {
        return Some(found);
    }
    let lexical = vlie_name_resolution::resolve_extension_property_in_body_for_use(
        ctx.db,
        &vlie_name_resolution::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: vlie_inference_type_attribution::member_type_projection::path_scope(ctx, expr),
        },
        name,
        use_site,
        &ctx.resolution_facts(),
        &|candidate| {
            let (ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            }) = *candidate
            else {
                return false;
            };
            visible(ctx, candidate)
                && !dispatches.iter().any(|ty| {
                    vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(
                        ctx, *ty, owner,
                    )
                    .is_some()
                })
                && accepts(candidate, None)
        },
    );
    level(lexical.into_vec(), None).or_else(|| {
        dispatches
            .into_iter()
            .filter(|ty| ty.nullability(ctx.db) == Nullability::Nullable)
            .find_map(through)
    })
}

/// The extension properties named `name` that `accepts` takes among the
/// members of a dispatch receiver of type `dispatch` the code can access,
/// those of the first of its classes with one.
pub fn of_dispatch<'db>(
    ctx: &InferenceContext<'db>,
    dispatch: Type<'db>,
    name: &str,
    use_site: vlie_declaration_index::KotlinApiUseSite,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> Vec<ResolvedName<'db>> {
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, dispatch)
        .into_iter()
        .find_map(|class| {
            let TypeKind::Applied { base, .. } = *class.kind(ctx.db) else {
                return None;
            };
            let supers = if vlie_hir_queries::is_local_or_anonymous(ctx.db, base) {
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                    .to_vec()
            } else {
                Vec::new()
            };
            let names: Vec<_> = std::iter::once(class)
                .chain(supers)
                .flat_map(|ty| declared_by(ctx, ty, name, use_site))
                .filter(|candidate| accepts(candidate))
                .collect();
            (!names.is_empty()).then_some(names)
        })
        .unwrap_or_default()
}

/// Whether the code can access the member property `candidate` names.
pub fn visible<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => !crate::member_access_and_type_resolution::kotlin_member_denied(
            ctx,
            owner,
            member_index,
        ),
        _ => false,
    }
}
