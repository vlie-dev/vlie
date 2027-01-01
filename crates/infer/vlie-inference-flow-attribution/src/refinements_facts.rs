// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a condition, a cast or a non-null value proves about the places it
//! reads.

use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{BindingId, Body, BodyScopes, Expr, ExprId};
use vlie_salsa::Db;
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};

/// Facts established by one outcome of a boolean condition.
pub type NarrowingVec<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// The facts that hold once `expr` gave a non-null value: the place it names
/// isn't null, the selector of a safe call ran, the operand of a safe cast
/// `v as? T` gave a `T` (which proves the operand's own facts too), and any
/// `returnsNotNull() implies` contract recorded on a call (or safe call) holds.
/// The cast target refines only the place its operand reads. A cast of
/// another cast result proves that result non-null.
pub fn non_null_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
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
        if let Some(target) = resolve_fact_target::<Walk>(ctx, value) {
            facts.push((target.clone(), Narrowing::NotNull));
            collect_local_not_null_implications(ctx, target, &mut facts);
            return facts;
        }
        match &body.exprs[value] {
            Expr::SafeCall { call, .. } => {
                facts.extend(ctx.refinements.non_null_result(value));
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
                    && let Some(target) =
                        resolve_fact_target::<Walk>(ctx, place_read(body, *operand))
                {
                    let narrowed = vlie_type_hierarchy::kotlin_nullability::non_null(
                        ctx.db, ctx.view, cast_ty,
                    );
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
pub fn elvis_non_null_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> NarrowingVec<'db> {
    let mut facts = non_null_facts::<Walk>(ctx, expr);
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
        for fact in non_null_facts::<Walk>(ctx, source) {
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
pub fn type_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: Type<'db>,
) -> NarrowingVec<'db> {
    let is_type = |place| {
        resolve_fact_target::<Walk>(ctx, place).map(|target| (target, Narrowing::IsType(ty)))
    };
    if let Some(fact) = is_type(expr) {
        let target = fact.0.clone();
        let mut facts = vec![fact];
        let non_null = excludes_null(ctx.db, ctx.view, ty);
        if non_null {
            collect_local_not_null_implications(ctx, target, &mut facts);
        }
        if non_null && let Some(contract) = ctx.call_contract_narrowings.get(&expr) {
            facts.extend(contract.on_not_null.iter().cloned());
        }
        return facts;
    }
    let mut facts = if excludes_null(ctx.db, ctx.view, ty) {
        non_null_facts::<Walk>(ctx, expr)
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
    target: NarrowTarget<'db>,
    out: &mut NarrowingVec<'db>,
) {
    let mut worklist = vec![target];
    let mut visited = FxHashSet::default();
    while let Some(current) = worklist.pop() {
        if !visited.insert(current.clone()) {
            continue;
        }
        let Some(imp) = ctx.refinements.implications_for(&current) else {
            continue;
        };
        for fact in &imp.on_not_null {
            if !out.contains(fact) {
                out.push(fact.clone());
            }
            let (next, narrowing) = fact;
            if (matches!(narrowing, Narrowing::NotNull)
                || matches!(narrowing, Narrowing::IsType(ty) if excludes_null(ctx.db, ctx.view, *ty)))
                && !visited.contains(next)
            {
                worklist.push(next.clone());
            }
        }
    }
}

/// Whether `ty` is known and none of its values is null.
pub fn excludes_null<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    type_excludes_null(db, view, ty)
}

/// Whether the type's structure and declared bounds prove it excludes null.
pub fn type_excludes_null<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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

/// Whether `expr` has a resolved, non-null Kotlin `Boolean` type (so a failed
/// `== true` test guarantees `false`, and a failed `== false` test guarantees
/// `true`).
pub fn is_non_null_bool<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> bool {
    let db = ctx.db;
    matches!(
        ctx.expr_ty(expr),
        vlie_type_model::InferTy::Resolved(t)
            if !t.has_error(db)
                && t.nullability(db) == vlie_type_model::Nullability::NotNull
                && vlie_type_views::kotlin_view::primitive_of(db, t)
                    == Some(vlie_type_model::PrimitiveType::Boolean)
    )
}

/// Resolve an expression to the local binding it references directly against
/// `scopes`, handling both `Expr::LocalRef` and single-segment `Expr::Path`.
///
/// Active inference walks resolve locals through
/// [`vlie_inference_context::context::InferenceContext::resolve_local`] instead so conditional
/// Java pattern scopes are judged on demand against the walk's live facts.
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

/// Is null expr.
pub fn is_null_expr<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> bool {
    matches!(&exprs[expr_id], Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::Null))
}
