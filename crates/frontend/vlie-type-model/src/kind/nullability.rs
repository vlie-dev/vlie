// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type with another nullability, at its top or at every level.

use super::structure::Rewrite;
use super::{Type, TypeKind};
use crate::flags::TypeFlags;
use crate::nullability::Nullability;

impl<'db> Type<'db> {
    /// Strip nullness to the platform state at every level. Java ignores
    /// nullness in subtyping (JLS §4.10), and inferred types must accept
    /// `null` wherever their declared counterparts do. Kotlin callers must
    /// establish that one side is a platform type first.
    ///
    /// The null type, `Error`, primitives and inference variables keep
    /// their nullability. This keeps `null` from converting to a primitive
    /// and preserves the platform occurrence marker on inference variables.
    /// Warning enhancements go with the nullness.
    pub fn with_nullability_stripped(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.rewrite(
            db,
            |_| Rewrite::Inside,
            |ty, kind, _| {
                if !Self::is_canonical(&kind, Nullability::Unknown)
                    || matches!(kind, TypeKind::Never | TypeKind::InferVar { .. })
                {
                    ty
                } else {
                    Type::new(db, kind, Nullability::Unknown)
                }
            },
        )
    }

    /// This type with `null` added, `T?`. A kind with one canonical
    /// nullability, such as `Error`, stays as it is, and Kotlin's `T & Any`
    /// becomes `T?` ([`Type::new`]).
    pub fn or_null(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.with_top_nullability(db, Nullability::Nullable)
    }

    /// This type with `nullability` at its top level, its arguments as they
    /// are. A kind that can't have that nullability, such as `Error` or a
    /// primitive, stays as it is. An inference variable takes any, `α!`
    /// included.
    ///
    /// An attached [`WarningEnhancement`](super::WarningEnhancement) is
    /// transformed to the same top-level nullability so independent mutability
    /// or nested enhancements survive `!!`, `?.`, and smart casts, while a
    /// pure-nullability enhancement that now matches the base type is dropped
    /// cleanly.
    pub fn with_top_nullability(
        self,
        db: &'db dyn vlie_salsa::Db,
        nullability: Nullability,
    ) -> Self {
        let kind = self.kind(db);
        if !Self::is_canonical(kind, nullability) {
            return self;
        }
        let base = Type::new(db, kind.clone(), nullability);
        match self.warning_enhancement(db) {
            Some(ew) => {
                let enhanced = ew.ty.with_top_nullability(db, nullability);
                if enhanced == base {
                    base
                } else {
                    base.with_warning_enhancement(db, enhanced, ew.origin)
                }
            }
            None => base,
        }
    }

    /// The replacement of a platform type-variable occurrence. The base
    /// becomes flexible while its warning projection keeps its own
    /// nullability and origin. Unlike narrowing, this does not assert
    /// anything about the value described by the warning projection.
    pub fn with_platform_occurrence(self, db: &'db dyn vlie_salsa::Db) -> Self {
        if self.nullability(db) == Nullability::Unknown
            || !Self::is_canonical(self.kind(db), Nullability::Unknown)
        {
            return self;
        }
        let base = Self::new(db, self.kind(db).clone(), Nullability::Unknown);
        match self.warning_enhancement(db) {
            Some(ew) => base.with_warning_enhancement(db, ew.ty, ew.origin),
            None => base,
        }
    }

    /// What this type gives where it replaces `occurrence`, an occurrence of
    /// a type parameter or an inference variable: `T?` makes it nullable, and
    /// `T` keeps its nullability. A platform `T!` is `T..T?`, and the type
    /// replaces both ends, as K2's substitutor maps a flexible type
    /// (`ConeFlexibleType.mapTypesOrNull`): a non-null type becomes platform,
    /// and a nullable one stays as it is, since the ends coincide. An
    /// inference variable is no exception. `Nothing` becomes `Nothing..Nothing?`,
    /// a subtype of every type as Java's null type is, whose value K2 doesn't
    /// take for the end of its path.
    pub fn at_occurrence(self, db: &'db dyn vlie_salsa::Db, occurrence: Self) -> Self {
        match (occurrence.nullability(db), self.nullability(db)) {
            (Nullability::NotNull, _) | (Nullability::Unknown, Nullability::Nullable) => self,
            (Nullability::Nullable, _) => self.or_null(db),
            (Nullability::Unknown, _) => self.with_platform_occurrence(db),
        }
    }

    /// Whether this type carries a platform (`Unknown`) nullability anywhere,
    /// at the top or within any compound kind, its warning enhancements
    /// aside. Only Java produces `Unknown`, so this is also the test for "a
    /// Java unannotated reference is involved".
    pub fn contains_platform_nullability(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db)
            .intersects(TypeFlags::HAS_PLATFORM_NULLABILITY)
    }
}
