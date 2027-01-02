// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Types that a class with a self type promises, as `Self<*>` of
//! `interface Self<S : Self<S>>`.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId};
use vlie_type_hierarchy::declared_bounds::declared_bounds_as_written;
use vlie_type_model::{Type, TypeKind};

/// Whether `ty` as a declared bound says enough to infer a type parameter by:
/// K2's `isProperSelfTypeConstraint` without its check for other variables.
/// It is a self type (`is_self_type`), or a type parameter that a bound of
/// its own names.
pub fn is_self_typed_bound<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam { owner, index } => {
            declared_bounds_as_written(db, view, *owner, *index).is_some_and(|bounds| {
                bounds
                    .iter()
                    .any(|bound| names_parameter(db, *bound, *owner, *index))
            })
        }
        _ => is_self_type(db, view, ty),
    }
}

/// Whether `ty` is of a class with a type parameter that the class itself
/// bounds (`Self<S : Self<S>>`, `Enum<E : Enum<E>>`), or is a captured type or
/// an intersection with such a supertype: K2's
/// `hasRecursiveTypeParametersWithGivenSelfType`.
pub(crate) fn is_self_type<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    let mut work = vec![ty];
    let mut seen = FxHashSet::default();
    let mut classes = FxHashSet::default();
    while let Some(ty) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !seen.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::Applied { base, .. } => {
                if classes.insert(*base) && bounds_itself(db, view, *base) {
                    return true;
                }
            }
            TypeKind::Flexible { lower, .. } => work.push(*lower),
            TypeKind::Captured { upper, .. } => work.push(*upper),
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            _ => {}
        }
    }
    false
}

/// Whether the class `base` declares a type parameter `S` with a bound
/// `base<.. S ..>`. A bound that names only the class or only `S` says nothing.
fn bounds_itself<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, base: TypeId<'db>) -> bool {
    let params = vlie_hir_queries::class_type_params(db, view, base);
    (0..).zip(params.iter()).any(|(index, _)| {
        declared_bounds_as_written(db, view, base, index)
            .into_iter()
            .flatten()
            .any(|bound| is_of_class(db, bound, base) && names_parameter(db, bound, base, index))
    })
}

/// Whether the class of `ty`, or of the lower end of a flexible one, is `base`.
fn is_of_class<'db>(db: &'db dyn Db, mut ty: Type<'db>, base: TypeId<'db>) -> bool {
    let mut seen = FxHashSet::default();
    while seen.insert(ty) {
        db.unwind_if_revision_cancelled();
        match ty.kind(db) {
            TypeKind::Applied { base: class, .. } => return class.fqn_ref(db) == base.fqn_ref(db),
            TypeKind::Flexible { lower, .. } => ty = *lower,
            _ => return false,
        }
    }
    false
}

/// Whether `ty` names the type parameter `index` of `owner`.
fn names_parameter<'db>(db: &'db dyn Db, ty: Type<'db>, owner: TypeId<'db>, index: u16) -> bool {
    ty.mentions_type_param_where(db, &|other, other_index| {
        other_index == index && other.fqn_ref(db) == owner.fqn_ref(db)
    })
}
