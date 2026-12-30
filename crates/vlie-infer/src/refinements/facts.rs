// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a condition, a cast or a non-null value proves about the places it
//! reads.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_def::ClassViewKey;
use vlie_hir::{BindingId, Body, BodyScopes, Expr, ExprId};
use vlie_salsa::Db;
use vlie_types::{InferTy, Type, TypeKind};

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
            let local = match &target {
                NarrowTarget::Local(binding) => Some(*binding),
                _ => None,
            };
            facts.push((target, Narrowing::NotNull));
            if let Some(binding) = local {
                collect_local_not_null_implications(ctx, binding, &mut facts);
            }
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
/// receiver, as in `UnresolvedReference_safe_cast_elvis_write.kt`. The chain's recorded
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
        let local = match &fact.0 {
            NarrowTarget::Local(binding) => Some(*binding),
            _ => None,
        };
        let mut facts = vec![fact];
        let non_null = excludes_null(ctx.db, ctx.view, ty);
        if let Some(binding) = local {
            let mut visited = FxHashSet::default();
            let mut cur = binding;
            while visited.insert(cur)
                && let Some(imp) = ctx.refinements.implications(cur)
                && let Some(aliased) = &imp.alias_of
            {
                let alias_fact = (aliased.clone(), Narrowing::IsType(ty));
                if !facts.contains(&alias_fact) {
                    facts.push(alias_fact);
                }
                if let NarrowTarget::Local(next) = aliased {
                    cur = *next;
                } else {
                    break;
                }
            }
            if non_null {
                collect_local_not_null_implications(ctx, binding, &mut facts);
            }
        }
        if non_null && let Some(contract) = ctx.call_contract_narrowings.get(&expr) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        return facts;
    }
    let mut facts = if excludes_null(ctx.db, ctx.view, ty) {
        non_null_facts(ctx, expr)
    } else {
        Vec::new()
    };
    facts.extend(is_type(place_read(&ctx.bwsm.body, expr)));
    facts
}

/// Collect transitive `on_not_null` implications stored on `binding` using a
/// bounded worklist so chained local aliases and safe-call locals propagate
/// without recursion (`REQ-9889`).
fn collect_local_not_null_implications<'db>(
    ctx: &InferenceContext<'db>,
    binding: BindingId<'db>,
    out: &mut NarrowingVec<'db>,
) {
    const MAX_IMPLICATION_HOPS: usize = 64;
    let mut worklist = vec![binding];
    let mut visited = FxHashSet::default();
    for _ in 0..MAX_IMPLICATION_HOPS {
        let Some(current) = worklist.pop() else {
            break;
        };
        if !visited.insert(current) {
            continue;
        }
        let Some(imp) = ctx.refinements.implications(current) else {
            continue;
        };
        for fact in &imp.on_not_null {
            if !out.contains(fact) {
                out.push(fact.clone());
            }
            if let (NarrowTarget::Local(next), narrowing) = fact
                && (matches!(narrowing, Narrowing::NotNull)
                    || matches!(narrowing, Narrowing::IsType(ty) if excludes_null(ctx.db, ctx.view, *ty)))
                && !visited.contains(next)
            {
                worklist.push(*next);
            }
        }
    }
}

/// Whether `ty` is known and none of its values is null.
pub(crate) fn excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    type_excludes_null(db, view, ty)
}

/// Whether the type's structure and declared bounds prove it excludes null.
pub fn type_excludes_null<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> bool {
    // As in Kotlin's canBeNull, a single non-null intersection component
    // or upper bound excludes null. The outer flag alone is insufficient
    // for compound types and unresolved variables. A bounded walk also
    // covers recursively declared bounds without claiming an unknown fact.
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
            TypeKind::Alias { expansion, .. }
                if ty.nullability(db) == vlie_types::Nullability::NotNull =>
            {
                pending.push(*expansion);
            }
            TypeKind::TypeParam { owner, index } => {
                if ty.nullability(db) == vlie_types::Nullability::NotNull
                    && let Some(bounds) =
                        crate::declared_bounds::declared_bounds_as_written(db, view, *owner, *index)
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
                // Modeled Kotlin builtin types (Any, String, etc.) can carry an
                // unresolved declaration origin without a stdlib JAR even though
                // their non-null forms exclude `null`.
                return true;
            }
            _ => {}
        }
    }
    false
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
