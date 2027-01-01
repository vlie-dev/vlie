// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `invoke` in `vlie-infer-resolve`.

use vlie_types::{Nullability, Type, TypeKind};



/// The type of `call` as a call of a property `receiver` has: the value of a
/// member property, or of the property of a Java getter, invoked with the
/// call's arguments. `on` says which receiver of the call that is. `None` when the receiver has no such property that the
/// call can access, or its value doesn't take them.

/// Read flexible lower bounds while preserving outer nullability.
pub fn unwrap_callable_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    mut ty: Type<'db>,
) -> Type<'db> {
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

