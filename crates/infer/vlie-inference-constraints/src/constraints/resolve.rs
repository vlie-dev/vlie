// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-neutral resolution, least-upper-bound, capture, and type-variable
//! helpers shared by the Java and Kotlin inference policies.

use rustc_hash::FxHashSet;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use vlie_type_relations::SubtypeChecker;

use super::super::bounds::Bound;
use super::super::{CaptureOf, InferenceSession};

/// Whether `t` is a type parameter whose declared bounds cannot be read: its
/// owner is a synthetic, `Error`-origin placeholder with no declaration behind
/// it, such as a method's of a class whose members cannot be read. A
/// function's own type parameters are owned by a location-keyed origin whose
/// bounds are read, a local or anonymous class method's too. Whether such a
/// type is a subtype of anything is not a known fact, so a ground check on it
/// answers "holds" (invariant 1) rather than manufacturing a contradiction out
/// of missing information.
pub fn has_unreadable_bounds<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    matches!(
        t.kind(db),
        TypeKind::TypeParam { owner, .. } if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
    )
}

/// Select the proper (ground, non-error) bounds from `bounds`, falling back to
/// all non-error `bounds` when none is proper.
pub fn preferring_proper<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    bounds: &[Bound<'db>],
) -> Vec<Type<'db>> {
    let proper: Vec<Type<'db>> = bounds
        .iter()
        .filter(|b| !matches!(b.ty.kind(db), TypeKind::Error) && sess.is_ground(db, b.ty))
        .map(|b| b.ty)
        .collect();
    if proper.is_empty() {
        bounds
            .iter()
            .filter(|b| !matches!(b.ty.kind(db), TypeKind::Error))
            .map(|b| b.ty)
            .collect()
    } else {
        proper
    }
}

/// Compute the least upper bound of `lowers` (JLS 4.10.4), holding every
/// declared type variable mentioned in `lowers` rigid so `Iterator<T>` is not
/// conflated with `Iterator<CAP of ? extends T>`.
pub fn resolve_lower_lub<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let mut rigid = FxHashSet::default();
    for lower in lowers {
        collect_type_variable_owners(db, *lower, &mut rigid);
    }
    SubtypeChecker::with_rigid(db, view, rigid).jls_lub(lowers)
}

/// The fresh capture `capture` resolves a variable to (JLS 5.1.10): bounded
/// above by a `? extends` wildcard's bound, or else by the declared bound or
/// `Object`, and below by a `? super` wildcard's bound. The capture is the
/// variable's own, so two variables never resolve to one capture.
pub fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    capture: &CaptureOf<'db>,
) -> Type<'db> {
    let object = || {
        vlie_declaration_index::resolve_type_id_in_view(db, sess.view, "java.lang", "Object")
            .map_or_else(
                || Type::new_error(db),
                |base| {
                    Type::new(
                        db,
                        TypeKind::Applied {
                            base,
                            args: Box::new([]),
                            outer: None,
                        },
                        Nullability::Unknown,
                    )
                },
            )
    };
    let (upper, lower) = match &capture.wildcard {
        TypeArg::Covariant(t) => (sess.substitute(db, *t), None),
        TypeArg::Contravariant(t) => (
            capture.declared.unwrap_or_else(object),
            Some(sess.substitute(db, *t)),
        ),
        TypeArg::Star | TypeArg::Invariant(_) => (capture.declared.unwrap_or_else(object), None),
    };
    Type::new(
        db,
        TypeKind::Captured {
            owner: capture.owner,
            index: capture.index,
            upper,
            lower,
            site: vlie_type_model::CaptureSite::Resolution(var),
            siblings: Box::default(),
        },
        Nullability::Unknown,
    )
}

pub use vlie_type_views::type_keys::{canonical_type_key, collect_type_variable_owners, raw};
