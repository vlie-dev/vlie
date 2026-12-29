// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language-neutral resolution, least-upper-bound, capture, and type-variable
//! helpers shared by the Java and Kotlin inference policies.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::SubtypeChecker;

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
pub(crate) fn has_unreadable_bounds<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    matches!(
        t.kind(db),
        TypeKind::TypeParam { owner, .. } if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
    )
}

/// Select the proper (ground) bounds from `bounds`, falling back to all
/// `bounds` when none is proper.
pub(crate) fn preferring_proper<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    bounds: &[Bound<'db>],
) -> Vec<Type<'db>> {
    let proper: Vec<Type<'db>> = bounds
        .iter()
        .filter(|b| sess.is_ground(db, b.ty))
        .map(|b| b.ty)
        .collect();
    if proper.is_empty() {
        bounds.iter().map(|b| b.ty).collect()
    } else {
        proper
    }
}

/// Compute the least upper bound of `lowers` (JLS 4.10.4), holding every
/// declared type variable mentioned in `lowers` rigid so `Iterator<T>` is not
/// conflated with `Iterator<CAP of ? extends T>`.
pub(crate) fn resolve_lower_lub<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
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
pub(crate) fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: InferVarId,
    capture: &CaptureOf<'db>,
) -> Type<'db> {
    let object = || {
        vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "Object").map_or_else(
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
            site: vlie_types::CaptureSite::Resolution(var),
        },
        Nullability::Unknown,
    )
}

/// Add to `owners` the owner of each type variable `t` names at any depth: in
/// a type argument, an array's element type, a function type, an
/// intersection's part, a flexible or alias type, or a capture's bounds.
pub(crate) fn collect_type_variable_owners<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    owners: &mut FxHashSet<TypeId<'db>>,
) {
    let mut work = vec![t];
    while let Some(current) = work.pop() {
        match current.kind(db) {
            TypeKind::TypeParam { owner, .. } => {
                owners.insert(*owner);
            }
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let TypeArg::Invariant(a)
                    | TypeArg::Covariant(a)
                    | TypeArg::Contravariant(a) = arg
                    {
                        work.push(*a);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(element) => work.push(*element),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => {
                work.extend(parts.iter().copied());
            }
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            TypeKind::Captured { upper, lower, .. } => {
                work.push(*upper);
                if let Some(lower) = lower {
                    work.push(*lower);
                }
            }
            _ => {}
        }
    }
}

/// The raw `Applied` type for `base`: no type arguments.
pub(crate) fn raw<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}
