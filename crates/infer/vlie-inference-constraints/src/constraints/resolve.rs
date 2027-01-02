// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-neutral resolution, least-upper-bound, capture, and type-variable
//! helpers shared by the Java and Kotlin inference policies.

use rustc_hash::FxHashSet;
use vlie_salsa::Db;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarId, Nullability, Type, TypeArg, TypeKind,
};

use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::subtype_checker::glb::resolve_upper_glb;
use vlie_type_views::type_keys::{collect_type_variable_owners, raw};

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
        TypeKind::TypeParam { owner, .. }
            if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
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

/// The fresh capture `capture` resolves a variable to (JLS 5.1.10). Its upper
/// bound is the declared bound, or `Object` where that isn't known, and for a
/// `? extends` wildcard the greatest lower bound of it and the wildcard's own.
/// A `? super` wildcard's bound is its lower bound. The capture is the
/// variable's own, so two variables never resolve to one capture.
pub fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    capture: &CaptureOf<'db>,
) -> Type<'db> {
    let mut members = vec![(var, capture)];
    if let Some(group) = capture.group {
        members.extend(sess.vars().iter().filter_map(|member| {
            let other = member.capture.as_ref()?;
            (member.id != var && other.group == Some(group) && other.owner == capture.owner)
                .then_some((member.id, other))
        }));
    }
    members.sort_unstable_by_key(|(_, member)| member.index);
    // Replace the group's variables by capture placeholders before resolving
    // external instantiations. A recursive declared bound remains finite.
    let close = |mut ty: Type<'db>| {
        for (id, member) in &members {
            let placeholder = Type::capture_self_placeholder(db, capture.owner, member.index);
            ty = sess.replace_var(db, ty, *id, placeholder);
        }
        sess.substitute(db, ty)
    };
    let bounds: Vec<_> = members
        .iter()
        .map(|(_, member)| {
            let declared = member.declared.map(close);
            let top = || {
                declared
                    .or_else(|| object_type(db, sess.view))
                    .unwrap_or_else(|| Type::new_error(db))
            };
            let (upper, lower) = match &member.wildcard {
                TypeArg::Covariant(t) => {
                    let t = close(*t);
                    (
                        declared.map_or(t, |declared| {
                            resolve_upper_glb(db, sess.view, &[t, declared])
                        }),
                        None,
                    )
                }
                TypeArg::Contravariant(t) => (top(), Some(close(*t))),
                TypeArg::Star | TypeArg::Invariant(_) => (top(), None),
            };
            CaptureBounds {
                index: member.index,
                upper,
                lower,
            }
        })
        .collect();
    Type::capture_group(
        db,
        capture.owner,
        CaptureSite::Resolution(capture.group.unwrap_or(var)),
        &bounds,
        Nullability::Unknown,
    )
    .into_iter()
    .zip(&members)
    .find_map(|(ty, (id, _))| (*id == var).then_some(ty))
    .unwrap_or_else(|| Type::new_error(db))
}

/// `java.lang.Object` at Java's platform nullability, when `view` has it.
pub(super) fn object_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Option<Type<'db>> {
    vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object")
        .map(|object| raw(db, object).with_top_nullability(db, Nullability::Unknown))
}
