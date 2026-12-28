// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a condition, a cast or a non-null value proves about the places it
//! reads.

use vlie_def::ClassViewKey;
use vlie_hir::{BindingId, Body, BodyScopes, Expr, ExprId};
use vlie_salsa::Db;
use vlie_types::{InferTy, Type};

use crate::context::InferenceContext;
use crate::walk::resolve_narrow_target;

use super::{NarrowTarget, Narrowing};

/// Facts established by one outcome of a boolean condition.
pub(crate) type NarrowingVec<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// The facts that hold once `expr` gave a non-null value: the place it names
/// isn't null, the selector of a safe call ran, the operand of a safe cast
/// `v as? T` gave a `T` (which proves the operand's own facts too), and any
/// `returnsNotNull() implies` contract recorded on a call (or safe call) holds.
/// The cast target refines only the place its operand reads. A cast of
/// another cast result proves that result non-null.
pub(crate) fn non_null_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let body = &ctx.bwsm.body;
    let mut facts = Vec::new();
    let mut value = expr;
    loop {
        if let Some(contract) = ctx.call_contract_narrowings.get(&value) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        if let Some(target) = resolve_narrow_target(ctx, value) {
            facts.push((target, Narrowing::NotNull));
            return facts;
        }
        match &body.exprs[value] {
            Expr::SafeCall { call, .. } => {
                if let Some(proved) = ctx.refinements.safe_call_facts.get(&value) {
                    facts.extend(proved.iter().cloned());
                }
                if let Some(contract) = ctx.call_contract_narrowings.get(call) {
                    facts.extend(contract.on_not_null.iter().cloned());
                }
                return facts;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } => {
                if let InferTy::Resolved(cast_ty) = ctx.expr_ty(value)
                    && !cast_ty.has_error(ctx.db)
                    && let Some(target) = resolve_narrow_target(ctx, place_read(body, *operand))
                {
                    let narrowed = crate::kotlin_view::non_null(ctx.db, ctx.view, cast_ty);
                    facts.push((target, Narrowing::IsType(narrowed)));
                }
                value = *operand;
            }
            _ => return facts,
        }
    }
}

/// Facts on a diverging Elvis continuation. Kotlin also keeps the fact
/// from a safe cast of the source receiver if a selector writes that
/// receiver, as in `SafeCastElvisWriteIsClean.kt`. The chain's recorded
/// end facts still describe its other places. Follow only the original
/// source for this additional fact, without replaying intermediate
/// selectors' facts.
pub(crate) fn elvis_non_null_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let mut facts = non_null_facts(ctx, expr);
    let body = &ctx.bwsm.body;
    let mut source = expr;
    let mut through_safe_call = false;
    loop {
        match &body.exprs[source] {
            Expr::SafeCall { receiver, .. } => {
                through_safe_call = true;
                source = *receiver;
            }
            Expr::Cast {
                expr: operand,
                safe: true,
                ..
            } if matches!(
                body.exprs[*operand],
                Expr::SafeCall { .. } | Expr::Cast { safe: true, .. }
            ) =>
            {
                source = *operand;
            }
            _ => break,
        }
    }
    if through_safe_call && matches!(body.exprs[source], Expr::Cast { safe: true, .. }) {
        for fact in non_null_facts(ctx, source) {
            if !facts.contains(&fact) {
                facts.push(fact);
            }
        }
    }
    facts
}

/// The facts that hold once `expr` gave a value of type `ty`, as a type test
/// or a cast proves it: the place is a `ty`, and where `ty` has no null,
/// those of [`non_null_facts`] that this doesn't imply.
pub(crate) fn type_facts<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
) -> NarrowingVec<'db> {
    let is_type =
        |place| resolve_narrow_target(ctx, place).map(|target| (target, Narrowing::IsType(ty)));
    if let Some(fact) = is_type(expr) {
        return vec![fact];
    }
    let mut facts = if excludes_null(ctx.db, ctx.view, ty) {
        non_null_facts(ctx, expr)
    } else {
        Vec::new()
    };
    facts.extend(is_type(place_read(&ctx.bwsm.body, expr)));
    facts
}

/// Whether `ty` is known and none of its values is null.
pub(crate) fn excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    !ty.has_error(db)
        && ty.nullability(db) == vlie_types::Nullability::NotNull
        && !crate::kotlin_view::holds_null(db, view, ty)
}

/// The expression that reads the value of `expr`: the selector of a safe
/// call, so `a?.b` reads the place `a.b`, else `expr` itself.
pub(crate) fn place_read<'db>(body: &Body<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    match &body.exprs[expr] {
        Expr::SafeCall { call, .. } => *call,
        _ => expr,
    }
}

pub(crate) fn bool_literal<'db>(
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
pub(crate) fn is_non_null_bool<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let db = ctx.db;
    matches!(
        ctx.expr_ty(expr),
        vlie_types::InferTy::Resolved(t)
            if !t.has_error(db)
                && t.nullability(db) == vlie_types::Nullability::NotNull
                && crate::kotlin_view::primitive_of(db, t)
                    == Some(vlie_types::PrimitiveType::Boolean)
    )
}

/// Resolve an expression to the local binding it references directly against
/// `scopes`, handling both `Expr::LocalRef` and single-segment `Expr::Path`.
///
/// Active inference walks resolve locals through
/// [`crate::context::InferenceContext::resolve_local`] instead so conditional
/// Java pattern scopes are judged on demand against the walk's live facts.
pub(crate) fn resolve_local<'db>(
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

pub(super) fn is_null_expr<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> bool {
    matches!(&exprs[expr_id], Expr::Literal(lit) if matches!(lit.kind, vlie_hir::LiteralKind::Null))
}
