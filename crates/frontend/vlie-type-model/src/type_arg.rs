// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type arguments with use-site variance.

use crate::kind::Type;

/// A type argument to an [`crate::TypeKind::Applied`] type, carrying use-site
/// variance. Java wildcards and Kotlin use-site projections share this model:
/// `? extends T` and Kotlin's `out T` projection both become `Covariant(T)`.
///
/// Declaration-site variance (Kotlin `class List<out T>`) is stored on
/// `TypeParamDecl.variance` in `vlie-item-tree`, not here.
#[derive(Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum TypeArg<'db> {
    Invariant(Type<'db>),
    Covariant(Type<'db>),
    Contravariant(Type<'db>),
    Star,
}

impl<'db> TypeArg<'db> {
    /// The type this argument holds, or `None` for a star projection.
    pub fn inner(&self) -> Option<Type<'db>> {
        match self {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => Some(*t),
            TypeArg::Star => None,
        }
    }

    /// Whether this argument is an unbounded wildcard: `?`, or `? extends
    /// Object`, which JLS 4.5.1 makes the same wildcard.
    pub fn is_unbounded_wildcard(&self, db: &'db dyn vlie_salsa::Db) -> bool {
        match self {
            TypeArg::Star => true,
            TypeArg::Covariant(bound) => {
                bound.is_bare(db, vlie_salsa::WellKnownType::JavaLangObject)
            }
            TypeArg::Invariant(_) | TypeArg::Contravariant(_) => false,
        }
    }
}
