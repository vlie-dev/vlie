// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `kotlin_call` in `vlie-infer-java-func`.

use vlie_types::{Nullability, Type, TypeKind};

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_ctx::state::Candidate;

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.

/// Erased array component.
pub fn erased_array_component<'db>(
    ctx: &InferenceContext<'db>,
    element: Type<'db>,
    raw: Option<&vlie_def::TypeRef>,
    primitive: Option<vlie_types::PrimitiveType>,
) -> Type<'db> {
    if let Some(primitive) = primitive {
        return Type::new(ctx.db, TypeKind::Primitive(primitive), Nullability::NotNull);
    }
    let element = match element.kind(ctx.db) {
        TypeKind::Primitive(p) => ctx.value_type(*p),
        _ => element,
    };
    erased_override_array(ctx, element, raw)
        .unwrap_or_else(|| vlie_infer_solve::overload::erasure(ctx, element))
}

/// Preserve array component erasure and primitive storage. Kotlin maps both
/// a JVM primitive and its wrapper to the same classifier, but their array
/// descriptors differ (for example `int[]` and `Integer[]`).
pub fn erased_override_array<'db>(
    ctx: &InferenceContext<'db>,
    array: Type<'db>,
    raw: Option<&vlie_def::TypeRef>,
) -> Option<Type<'db>> {
    let element = vlie_ty_base::kotlin_view::array_element(ctx.db, ctx.view, array)?;
    let raw_element = match raw.map(vlie_def::TypeRef::unannotated) {
        Some(vlie_def::TypeRef::Array { element, .. }) => Some(element.as_ref()),
        _ => None,
    };
    let primitive = match raw_element.map(vlie_def::TypeRef::unannotated) {
        Some(vlie_def::TypeRef::Primitive(p)) => vlie_ty_base::kotlin_view::primitive_of(
            ctx.db,
            vlie_infer_ctx::context::primitive_type(ctx.db, *p),
        ),
        Some(_) => None,
        None => match array.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                let fqn = base.fqn_ref(ctx.db);
                if fqn.package.as_str() == "kotlin"
                    && let [class] = fqn.class_path.as_ref()
                {
                    vlie_types::PrimitiveType::ALL
                        .into_iter()
                        .find(|primitive| {
                            primitive.kotlin_array_class_name().strip_prefix("kotlin.")
                                == Some(class.as_str())
                        })
                } else {
                    None
                }
            }
            _ => match element.kind(ctx.db) {
                TypeKind::Primitive(p) => Some(*p),
                _ => None,
            },
        },
    };
    let element = erased_array_component(ctx, element, raw_element, primitive);
    Some(Type::new(
        ctx.db,
        TypeKind::Array(element),
        Nullability::NotNull,
    ))
}

/// Whether two methods declare one signature: the same type parameter
/// bounds and parameter types, type arguments included and nullness aside,
/// each one's own type parameters matched by position.
pub fn same_signature<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
) -> bool {
    let own = |candidate: &Candidate<'db>| candidate.type_params.as_ref().map(|own| own.owner);
    let same = |x: &Type<'db>, y: &Type<'db>| {
        crate::func::same_candidate_type(
            ctx.db,
            x.with_nullability_stripped(ctx.db),
            own(a),
            y.with_nullability_stripped(ctx.db),
            own(b),
        )
    };
    fn bounds<'a, 'db>(candidate: &'a Candidate<'db>) -> &'a [Vec<Type<'db>>] {
        candidate
            .type_params
            .as_ref()
            .map_or(&[], |own| own.bounds.as_slice())
    }
    let (a_bounds, b_bounds) = (bounds(a), bounds(b));
    a.varargs == b.varargs
        && a.params.len() == b.params.len()
        && a_bounds.len() == b_bounds.len()
        && a_bounds
            .iter()
            .zip(b_bounds)
            .all(|(x, y)| x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)))
        && a.params.iter().zip(&b.params).all(|(x, y)| same(x, y))
}
