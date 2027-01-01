// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure flow-fact predicates shared across inference crates.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_def::ClassViewKey;
use vlie_hir::{BindingId, Body, BodyScopes, Expr, ExprId};
use vlie_salsa::Db;
use vlie_types::{Type, TypeKind};

use crate::context::InferenceContext;

use super::{NarrowTarget, Narrowing};

/// Facts established by one outcome of a boolean condition.
pub type NarrowingVec<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// Whether `ty` is known and none of its values is null.
pub fn excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    type_excludes_null(db, view, ty)
}

/// Whether the type's structure and declared bounds prove it excludes null.
pub fn type_excludes_null<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    const MAX_PROOF_TYPES: usize = 256;
    let mut pending: SmallVec<[Type<'db>; 4]> = smallvec::smallvec![ty];
    let mut visited = FxHashSet::default();
    for _ in 0..MAX_PROOF_TYPES {
        let Some(ty) = pending.pop() else {
            return false;
        };
        if ty.nullability(db) == vlie_types::Nullability::Nullable || !visited.insert(ty) {
            continue;
        }
        match ty.kind(db) {
            TypeKind::Error | TypeKind::InferVar { .. } => {}
            TypeKind::Intersection(parts) => pending.extend(parts.iter().copied()),
            TypeKind::Flexible { upper, .. } => pending.push(*upper),
            TypeKind::Captured { .. } if ty.nullability(db) == vlie_types::Nullability::NotNull => {
                pending.extend(ty.captured_upper(db));
            }
            TypeKind::TypeParam { owner, index } => {
                if ty.nullability(db) == vlie_types::Nullability::NotNull
                    && let Some(bounds) =
                        vlie_ty_hierarchy::declared_bounds::declared_bounds_as_written(
                            db, view, *owner, *index,
                        )
                {
                    pending.extend(bounds);
                }
            }
            _ if ty.nullability(db) == vlie_types::Nullability::NotNull
                && (!ty.has_error(db)
                    || matches!(
                        ty.kind(db),
                        TypeKind::Applied { base, .. }
                            if vlie_def::is_kotlin_builtin(base.fqn_ref(db))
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
pub fn bool_literal<'db>(
    expr_id: ExprId<'db>,
    exprs: &la_arena::Arena<Expr<'db>>,
) -> Option<bool> {
    match &exprs[expr_id] {
        Expr::Literal(lit) => match lit.kind {
            vlie_hir::LiteralKind::Bool(b) => Some(b),
            _ => None,
        },
        _ => None,
    }
}

/// Whether `expr` has a resolved, non-null Kotlin `Boolean` type (so a failed
/// `== true` test guarantees `false`, and a failed `== false` test guarantees
/// `true`).
pub fn is_non_null_bool<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let db = ctx.db;
    matches!(
        ctx.expr_ty(expr),
        vlie_types::InferTy::Resolved(t)
            if !t.has_error(db)
                && t.nullability(db) == vlie_types::Nullability::NotNull
                && vlie_ty_base::kotlin_view::primitive_of(db, t)
                    == Some(vlie_types::PrimitiveType::Boolean)
    )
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
    matches!(&exprs[expr_id], Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null))
}

/// Whether `operand` is guaranteed to evaluate to `null` (literal `null` or
/// nullable `Nothing?` in Kotlin).
pub fn is_null_value<'db>(ctx: &InferenceContext<'db>, operand: ExprId<'db>) -> bool {
    if is_null_expr(operand, &ctx.bwsm.body.exprs) {
        return true;
    }
    if ctx.fim().language == vlie_core::Language::Java {
        return false;
    }
    let read = place_read(&ctx.bwsm.body, operand);
    if ctx
        .in_progress
        .pending_local_smartcasts
        .get(&read)
        .is_some_and(|local| {
            ctx.local_read_unstable(local.owner, local.binding, &local.read, |lambda| {
                ctx.in_place_closures.contains(&lambda)
            })
        })
    {
        return false;
    }
    let Some(ty) = ctx.table.peek_resolved(&ctx.expr_ty(operand), ctx.db) else {
        return false;
    };
    is_null_only_type(ctx.db, ty)
}

/// Whether `ty` is a Kotlin type whose only value is `null` (`Nothing?` or an
/// intersection containing `Nothing?`).
pub fn is_null_only_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if ty.nullability(db) != vlie_types::Nullability::Nullable {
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
