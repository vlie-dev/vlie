// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin type-parameter nullability helpers that inspect declared bounds.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_type_views::kotlin_view::{is_kotlin, top_class};

/// `ty` with null left out, as `ty!!` is: Kotlin's `T & Any` for a type
/// variable whose bounds hold null. Preserves an independent
/// [`vlie_type_model::WarningEnhancement`] (such as read-only collection mutability)
/// with its own top-level nullability narrowed, dropping any pure-nullability
/// enhancement that now matches the narrowed base type.
pub fn non_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> Type<'db> {
    non_null_bounded(db, view, ty, 0)
}

/// Maximum intersection/flexible nesting depth unwrapped by [`non_null`].
const MAX_NON_NULL_DEPTH: usize = 32;

fn non_null_bounded<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    depth: usize,
) -> Type<'db> {
    if depth >= MAX_NON_NULL_DEPTH {
        return ty;
    }
    let kind = ty.kind(db);
    let warning = ty.warning_enhancement(db);
    if ty.nullability(db) == Nullability::NotNull
        && warning.is_none()
        && !matches!(kind, TypeKind::Intersection(_) | TypeKind::Flexible { .. })
        && !holds_null(db, view, ty)
    {
        return ty;
    }
    let base = match kind {
        TypeKind::Intersection(parts) if is_kotlin(view) => {
            // FIR makes each component definitely non-null. Changing only the
            // outer marker can leave every component nullable, particularly a
            // previous null-only smart cast with a Nothing? component.
            let mut changed = ty.nullability(db) != Nullability::NotNull;
            let mut updated = Vec::with_capacity(parts.len());
            for &part in parts.iter() {
                let next = non_null_bounded(db, view, part, depth + 1);
                if next != part {
                    changed = true;
                }
                updated.push(next);
            }
            if !changed {
                ty.without_warning_enhancement(db)
            } else {
                Type::new(
                    db,
                    TypeKind::Intersection(updated.into_boxed_slice()),
                    Nullability::NotNull,
                )
            }
        }
        TypeKind::Flexible { lower, upper } => {
            let lower = non_null_bounded(db, view, *lower, depth + 1);
            let upper = non_null_bounded(db, view, *upper, depth + 1);
            if lower == upper {
                lower
            } else {
                Type::new(
                    db,
                    TypeKind::Flexible { lower, upper },
                    Nullability::NotNull,
                )
            }
        }
        _ => {
            let base = if ty.nullability(db) == Nullability::NotNull && warning.is_none() {
                ty
            } else {
                Type::new(db, kind.clone(), Nullability::NotNull)
            };
            if holds_null(db, view, base) {
                definitely_non_null(db, view, base)
            } else {
                base
            }
        }
    };
    match warning {
        Some(ew) => {
            let enhanced = non_null_bounded(db, view, ew.ty, depth + 1);
            if enhanced == base {
                base
            } else {
                base.with_warning_enhancement(db, enhanced, ew.origin)
            }
        }
        None => base,
    }
}

/// Kotlin's `ty & Any`.
pub fn definitely_non_null<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let non_null = Type::new(db, ty.kind(db).clone(), Nullability::NotNull);
    let parts = Box::new([non_null, top_class(db, view)]);
    Type::new(db, TypeKind::Intersection(parts), Nullability::NotNull)
}

/// Whether `ty`, written without a `?`, is a Kotlin type variable that can
/// still hold null, because each of its bounds can: an unbounded `T` is
/// bounded by `Any?`. A variable whose bounds aren't known isn't.
pub fn holds_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    /// How many variables, each the bound of the one before, are followed.
    const LONGEST_CHAIN: usize = 16;

    if !is_kotlin(view) {
        return false;
    }
    let mut work = vec![(ty, 0)];
    let mut visited = FxHashSet::default();
    while let Some((ty, depth)) = work.pop() {
        if ty.nullability(db) == Nullability::Nullable {
            continue;
        }
        if !visited.insert(ty) {
            continue;
        }
        if depth > LONGEST_CHAIN {
            return false;
        }
        match ty.kind(db) {
            TypeKind::TypeParam { owner, index } => {
                let Some(bounds) =
                    crate::declared_bounds::declared_bounds_as_written(db, view, *owner, *index)
                else {
                    return false;
                };
                work.extend(bounds.into_iter().map(|bound| (bound, depth + 1)));
            }
            TypeKind::Captured { .. } => {
                let Some(upper) = ty.captured_upper(db) else {
                    return false;
                };
                work.push((upper, depth + 1));
            }
            TypeKind::Flexible { lower, .. } => {
                work.push((*lower, depth + 1));
            }
            TypeKind::Intersection(parts) if !parts.is_empty() => {
                work.extend(parts.iter().map(|part| (*part, depth + 1)));
            }
            _ => return false,
        }
    }
    true
}
