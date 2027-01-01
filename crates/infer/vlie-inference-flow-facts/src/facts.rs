// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure flow-fact predicates shared across inference crates.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BindingId, Body, BodyScopes, Expr, ExprId};
use vlie_salsa::Db;
use vlie_type_model::{Type, TypeKind};

use super::{NarrowTarget, Narrowing};

/// Facts established by one outcome of a boolean condition.
pub type NarrowingVec<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// Whether `ty` is known and none of its values is null.
pub fn excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    type_excludes_null(db, view, ty)
}

/// Whether the type's structure and declared bounds prove it excludes null.
pub fn type_excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    const MAX_PROOF_TYPES: usize = 256;
    let mut pending: SmallVec<[Type<'db>; 4]> = smallvec::smallvec![ty];
    let mut visited = FxHashSet::default();
    for _ in 0..MAX_PROOF_TYPES {
        let Some(ty) = pending.pop() else {
            return false;
        };
        if ty.nullability(db) == vlie_type_model::Nullability::Nullable || !visited.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::Error | TypeKind::InferVar { .. } => {}
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Flexible { upper, .. } => pending.push(*upper),
            TypeKind::Captured { .. }
                if ty.nullability(db) == vlie_type_model::Nullability::NotNull =>
            {
                pending.extend(ty.captured_upper(db));
            }
            TypeKind::TypeParam { owner, index } => {
                if ty.nullability(db) == vlie_type_model::Nullability::NotNull
                    && let Some(bounds) =
                        vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                            db, view, *owner, *index,
                        )
                {
                    pending.extend(bounds);
                }
            }
            _ if ty.nullability(db) == vlie_type_model::Nullability::NotNull
                && (!ty.has_error(db)
                    || matches!(
                        ty.kind(db),
                        TypeKind::Applied { base, .. }
                            if vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(db))
                    )) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The expression that reads the value of `expr`. A successful safe call
/// reads its selector, and a non-null assertion keeps its operand's identity.
pub fn place_read<'db>(body: &Body<'db>, mut expr: ExprId<'db>) -> ExprId<'db> {
    loop {
        match &body.exprs[expr] {
            Expr::SafeCall { call, .. } | Expr::NotNullAssert(call) => expr = *call,
            _ => return expr,
        }
    }
}

/// Bool literal.
pub fn bool_literal<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> Option<bool> {
    match &exprs[expr_id] {
        Expr::Literal(lit) => match lit.kind {
            vlie_hir_queries::LiteralKind::Bool(b) => Some(b),
            _ => None,
        },
        _ => None,
    }
}

/// Resolve an expression to the local binding it references directly against
/// `scopes`, handling both `Expr::LocalRef` and single-segment `Expr::Path`.
pub fn resolve_local<'db>(
    expr_id: ExprId<'db>,
    body: &Body<'db>,
    scopes: &BodyScopes<'db>,
) -> Option<BindingId<'db>> {
    match &body.exprs[expr_id] {
        Expr::LocalRef(b) => Some(*b),
        Expr::Path(p) if p.segments.len() == 1 => scopes.local_named(expr_id, &p.segments[0]),
        _ => None,
    }
}

/// Whether `expr_id` is a `null` literal.
pub fn is_null_expr<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> bool {
    matches!(&exprs[expr_id], Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::Null))
}

/// Whether `ty` is a Kotlin type whose only value is `null` (`Nothing?` or an
/// intersection containing `Nothing?`).
pub fn is_null_only_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if ty.nullability(db) != vlie_type_model::Nullability::Nullable {
        return false;
    }
    let mut pending = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty) {
            continue;
        }
        if ty.is_nullable_nothing(db) {
            return true;
        }
        if let TypeKind::Intersection(parts) = ty.kind(db) {
            pending.extend(parts.iter().copied());
        }
    }
    false
}
