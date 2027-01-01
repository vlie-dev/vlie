// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The stricter type a flexible Java type carries for warning-mode checks.

use super::Type;
use super::structure::Rewrite;
use crate::flags::TypeFlags;

/// Why a flexible Java [`Type`] carries a stricter warning-mode enhancement.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub enum WarningEnhancementOrigin {
    /// From a Java nullability or mutability annotation evaluated in `warn` mode.
    JavaAnnotation,
    /// From an explicit nullable type argument to a Java generic made flexible
    /// synthetically (`NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA`).
    ExplicitTypeArgument,
}

/// The stricter type checked for warning-mode diagnostics while inference
/// continues to use the outer flexible Java [`Type`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct WarningEnhancement<'db> {
    /// The enhanced type compared when checking for warning-mode mismatches.
    pub ty: Type<'db>,
    /// What produced this warning-mode enhancement.
    pub origin: WarningEnhancementOrigin,
}

impl<'db> Type<'db> {
    /// Returns this type with `warning_enhancement` attached (keeping its
    /// flexible `kind` and `nullability`). If `enhanced` is identical to
    /// `self` with no enhancement, returns `self` unchanged.
    pub fn with_warning_enhancement(
        self,
        db: &'db dyn vlie_salsa::Db,
        enhanced: Type<'db>,
        origin: WarningEnhancementOrigin,
    ) -> Self {
        let base = self.without_warning_enhancement(db);
        if enhanced == base {
            return self;
        }
        Self::new_with_warning(
            db,
            self.kind(db).clone(),
            self.nullability(db),
            Some(WarningEnhancement {
                ty: enhanced,
                origin,
            }),
        )
    }

    /// Returns this type with its top-level warning enhancement stripped.
    pub fn without_warning_enhancement(self, db: &'db dyn vlie_salsa::Db) -> Self {
        if self.warning_enhancement(db).is_none() {
            return self;
        }
        Self::new(db, self.kind(db).clone(), self.nullability(db))
    }

    /// Whether this type or any descendant carries a [`WarningEnhancement`].
    pub fn has_enhanced_for_warning(self, db: &'db dyn vlie_salsa::Db) -> bool {
        self.flags(db)
            .intersects(TypeFlags::HAS_ENHANCED_FOR_WARNING)
    }

    /// Recursively substitutes every [`WarningEnhancement`] in this type with
    /// its enhanced counterpart, returning `self` in O(1) when no enhancement
    /// is present anywhere in the type.
    pub fn enhanced_for_warning(self, db: &'db dyn vlie_salsa::Db) -> Self {
        self.enhanced_for_warning_impl(db, None)
    }

    /// Recursively substitutes only [`WarningEnhancement`] entries whose origin
    /// equals `origin`, leaving enhancements of other origins unapplied so
    /// callers can attribute a mismatch to the specific enhancement that caused
    /// it.
    pub fn enhanced_for_warning_with_origin(
        self,
        db: &'db dyn vlie_salsa::Db,
        origin: WarningEnhancementOrigin,
    ) -> Self {
        self.enhanced_for_warning_impl(db, Some(origin))
    }

    fn enhanced_for_warning_impl(
        self,
        db: &'db dyn vlie_salsa::Db,
        only_origin: Option<WarningEnhancementOrigin>,
    ) -> Self {
        self.rewrite(
            db,
            |ty| {
                if !ty.has_enhanced_for_warning(db) {
                    return Rewrite::To(ty);
                }
                match ty.warning_enhancement(db) {
                    Some(ew) if only_origin.is_none_or(|wanted| ew.origin == wanted) => {
                        Rewrite::As(ew.ty)
                    }
                    _ => Rewrite::Inside,
                }
            },
            |ty, kind, _| Type::new(db, kind, ty.nullability(db)),
        )
    }
}
