// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subsignature comparison for inherited Java methods (JLS 8.4.2).

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_type_model::{Type, TypeArg, TypeKind};

use vlie_type_hierarchy::type_resolve::rename_owner_type_params;

use super::{MemberParameters, erasure, mentions_error};

impl<'db> MemberParameters<'db> {
    /// Adapt a type declared by `other` to this method's type variables (JLS 8.4.4).
    pub(super) fn rename(&self, db: &'db dyn Db, other: &Self, ty: Type<'db>) -> Type<'db> {
        if self.bounds.is_empty() {
            return ty;
        }
        let (Some(self_owner), Some(other_owner)) = (self.method_owner, other.method_owner) else {
            return ty;
        };
        rename_owner_type_params(db, other_owner, self_owner, self.bounds.len(), ty, None)
    }

    /// Whether both declarations have the same type parameters up to renaming.
    pub(super) fn matching_bounds(&self, db: &'db dyn Db, other: &Self) -> bool {
        let object_bound = |bounds: &[Type<'db>]| {
            matches!(bounds, [t] if matches!(t.kind(db),
            TypeKind::Applied { base, .. }
                if base.is(db, vlie_salsa::WellKnownType::JavaLangObject)))
        };
        self.bounds.len() == other.bounds.len()
            && self.bounds.iter().zip(&other.bounds).all(|(a, b)| {
                if (a.is_empty() && object_bound(b)) || (b.is_empty() && object_bound(a)) {
                    return true;
                }
                if a.len() != b.len() {
                    return false;
                }
                let renamed: Vec<Type<'db>> =
                    b.iter().map(|&t| self.rename(db, other, t)).collect();
                renamed.iter().all(|t| a.contains(t)) && a.iter().all(|t| renamed.contains(t))
            })
    }

    /// Whether the method declares type parameters of its own, read as a
    /// member of a class that doesn't reach its owner through a raw type.
    pub fn is_generic(&self) -> bool {
        !self.bounds.is_empty()
    }

    /// Whether two declarations have an identical Java signature after
    /// positional type-variable renaming (JLS 8.4.2). Unlike subsignature
    /// comparison, matching only the erasure of a generic signature is
    /// insufficient. Missing attribution leaves equality unknown.
    pub fn same_signature(
        &self,
        db: &'db dyn Db,
        class: TypeId<'db>,
        other: &Self,
    ) -> Option<bool> {
        if !self.matching_bounds(db, other) {
            return Some(false);
        }
        self.same_parameter_types(db, class, other)
    }

    /// Compare only the value parameter types. javac compares the parameter
    /// types of a written enum method with its implicit declaration even
    /// when the written method has additional type variables.
    pub fn same_parameter_types(
        &self,
        db: &'db dyn Db,
        class: TypeId<'db>,
        other: &Self,
    ) -> Option<bool> {
        if self.types.len() != other.types.len() {
            return Some(false);
        }
        if self
            .types
            .iter()
            .chain(&other.types)
            .any(|&ty| mentions_error(db, ty))
        {
            return None;
        }
        let rigid = FxHashSet::from_iter([class].into_iter().chain(self.method_owner));
        let mut checker = crate::SubtypeChecker::with_distinct_rigid(db, self.view, rigid);
        Some(
            self.types
                .iter()
                .zip(&other.types)
                .all(|(&x, &y)| same(db, &mut checker, x, self.rename(db, other, y), 0)),
        )
    }

    /// Compare a declaration to an inherited method. An unresolved argument
    /// leaves the result unknown unless another position proves a mismatch.
    pub fn subsignature(&self, db: &'db dyn Db, class: TypeId<'db>, other: &Self) -> Option<bool> {
        if self.types.len() != other.types.len() {
            return Some(false);
        }
        let rigid = FxHashSet::from_iter([class].into_iter().chain(self.method_owner));
        let mut checker = crate::SubtypeChecker::with_distinct_rigid(db, self.view, rigid);
        let mut equivalent = |x, y| same(db, &mut checker, x, y, 0);
        let matches =
            (self.matching_bounds(db, other)
                && self
                    .types
                    .iter()
                    .zip(&other.types)
                    .all(|(&x, &y)| equivalent(x, self.rename(db, other, y))))
                || (!self.is_generic()
                    && self.types.iter().zip(&other.types).all(|(&x, &y)| {
                        erasure(db, self.view, y).is_some_and(|e| equivalent(x, e))
                    }));
        if !matches {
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
    let raw =
        |t: Type<'db>| vlie_type_hierarchy::supertypes::is_raw_class_type(db, checker.view(), t);
    if raw(a) || raw(b) || mentions_error(db, a) || mentions_error(db, b) {
        return false;
    }
    checker.is_subtype(a, b) && checker.is_subtype(b, a)
}

fn same_arg<'db>(
    db: &'db dyn vlie_salsa::Db,
    checker: &mut crate::SubtypeChecker<'db>,
    x: &TypeArg<'db>,
    y: &TypeArg<'db>,
    depth: usize,
) -> bool {
    // `? extends Object` is `?` (JLS 4.5.1), as Guava's
    // `getAllPresent(Iterable<? extends Object>)` and its `Iterable<?>`
    // override write it.
    match (x, y) {
        _ if x.is_unbounded_wildcard(db) && y.is_unbounded_wildcard(db) => true,
        (TypeArg::Invariant(x), TypeArg::Invariant(y))
        | (TypeArg::Covariant(x), TypeArg::Covariant(y))
        | (TypeArg::Contravariant(x), TypeArg::Contravariant(y)) => {
            same(db, checker, *x, *y, depth + 1)
        }
        (TypeArg::Star, TypeArg::Star) => true,
        _ => false,
    }
}

/// Maximum recursive nesting depth compared by [`same`].
const MAX_SIGNATURE_COMPARE_DEPTH: usize = 64;

/// Whether two parameter types are one type, their classes compared by
/// qualified name, so a class reached through two classpath entries stays
/// one type, and an enclosing type left out on one side matches any.
fn same<'db>(
    db: &'db dyn vlie_salsa::Db,
    checker: &mut crate::SubtypeChecker<'db>,
    a: Type<'db>,
    b: Type<'db>,
    depth: usize,
) -> bool {
    if a == b || matches!(a.kind(db), TypeKind::Error) || matches!(b.kind(db), TypeKind::Error) {
        return true;
    }
    if depth >= MAX_SIGNATURE_COMPARE_DEPTH {
        return false;
    }
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::Applied {
                base: ab,
                args: aa,
                outer: ao,
            },
            TypeKind::Applied {
                base: bb,
                args: ba,
                outer: bo,
            },
        ) => {
            let same_outer = match (ao, bo) {
                (Some(ao), Some(bo)) => same(db, checker, *ao, *bo, depth + 1),
                _ => true,
            };
            (ab == bb || ab.fqn(db) == bb.fqn(db))
                && same_outer
                && aa.len() == ba.len()
                && (aa
                    .iter()
                    .zip(ba.iter())
                    .all(|(x, y)| same_arg(db, checker, x, y, depth))
                    || contain_each_other(db, checker, a, b))
        }
        (TypeKind::Array(x), TypeKind::Array(y)) => same(db, checker, *x, *y, depth + 1),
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
