// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Subtyping of a captured type variable through its bounds (JLS 18.2.3).

use vlie_salsa::Db;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::ReduceCtx;
use crate::Constraint;

/// §18.2.3 for `S <: T` with a capture (JLS 5.1.10) on a side: it lies below
/// what its upper bound lies below, and above only itself and what lies below
/// its lower bound. So `T`'s lower bound takes `S` as it is, which may be that
/// bound, as javac's `isSubtype` and K2's `AbstractTypeChecker` read it.
pub(super) fn reduce_capture<'db>(ctx: &mut ReduceCtx<'_, 'db>, c: Constraint<'db>) -> bool {
    let db = ctx.db;
    let uppers = upper_chain(db, c.lhs);
    let last = uppers.last().copied().unwrap_or(c.lhs);
    // A capture bounded by itself, which no legal declaration makes: nothing
    // is known of it.
    if matches!(last.kind(db), TypeKind::Captured { .. }) {
        return true;
    }
    let TypeKind::Captured { lower, .. } = c.rhs.kind(db) else {
        return ctx.reduce(Constraint { lhs: last, ..c });
    };
    let is_rhs = |upper: &Type<'db>| {
        upper.kind(db) == c.rhs.kind(db)
            && (upper.nullability(db) != Nullability::Nullable
                || c.rhs.nullability(db) != Nullability::NotNull)
    };
    if uppers.iter().any(is_rhs) {
        return true;
    }
    let Some(lower) = lower else {
        return false;
    };
    let rhs = keep_null(db, c.rhs, *lower);
    ctx.reduce(Constraint { rhs, ..c })
}

/// `t`, its upper bound when it is a capture, and so on to the first type that
/// is no capture. Ends at a capture whose bound leads back into the chain.
fn upper_chain<'db>(db: &'db dyn Db, t: Type<'db>) -> Vec<Type<'db>> {
    let mut chain = vec![t];
    let mut current = t;
    while let Some(upper) = current.captured_upper(db) {
        current = keep_null(db, current, upper);
        if chain.contains(&current) {
            break;
        }
        chain.push(current);
    }
    chain
}

/// `bound` as the bound of `capture`, whose `null` it has too.
fn keep_null<'db>(db: &'db dyn Db, capture: Type<'db>, bound: Type<'db>) -> Type<'db> {
    if capture.nullability(db) == Nullability::Nullable {
        bound.or_null(db)
    } else {
        bound
    }
}
