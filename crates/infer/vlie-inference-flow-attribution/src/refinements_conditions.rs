// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Transfer facts for the true and false outcomes of a condition.

use rustc_hash::FxHashSet;
use vlie_core::Language;
use vlie_hir_queries::{BinaryOp, Expr, ExprId, UnaryOp};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::equality::Equality;
use crate::refinements_facts::{non_null_facts, type_facts};
use vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target;
use vlie_inference_context::context::{InferenceContext, resolve_type_ref_impl};
use vlie_inference_context::refinements::{
    collect_assigned_targets, common_facts, is_non_null_bool,
};
use vlie_inference_flow_facts::facts::is_null_expr;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, NarrowingVec, bool_literal, place_read};

#[derive(Default)]
struct ConditionFacts<'db> {
    positive: NarrowingVec<'db>,
    negative: NarrowingVec<'db>,
    writes: FxHashSet<NarrowTarget<'db>>,
}

impl<'db> ConditionFacts<'db> {
    fn outcome(&mut self, value: bool) -> &mut NarrowingVec<'db> {
        if value {
            &mut self.positive
        } else {
            &mut self.negative
        }
    }

    fn negate(&mut self) {
        std::mem::swap(&mut self.positive, &mut self.negative);
    }

    fn clear_written(&mut self, writes: &FxHashSet<NarrowTarget<'db>>) {
        let keeps = |(target, _): &(NarrowTarget<'db>, Narrowing<'db>)| {
            !writes.iter().any(|written| target.is_within(written))
        };
        self.positive.retain(keeps);
        self.negative.retain(keeps);
    }

    fn combine(
        mut self,
        ctx: &InferenceContext<'db>,
        mut right: Self,
        op: BinaryOp,
        lhs: ExprId<'db>,
        rhs: ExprId<'db>,
    ) -> Self {
        // A true disjunction or false conjunction is reached either by
        // short-circuiting or by evaluating the right operand after the
        // opposite left outcome. Only facts common to both paths hold.
        let saturating = matches!(op, BinaryOp::Or | BinaryOp::BitOr);
        let is_kotlin = ctx.fim().language != Language::Java;
        if is_kotlin {
            if ctx.refinements.right_ends_normal_flow(lhs, rhs) {
                // The right operand cannot reach the continuation. Only the
                // short-circuit path remains, including its pre-write facts.
                self.outcome(!saturating).clear();
                return self;
            }
            // A saturating left literal short-circuits without evaluating
            // the right operand (`true || rhs`, `false && rhs`).
            if matches!(op, BinaryOp::And | BinaryOp::Or)
                && bool_literal(lhs, &ctx.bwsm.body.exprs) == Some(saturating)
            {
                self.outcome(!saturating).clear();
                return self;
            }
            // A non-saturating literal leaves the other operand's value
            // unchanged. The literal itself has no writes or facts.
            if bool_literal(lhs, &ctx.bwsm.body.exprs) == Some(!saturating) {
                return right;
            }
            if bool_literal(rhs, &ctx.bwsm.body.exprs) == Some(!saturating) {
                return self;
            }
        }
        let skipped = std::mem::take(self.outcome(saturating));
        self.clear_written(&right.writes);
        if is_kotlin && !skipped.is_empty() {
            let mut ran = self.outcome(!saturating).clone();
            ran.append(right.outcome(saturating));
            *self.outcome(saturating) = common_facts(ctx, &skipped, &ran);
        }
        // Java pattern variables follow the JLS's definite-match rules:
        // only the non-saturating outcome introduces bindings from both sides.
        self.outcome(!saturating).append(right.outcome(!saturating));
        self.writes.extend(right.writes);
        self
    }
}

/// Worklist steps for evaluating the condition tree in operand order without
/// recursion. Each completed subtree leaves its two outcomes and writes.
enum Step<'db> {
    Visit(ExprId<'db>),
    Combine {
        op: BinaryOp,
        lhs: ExprId<'db>,
        rhs: ExprId<'db>,
    },
    Negate,
    ElvisBoolean {
        lhs: ExprId<'db>,
        fallback: bool,
    },
    CompareBool {
        subject: ExprId<'db>,
        equal: bool,
        expected: bool,
        literal: ExprId<'db>,
    },
}

/// Returns `(positive_narrowings, negative_narrowings)` where:
/// - positive: apply in the then-branch (condition true)
/// - negative: apply in the else-branch / continuation (condition false)
///
/// `checked` gives the type a type test names as the walker resolved it, in
/// the scope the test is written in, so a member type of an enclosing class
/// (`o instanceof Custom c` for a nested `Custom`) narrows to that class and
/// not to the `Error` the import map alone gives it (JLS 6.5.5.1).
pub fn extract_narrowings<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    condition: ExprId<'db>,
    checked: impl Fn(ExprId<'db>) -> Option<Type<'db>>,
) -> (NarrowingVec<'db>, NarrowingVec<'db>) {
    let body = &ctx.bwsm.body;
    let mut pending = vec![Step::Visit(condition)];
    let mut results: Vec<ConditionFacts<'db>> = Vec::new();
    while let Some(step) = pending.pop() {
        match step {
            Step::Visit(id) => match &body.exprs[id] {
                Expr::BinaryOp {
                    lhs,
                    rhs,
                    op: op @ (BinaryOp::And | BinaryOp::Or | BinaryOp::BitAnd | BinaryOp::BitOr),
                } => {
                    pending.push(Step::Combine {
                        op: *op,
                        lhs: *lhs,
                        rhs: *rhs,
                    });
                    pending.push(Step::Visit(*rhs));
                    pending.push(Step::Visit(*lhs));
                }
                Expr::UnaryOp {
                    expr,
                    op: UnaryOp::Not,
                } => {
                    pending.push(Step::Negate);
                    pending.push(Step::Visit(*expr));
                }
                Expr::Elvis { expr, fallback }
                    if ctx.fim().language != Language::Java
                        && let Some(fallback) = bool_literal(*fallback, &body.exprs) =>
                {
                    pending.push(Step::ElvisBoolean {
                        lhs: *expr,
                        fallback,
                    });
                    pending.push(Step::Visit(*expr));
                }
                Expr::BinaryOp {
                    lhs,
                    rhs,
                    op: op @ (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe),
                } if let Some((subject, expected)) = boolean_comparison(ctx, *lhs, *rhs) => {
                    let equal = matches!(op, BinaryOp::Eq | BinaryOp::RefEq);
                    let literal = if subject == *lhs { *rhs } else { *lhs };
                    pending.push(Step::CompareBool {
                        subject,
                        equal,
                        expected,
                        literal,
                    });
                    pending.push(Step::Visit(subject));
                }
                _ => results.push(atomic_facts::<Walk>(ctx, id, &checked)),
            },
            Step::Combine { op, lhs, rhs } => {
                let right = results.pop().unwrap_or_default();
                let left = results.pop().unwrap_or_default();
                results.push(left.combine(ctx, right, op, lhs, rhs));
            }
            Step::Negate => {
                if let Some(facts) = results.last_mut() {
                    facts.negate();
                }
            }
            Step::ElvisBoolean { lhs, fallback } => {
                if let Some(facts) = results.last_mut()
                    && !is_non_null_bool(ctx, lhs)
                {
                    // A value different from the literal fallback must have
                    // come from the non-null left operand.
                    facts.outcome(fallback).clear();
                    facts
                        .outcome(!fallback)
                        .extend(non_null_facts::<Walk>(ctx, lhs));
                }
            }
            Step::CompareBool {
                subject,
                equal,
                expected,
                literal,
            } => {
                if let Some(facts) = results.last_mut() {
                    if equal != expected {
                        facts.negate();
                    }
                    if !is_non_null_bool(ctx, subject) {
                        // Equality to the literal proves the subject is not
                        // null; inequality need not establish the other value.
                        facts.outcome(!equal).clear();
                    }
                    let mut proved = ConditionFacts::default();
                    proved
                        .outcome(equal)
                        .extend(non_null_facts::<Walk>(ctx, subject));
                    proved.clear_written(&facts.writes);
                    proved.positive.append(&mut facts.positive);
                    proved.negative.append(&mut facts.negative);
                    facts.positive = proved.positive;
                    facts.negative = proved.negative;
                    if ctx.fim().language != Language::Java
                        && let Some(target) =
                            resolve_fact_target::<Walk>(ctx, place_read(&ctx.bwsm.body, subject))
                        && !facts.writes.iter().any(|w| target.is_within(w))
                        && let Some(case) =
                            vlie_inference_context::when_case::case_in_progress(ctx, literal)
                    {
                        facts
                            .outcome(!equal)
                            .push((target, Narrowing::NotEqualTo(case)));
                    }
                }
            }
        }
    }
    let facts = results.pop().unwrap_or_default();
    (facts.positive, facts.negative)
}

fn boolean_comparison<'db>(
    ctx: &InferenceContext<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
) -> Option<(ExprId<'db>, bool)> {
    let exprs = &ctx.bwsm.body.exprs;
    if is_null_expr(lhs, exprs) || is_null_expr(rhs, exprs) {
        return None;
    }
    match (bool_literal(lhs, exprs), bool_literal(rhs, exprs)) {
        (Some(value), None) => Some((rhs, value)),
        (None, Some(value)) => Some((lhs, value)),
        _ => None,
    }
}

/// The operand that a comparison tests for `null`: the other one is the
/// literal or, in Kotlin, has the type `Nothing?`.
pub fn null_comparison_subject<'db>(
    ctx: &InferenceContext<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
) -> Option<ExprId<'db>> {
    let exprs = &ctx.bwsm.body.exprs;
    if is_null_expr(lhs, exprs) {
        return Some(rhs);
    }
    if is_null_expr(rhs, exprs) {
        return Some(lhs);
    }
    if is_null_value(ctx, lhs) {
        Some(rhs)
    } else {
        is_null_value(ctx, rhs).then_some(lhs)
    }
}

/// The operand proved non-null on the equal outcome of a comparison.
/// A non-null literal proves the other operand independently of its type.
/// For two non-literals, Kotlin requires exactly one non-null typed operand.
pub fn equality_non_null_subject<'db>(
    ctx: &InferenceContext<'db>,
    lhs: &ExprId<'db>,
    rhs: &ExprId<'db>,
) -> Option<ExprId<'db>> {
    // A value that equals a non-null literal is no null.
    let is_value = |id| is_non_null_equality_literal(ctx, id);
    let subject = match (is_value(*lhs), is_value(*rhs)) {
        (true, false) => Some(*rhs),
        (false, true) => Some(*lhs),
        (true, true) => return None,
        (false, false) => None,
    };
    subject.or_else(|| {
        match (
            equality_value_is_non_null(ctx, *lhs),
            equality_value_is_non_null(ctx, *rhs),
        ) {
            (true, false) => Some(*rhs),
            (false, true) => Some(*lhs),
            _ => None,
        }
    })
}

/// Kotlin lowers both strings and templates as concatenations. Only the
/// synthetic string parts are literal text; interpolated expressions have
/// their own source ranges, even when they are literals themselves.
pub fn is_non_null_equality_literal<'db>(
    ctx: &InferenceContext<'db>,
    operand: ExprId<'db>,
) -> bool {
    match &ctx.bwsm.body.exprs[operand] {
        Expr::Literal(lit) => !matches!(lit.kind, vlie_hir_queries::LiteralKind::Null),
        Expr::StringConcat(parts) => parts.iter().all(|part| {
            ctx.expr_range(*part).is_empty()
                && matches!(&ctx.bwsm.body.exprs[*part], Expr::Literal(lit) if matches!(lit.kind, vlie_hir_queries::LiteralKind::String(_)))
        }),
        _ => false,
    }
}

/// Before language version 2.5, Kotlin treats types without a nullable
/// marker as non-null, including platform types and unmarked type parameters.
/// From 2.5 on, neither a platform type nor a type parameter that can hold
/// null proves the other operand non-null. Java retains its literal-based
/// transfer. Unresolved expressions prove nothing.
fn equality_value_is_non_null<'db>(ctx: &InferenceContext<'db>, operand: ExprId<'db>) -> bool {
    match &ctx.bwsm.body.exprs[operand] {
        Expr::StringConcat(_) => true,
        _ => {
            ctx.fim().language != Language::Java
                && ctx
                    .table
                    .peek_resolved(&ctx.expr_ty(operand), ctx.db)
                    .is_some_and(|ty| {
                        !ty.has_error(ctx.db) && compares_as_non_null(ctx, operand, ty)
                    })
        }
    }
}

fn compares_as_non_null<'db>(
    ctx: &InferenceContext<'db>,
    operand: ExprId<'db>,
    ty: Type<'db>,
) -> bool {
    let version = vlie_salsa::resolve_target_versions(ctx.db, ctx.file).kotlin;
    if version < vlie_core::KotlinVersion::V2_5 {
        return ty.nullability(ctx.db) != Nullability::Nullable;
    }
    match ty.nullability(ctx.db) {
        Nullability::NotNull => {
            !vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, ty)
        }
        // kotlinc types a Java constant as non-null.
        Nullability::Unknown => vlie_name_resolution::constant::kotlin_constant_value_in(
            ctx.db,
            ctx.func,
            &ctx.bwsm,
            ctx.fim(),
            operand,
        )
        .is_some(),
        Nullability::Nullable => false,
    }
}

/// A literal or a Kotlin value whose attributed type proves it is null.
/// The null component of a smart-cast intersection carries that proof even
/// when the intersection retains the original member scope.
pub fn is_null_value<'db>(ctx: &InferenceContext<'db>, operand: ExprId<'db>) -> bool {
    if is_null_expr(operand, &ctx.bwsm.body.exprs) {
        return true;
    }
    if ctx.fim().language == Language::Java {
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

/// The null component of a nullable intersection is still a null-only type.
pub fn is_null_only_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    if ty.nullability(db) != Nullability::Nullable {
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

fn assigned_targets_of<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
) -> FxHashSet<NarrowTarget<'db>> {
    match &ctx.bwsm.body.exprs[id] {
        Expr::Literal(_) | Expr::LocalRef(_) | Expr::Path(_) => FxHashSet::default(),
        _ => collect_assigned_targets(ctx, id),
    }
}

fn atomic_facts<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    checked: &impl Fn(ExprId<'db>) -> Option<Type<'db>>,
) -> ConditionFacts<'db> {
    let body = &ctx.bwsm.body;
    let mut facts = ConditionFacts::default();
    match &body.exprs[id] {
        Expr::TypeCheck {
            expr,
            binding,
            target_type,
            negated,
            ..
        } => {
            facts.writes = assigned_targets_of(ctx, id);
            let ty = checked(id)
                .unwrap_or_else(|| resolve_type_ref_impl(ctx.db, ctx.fim(), target_type));
            if let Some(binding) = binding {
                // The two independent exits each own their copy of the target.
                let target = NarrowTarget::Local(*binding);
                facts
                    .outcome(!negated)
                    .push((target.clone(), Narrowing::IsType(ty)));
                facts
                    .outcome(*negated)
                    .push((target, Narrowing::IsNotType(ty)));
            }
            // JLS 15.20.2 narrows only the pattern variable in Java.
            if ctx.fim().language != Language::Java {
                facts
                    .outcome(!negated)
                    .extend(type_facts::<Walk>(ctx, *expr, ty));
                if let Some(target) = resolve_fact_target::<Walk>(ctx, place_read(body, *expr)) {
                    facts
                        .outcome(*negated)
                        .push((target, Narrowing::IsNotType(ty)));
                }
            }
        }
        Expr::BinaryOp {
            lhs,
            rhs,
            op: op @ (BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe),
        } => {
            let lhs_writes = assigned_targets_of(ctx, *lhs);
            let rhs_writes = assigned_targets_of(ctx, *rhs);
            let equal = matches!(op, BinaryOp::Eq | BinaryOp::RefEq);
            if let Some(subject) = null_comparison_subject(ctx, *lhs, *rhs) {
                facts
                    .outcome(!equal)
                    .extend(non_null_facts::<Walk>(ctx, subject));
                if let Some(target) = resolve_fact_target::<Walk>(ctx, subject) {
                    if let Some(imp) = ctx.refinements.implications_for(&target) {
                        facts.outcome(equal).extend(imp.on_null.iter().cloned());
                    }
                    facts.outcome(equal).push((target, Narrowing::Null));
                }
                if let Some(contract) = ctx.call_contract_narrowings.get(&subject) {
                    facts
                        .outcome(equal)
                        .extend(contract.on_null.iter().cloned());
                }
                // The right operand can assign the place the left one read.
                if subject == *lhs && !rhs_writes.is_empty() {
                    facts.clear_written(&rhs_writes);
                }
                facts.writes = lhs_writes;
                facts.writes.extend(rhs_writes);
            } else {
                if let Some(subject) = equality_non_null_subject(ctx, lhs, rhs) {
                    facts
                        .outcome(equal)
                        .extend(non_null_facts::<Walk>(ctx, subject));
                    if subject == *lhs && !facts.outcome(equal).is_empty() && !rhs_writes.is_empty()
                    {
                        facts.clear_written(&rhs_writes);
                    }
                }
                facts.writes = lhs_writes;
                facts.writes.extend(rhs_writes);
                let equality = match op {
                    BinaryOp::RefEq | BinaryOp::RefNe => Equality::Identity,
                    _ => Equality::Structural,
                };
                let (of_left, of_right) =
                    crate::equality::equal_type_facts::<Walk>(ctx, *lhs, *rhs, equality);
                facts.outcome(equal).extend(of_left);
                facts.outcome(equal).extend(of_right);
                // Where the operands compared unequal, each place among them
                // is not the value of the other.
                if ctx.fim().language != Language::Java {
                    for (operand, value) in [(*lhs, *rhs), (*rhs, *lhs)] {
                        if let Some(target) =
                            resolve_fact_target::<Walk>(ctx, place_read(body, operand))
                            && !facts.writes.iter().any(|w| target.is_within(w))
                            && let Some(case) =
                                vlie_inference_context::when_case::case_in_progress(ctx, value)
                        {
                            facts
                                .outcome(!equal)
                                .push((target, Narrowing::NotEqualTo(case)));
                        }
                    }
                }
            }
        }
        Expr::Call { .. } | Expr::FieldAccess { .. } | Expr::SafeCall { .. } => {
            facts.writes = assigned_targets_of(ctx, id);
            let call = match &body.exprs[id] {
                // A comparison with a boolean literal selects the matching
                // return contract of a safe call.
                Expr::SafeCall { call, .. } => *call,
                _ => id,
            };
            if let Some(contract) = ctx.call_contract_narrowings.get(&call) {
                facts.positive.extend(contract.on_true.iter().cloned());
                facts.negative.extend(contract.on_false.iter().cloned());
            }
        }
        Expr::LocalRef(_) | Expr::Path(_) if ctx.fim().language != Language::Java => {
            if let Some(target) = resolve_fact_target::<Walk>(ctx, id)
                && let Some(imp) = ctx.refinements.implications_for(&target)
            {
                facts.positive.extend(imp.on_true.iter().cloned());
                facts.negative.extend(imp.on_false.iter().cloned());
            }
        }
        Expr::NotNullAssert(inner) => {
            facts.writes = assigned_targets_of(ctx, id);
            // `b!!` proves `b != null` regardless of whether the asserted
            // boolean expression evaluates to `true` or `false`.
            let asserted = non_null_facts::<Walk>(ctx, *inner);
            facts.positive.extend(asserted.iter().cloned());
            facts.negative.extend(asserted);
        }
        _ => {
            facts.writes = assigned_targets_of(ctx, id);
        }
    }
    facts
}
