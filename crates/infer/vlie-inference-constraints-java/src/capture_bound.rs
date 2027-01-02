// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invocation return capture bounds (JLS 18.5.2.1).

use vlie_inference_constraints::{
    Bound, BoundSource, CaptureOf, InferenceSession, contains_unresolved_type,
};
use vlie_salsa::{Db, WellKnownType};
use vlie_type_hierarchy::declared_bounds::{
    bound_is_cyclic, bound_is_erroneous, declared_bounds_as_written,
};
use vlie_type_hierarchy::type_resolve::substitute_enclosing;
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};
use vlie_type_views::{kotlin_view, owner_subst::substitute_owner_type_params};

/// Capture wildcard arguments of the return before it meets its target.
/// Allocate all variables before substituting the declared bounds.
pub fn capture_return_bound<'db>(
    db: &'db dyn Db,
    sess: &mut InferenceSession<'db>,
    ret: Type<'db>,
) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = ret.kind(db) else {
        return ret;
    };
    if args.iter().all(|arg| matches!(arg, TypeArg::Invariant(_))) {
        return ret;
    }
    let mut captures = Vec::new();
    let mut arguments = args.to_vec();
    for (index, arg) in args.iter().enumerate() {
        salsa::Database::unwind_if_revision_cancelled(db);
        if matches!(arg, TypeArg::Invariant(_)) {
            continue;
        }
        let Ok(parameter) = u16::try_from(index) else {
            continue;
        };
        let id = sess.new_var(InferVarFlavour::Invocation);
        arguments[index] = TypeArg::Invariant(sess.var_type(db, id));
        captures.push((id, parameter, arg.clone()));
    }
    let group = captures.first().map(|(id, _, _)| *id);
    let types: Vec<_> = arguments
        .iter()
        .map(|arg| arg.inner().unwrap_or_else(|| Type::new_error(db)))
        .collect();
    for (id, index, wildcard) in captures {
        let bounds = declared_bounds_as_written(db, sess.view, *base, index);
        let parts = bounds
            .as_ref()
            .filter(|bounds| {
                !bound_is_erroneous(db, sess.view, *base, bounds)
                    && !bound_is_cyclic(db, sess.view, *base, index)
            })
            .map(|bounds| {
                vlie_type_relations::subtype_checker::glb::flatten_upper_bounds(db, bounds)
                    .into_iter()
                    .map(|bound| {
                        let bound = substitute_enclosing(db, *outer, bound);
                        substitute_owner_type_params(db, *base, bound, &types, None)
                    })
                    .filter(|bound| !contains_unresolved_type(db, *bound))
                    .collect::<Vec<_>>()
            });
        let declared = match parts.as_deref() {
            Some([]) if bounds.as_ref().is_some_and(Vec::is_empty) => {
                Some(kotlin_view::top_class(db, sess.view).with_nullability_stripped(db))
            }
            Some([only]) => Some(*only),
            Some(parts) if !parts.is_empty() => {
                // Preserve improper components until the variables are fixed.
                if parts.iter().all(|part| sess.is_ground(db, *part)) {
                    Some(
                        vlie_type_relations::subtype_checker::glb::resolve_upper_glb(
                            db, sess.view, parts,
                        ),
                    )
                } else {
                    Some(Type::new(
                        db,
                        TypeKind::Intersection(parts.into()),
                        Nullability::NotNull,
                    ))
                }
            }
            _ => None,
        };
        sess.mark_captured(
            id,
            CaptureOf {
                owner: *base,
                index,
                wildcard,
                declared,
                group,
            },
        );
        for part in parts.into_iter().flatten() {
            if !part.is_bare(db, WellKnownType::JavaLangObject) {
                sess.push_bound(id, Bound::upper(part, BoundSource::DeclaredBound));
            }
        }
    }
    Type::new(
        db,
        TypeKind::Applied {
            base: *base,
            args: arguments.into(),
            outer: *outer,
        },
        ret.nullability(db),
    )
}
