// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unwraps a callable receiver to the function type it exposes.

use vlie_type_model::{Nullability, Type, TypeKind};

/// Read flexible lower bounds while preserving outer nullability.
pub fn unwrap_callable_type<'db>(db: &'db dyn vlie_salsa::Db, mut ty: Type<'db>) -> Type<'db> {
    let nullable = ty.nullability(db) == Nullability::Nullable;
    let mut depth = 0;
    while depth < 16 {
        match ty.kind(db) {
            TypeKind::Flexible { lower, .. } => {
                ty = *lower;
                depth += 1;
            }
            _ => break,
        }
    }
    if nullable && ty.nullability(db) != Nullability::Nullable {
        ty.with_top_nullability(db, Nullability::Nullable)
    } else {
        ty
    }
}
