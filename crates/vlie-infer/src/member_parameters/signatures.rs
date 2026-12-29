// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subsignature comparison for inherited Java methods (JLS 8.4.2).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::substitute_owner_type_params;

use super::{MemberParameters, erasure, mentions_error};

impl<'db> MemberParameters<'db> {
    /// The class view the method was read through (ADR-0620).
    pub fn view(&self) -> vlie_def::ClassViewKey<'db> {
        self.view
    }

    /// Adapt a type declared by `other` to this method's type variables (JLS 8.4.4).
    pub(super) fn rename(&self, db: &'db dyn Db, other: &Self, ty: Type<'db>) -> Type<'db> {
        if self.bounds.is_empty() {
            return ty;
        }
        let (Some(self_owner), Some(other_owner)) = (self.method_owner, other.method_owner) else {
            return ty;
        };
        let vars: Vec<Type<'db>> = (0..self.bounds.len())
            .map(|index| {
                Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: self_owner,
                        index: index as u16,
                    },
                    // Match the Java signature reader's stripped nullability,
                    // including variables nested in recursive bounds.
                    Nullability::Unknown,
                )
            })
            .collect();
        substitute_owner_type_params(db, other_owner, ty, &vars, None)
    }

    /// Whether both declarations have the same type parameters up to renaming.
    pub(super) fn matching_bounds(&self, db: &'db dyn Db, other: &Self) -> bool {
        let object_bound = |bounds: &[Type<'db>]| {
            matches!(bounds, [t] if matches!(t.kind(db),
            TypeKind::Applied {base, ..} if base.is(db, vlie_salsa::WellKnownType::JavaLangObject)))
        };
        self.bounds.len() == other.bounds.len()
            && self.bounds.iter().zip(&other.bounds).all(|(a, b)| {
                (a.is_empty() && object_bound(b))
                    || (b.is_empty() && object_bound(a))
                    || (a.len() == b.len()
                        && b.iter().all(|t| a.contains(&self.rename(db, other, *t)))
                        && a.iter()
                            .all(|t| b.iter().any(|u| *t == self.rename(db, other, *u))))
            })
    }

    /// Whether the method declares type parameters of its own, read as a
    /// member of a class that doesn't reach its owner through a raw type.
    pub(crate) fn is_generic(&self) -> bool {
        !self.bounds.is_empty()
    }

    /// Compare a declaration to an inherited method. An unresolved argument
    /// leaves the result unknown unless another position proves a mismatch.
    pub fn subsignature(&self, db: &'db dyn Db, class: TypeId<'db>, other: &Self) -> Option<bool> {
        if self.types.len() != other.types.len() {
            return Some(false);
        }
        let rigid = FxHashSet::from_iter([class].into_iter().chain(self.method_owner));
        let mut checker = crate::SubtypeChecker::with_distinct_rigid(db, self.view, rigid);
        let mut equivalent = |x, y| same(db, &mut checker, x, y);
        let exact = self.matching_bounds(db, other)
            && self
                .types
                .iter()
                .zip(&other.types)
                .all(|(&x, &y)| equivalent(x, self.rename(db, other, y)));
        let erased = !self.is_generic()
            && self
                .types
                .iter()
                .zip(&other.types)
                .all(|(&x, &y)| erasure(db, self.view, y).is_some_and(|e| equivalent(x, e)));
        if !exact && !erased {
            return Some(false);
        }
        if self
            .types
            .iter()
            .chain(&other.types)
            .any(|&t| mentions_error(db, t))
        {
            return None;
        }
        Some(true)
    }
}

fn contain_each_other<'db>(
    db: &'db dyn vlie_salsa::Db,
    checker: &mut crate::SubtypeChecker<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> bool {
    let raw = |t: Type<'db>| crate::is_raw_class_type(db, checker.view(), t);
    if raw(a) || raw(b) || mentions_error(db, a) || mentions_error(db, b) {
        return false;
    }
    checker.is_subtype(a, b) && checker.is_subtype(b, a)
}

/// Whether two parameter types are one type, their classes compared by
/// qualified name, so a class reached through two classpath entries stays
/// one type, and an enclosing type left out on one side matches any.
fn same<'db>(
    db: &'db dyn vlie_salsa::Db,
    checker: &mut crate::SubtypeChecker<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> bool {
    if a == b || matches!(a.kind(db), TypeKind::Error) || matches!(b.kind(db), TypeKind::Error) {
        return true;
    }
    // `? extends Object` is `?` (JLS 4.5.1), as Guava's
    // `getAllPresent(Iterable<? extends Object>)` and its `Iterable<?>`
    // override write it.
    let mut same_arg = |x: &TypeArg<'db>, y: &TypeArg<'db>| match (x, y) {
        _ if x.is_unbounded_wildcard(db) && y.is_unbounded_wildcard(db) => true,
        (TypeArg::Invariant(x), TypeArg::Invariant(y))
        | (TypeArg::Covariant(x), TypeArg::Covariant(y))
        | (TypeArg::Contravariant(x), TypeArg::Contravariant(y)) => same(db, checker, *x, *y),
        (TypeArg::Star, TypeArg::Star) => true,
        _ => false,
    };
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::Applied {
                base: ab, args: aa, ..
            },
            TypeKind::Applied {
                base: bb, args: ba, ..
            },
        ) => {
            (ab == bb || ab.fqn(db) == bb.fqn(db))
                && aa.len() == ba.len()
                && (aa.iter().zip(ba.iter()).all(|(x, y)| same_arg(x, y))
                    || contain_each_other(db, checker, a, b))
        }
        (TypeKind::Array(x), TypeKind::Array(y)) => same(db, checker, *x, *y),
        (TypeKind::Primitive(x), TypeKind::Primitive(y)) => x == y,
        (
            TypeKind::TypeParam {
                owner: ao,
                index: ai,
            },
            TypeKind::TypeParam {
                owner: bo,
                index: bi,
            },
        ) => ao == bo && ai == bi,
        _ => false,
    }
}
