// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a condition, a cast or a non-null value proves about the places it
//! reads.

use vlie_hir::{BinaryOp, BindingId, Body, BodyScopes, Expr, ExprId, UnaryOp};
use vlie_types::{InferTy, Type};

use crate::context::{InferenceContext, resolve_type_ref_impl};
use crate::walk::resolve_narrow_target;

use super::{NarrowTarget, Narrowing, collect_assigned_targets};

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
    let mut facts = if excludes_null(ctx, ty) {
        non_null_facts(ctx, expr)
    } else {
        Vec::new()
    };
    facts.extend(is_type(place_read(&ctx.bwsm.body, expr)));
    facts
}

/// Whether `ty` is known and none of its values is null.
pub(crate) fn excludes_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    !ty.has_error(ctx.db)
        && ty.nullability(ctx.db) == vlie_types::Nullability::NotNull
        && !crate::kotlin_view::holds_null(ctx.db, ctx.view, ty)
}

/// The expression that reads the value of `expr`: the selector of a safe
/// call, so `a?.b` reads the place `a.b`, else `expr` itself.
pub(crate) fn place_read<'db>(body: &Body<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    match &body.exprs[expr] {
        Expr::SafeCall { call, .. } => *call,
        _ => expr,
    }
}

/// Returns `(positive_narrowings, negative_narrowings)` where:
/// - positive: apply in the then-branch (condition true)
/// - negative: apply in the else-branch / continuation (condition false)
///
/// `checked` gives the type a type test names as the walker resolved it, in
/// the scope the test is written in, so a member type of an enclosing class
/// (`o instanceof Custom c` for a nested `Custom`) narrows to that class and
/// not to the `Error` the import map alone gives it (JLS 6.5.5.1).
pub(crate) fn extract_narrowings<'db>(
    ctx: &InferenceContext<'db>,
    condition: ExprId<'db>,
    checked: &dyn Fn(ExprId<'db>) -> Option<Type<'db>>,
) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
    let body = &ctx.bwsm.body;
    let fim = ctx.fim();
    let db = ctx.db;
    let mut positive = Vec::new();
    let mut negative = Vec::new();

    // Kotlin smart-cast transfer functions: a true conjunction and a false
    // disjunction establish facts about both operands. The opposite outcomes
    // do not identify which operand decided the result.
    let mut pending = vec![(condition, false, true, true)];
    while let Some((id, negated, on_true, on_false)) = pending.pop() {
        match &body.exprs[id] {
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::And | BinaryOp::BitAnd,
            } if (!negated && on_true) || (negated && on_false) => {
                pending.push((*rhs, negated, !negated, negated));
                pending.push((*lhs, negated, !negated, negated));
                continue;
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Or | BinaryOp::BitOr,
            } if (!negated && on_false) || (negated && on_true) => {
                pending.push((*rhs, negated, negated, !negated));
                pending.push((*lhs, negated, negated, !negated));
                continue;
            }
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Not,
            } => {
                pending.push((*expr, !negated, on_true, on_false));
                continue;
            }
            _ => {}
        }

        // Visit operands in evaluation order. Reconstructing the guard after
        // evaluation must not reintroduce a fact killed by a later operand.
        if !positive.is_empty() || !negative.is_empty() {
            let writes = collect_assigned_targets(ctx, id);
            if !writes.is_empty() {
                let keeps_fact = |(target, _): &(NarrowTarget<'db>, Narrowing<'db>)| {
                    !writes.iter().any(|written| target.is_within(written))
                };
                positive.retain(keeps_fact);
                negative.retain(keeps_fact);
            }
        }
        let mut record = |target, fact, outcome| {
            if outcome && on_true {
                positive.push((target, fact));
            } else if !outcome && on_false {
                negative.push((target, fact));
            }
        };
        match &body.exprs[id] {
            Expr::TypeCheck {
                expr,
                binding,
                target_type,
                negated: inverted,
                ..
            } => {
                let ty = checked(id).unwrap_or_else(|| resolve_type_ref_impl(db, fim, target_type));
                let matches = !(negated ^ inverted);
                if let Some(binding) = binding {
                    // The two independent exits each own their copy of the target.
                    let target = NarrowTarget::Local(*binding);
                    record(target.clone(), Narrowing::IsType(ty), matches);
                    record(target, Narrowing::IsNotType(ty), !matches);
                }
                // JLS 15.20.2 narrows only the pattern variable in Java.
                if fim.language != vlie_common::Language::Java {
                    for (target, fact) in type_facts(ctx, *expr, ty) {
                        record(target, fact, matches);
                    }
                    if let Some(target) = resolve_narrow_target(ctx, place_read(body, *expr)) {
                        record(target, Narrowing::IsNotType(ty), !matches);
                    }
                }
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: op @ (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe),
            } => {
                let equal = matches!(op, BinaryOp::Eq | BinaryOp::RefEq) ^ negated;
                let subject = if is_null_expr(*lhs, &body.exprs) {
                    *rhs
                } else if is_null_expr(*rhs, &body.exprs) {
                    *lhs
                } else {
                    if let Some((subject, expected_bool)) = match (
                        bool_literal(*lhs, &body.exprs),
                        bool_literal(*rhs, &body.exprs),
                    ) {
                        (Some(b), None) => Some((*rhs, b)),
                        (None, Some(b)) => Some((*lhs, b)),
                        _ => None,
                    } {
                        for (target, fact) in non_null_facts(ctx, subject) {
                            record(target, fact, equal);
                        }
                        if is_non_null_bool(ctx, subject) {
                            pending.push((subject, equal != expected_bool, on_true, on_false));
                        } else if equal && on_true {
                            pending.push((subject, !expected_bool, true, false));
                        } else if !equal && on_false {
                            pending.push((subject, expected_bool, false, true));
                        }
                        continue;
                    }
                    // A value that equals a literal is no `null`.
                    let is_value = |operand: ExprId<'db>| {
                        matches!(
                            body.exprs[operand],
                            Expr::Literal(_) | Expr::StringConcat(_)
                        )
                    };
                    let subject = match (is_value(*lhs), is_value(*rhs)) {
                        (true, false) => *rhs,
                        (false, true) => *lhs,
                        _ => continue,
                    };
                    for (target, fact) in non_null_facts(ctx, subject) {
                        record(target, fact, equal);
                    }
                    continue;
                };
                for (target, fact) in non_null_facts(ctx, subject) {
                    record(target, fact, !equal);
                }
                if let Some(target) = resolve_narrow_target(ctx, subject) {
                    record(target, Narrowing::Null, equal);
                }
                if let Some(facts) = ctx.call_contract_narrowings.get(&subject) {
                    for (target, narrowing) in &facts.on_null {
                        record(target.clone(), narrowing.clone(), equal);
                    }
                }
            }
            Expr::Call { .. } => {
                if let Some(facts) = ctx.call_contract_narrowings.get(&id) {
                    for (target, narrowing) in &facts.on_true {
                        record(target.clone(), narrowing.clone(), !negated);
                    }
                    for (target, narrowing) in &facts.on_false {
                        record(target.clone(), narrowing.clone(), negated);
                    }
                }
            }
            Expr::SafeCall { call, .. } => {
                // Reached when comparing a safe call against a boolean literal
                // (`a?.f() == true` / `== false`), where the matching outcome
                // (selected by the single active polarity `on_true != on_false`)
                // proves the call's matching return contract.
                if let Some(facts) = ctx.call_contract_narrowings.get(call) {
                    for (target, narrowing) in &facts.on_true {
                        record(target.clone(), narrowing.clone(), !negated);
                    }
                    for (target, narrowing) in &facts.on_false {
                        record(target.clone(), narrowing.clone(), negated);
                    }
                }
            }
            Expr::NotNullAssert(inner) => {
                for (target, fact) in non_null_facts(ctx, *inner) {
                    record(target, fact, !negated);
                }
            }
            _ => {}
        }
    }
    (positive, negative)
}

fn bool_literal<'db>(expr_id: ExprId<'db>, exprs: &la_arena::Arena<Expr<'db>>) -> Option<bool> {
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
