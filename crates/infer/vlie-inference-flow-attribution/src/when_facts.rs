// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an entry of a Kotlin `when` tells about the values its conditions
//! test (SPC-0560): the entry's body runs where one of them held, and each
//! later entry where all of them failed.

use rustc_hash::FxHashSet;
use vlie_core::KotlincChange;
use vlie_hir_queries::{Expr, ExprId, LiteralKind, Pat, PatId};

use crate::refinements_conditions::{equality_non_null_subject, null_comparison_subject};
use crate::refinements_facts::non_null_facts;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::refinements::{collect_assigned_targets, common_facts};
use vlie_inference_flow_facts::{NarrowTarget, Narrowing, NarrowingVec, excludes_null, place_read};

/// What one entry's conditions, or one of them, tell.
#[derive(Default)]
pub struct EntryFacts<'db> {
    /// The facts that hold where a condition did.
    pub matched: NarrowingVec<'db>,
    /// Those that hold where every condition failed.
    pub failed: NarrowingVec<'db>,
}

impl<'db> EntryFacts<'db> {
    fn retain(&mut self, keeps: impl Fn(&NarrowTarget<'db>) -> bool) {
        self.matched.retain(|(place, _)| keeps(place));
        self.failed.retain(|(place, _)| keeps(place));
    }
}

/// What one condition tells about the subject and about its own value.
#[derive(Default)]
struct ConditionFacts<'db> {
    subject: EntryFacts<'db>,
    value: EntryFacts<'db>,
    /// Whether the subject isn't null where the condition held.
    matched_non_null: bool,
    /// Whether the subject isn't null where the condition failed.
    failed_non_null: bool,
}

/// Places that a condition assigns.
type Writes<'db> = FxHashSet<NarrowTarget<'db>>;

fn is_written<'db>(place: &NarrowTarget<'db>, writes: &Writes<'db>) -> bool {
    writes.iter().any(|written| place.is_within(written))
}

/// The conditions of the entry `pat`, in the order they are tested.
fn conditions_of<'db>(ctx: &InferenceContext<'db>, pat: PatId<'db>) -> Vec<PatId<'db>> {
    match &ctx.bwsm.body.pats[pat] {
        Pat::Or(conditions) => conditions.to_vec(),
        _ => vec![pat],
    }
}

fn writes_of<'db>(ctx: &InferenceContext<'db>, condition: PatId<'db>) -> Writes<'db> {
    let mut writes = Writes::default();
    vlie_hir_queries::each_pat_expr(&ctx.bwsm.body, condition, |expr| {
        writes.extend(collect_assigned_targets(ctx, expr));
    });
    writes
}

/// Record what the conditions `pat` and the guard `guard` of an entry of the
/// `when` `when_expr` assign: the entries after it test the value that the
/// subject had before.
pub fn record_writes<'db>(
    ctx: &mut InferenceContext<'db>,
    when_expr: ExprId<'db>,
    pat: PatId<'db>,
    guard: Option<ExprId<'db>>,
) {
    let mut writes = writes_of(ctx, pat);
    writes.extend(
        guard
            .into_iter()
            .flat_map(|guard| collect_assigned_targets(ctx, guard)),
    );
    if !writes.is_empty() {
        ctx.condition_writes
            .entry(when_expr)
            .or_default()
            .extend(writes);
    }
}

/// Whether `subject` is the `true` that lowering gives a `when` without a
/// subject, or with one that is destructured.
pub(crate) fn is_subjectless<'db>(ctx: &InferenceContext<'db>, subject: ExprId<'db>) -> bool {
    vlie_inference_context::utils::is_synthetic(ctx, subject)
        && matches!(&ctx.bwsm.body.exprs[subject], Expr::Literal(_))
}

/// The facts of the conditions `pat` of the `when` `when_expr` with the
/// subject `subject`.
///
/// The conditions test the value that the subject had when the `when` began,
/// so a condition that assigns the subject's place ends what it and each one
/// after it tell about that place.
pub fn of_entry<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    when_expr: ExprId<'db>,
    subject: ExprId<'db>,
    pat: PatId<'db>,
) -> EntryFacts<'db> {
    let without_subject = is_subjectless(ctx, subject);
    if !without_subject && !ctx.in_progress.unstable_smartcasts.is_empty() {
        let mut operands = Vec::new();
        vlie_hir_queries::each_pat_expr(&ctx.bwsm.body, pat, |expr| operands.push(expr));
        for operand in operands {
            vlie_inference_receiver_lookup::operand_types::settle_unstable_comparison_operand(
                ctx, operand,
            );
        }
    }
    let ctx = &*ctx;
    let mut entry = EntryFacts::default();
    let (target, non_null, prior) = if without_subject {
        (None, Vec::new(), None)
    } else {
        (
            vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<Walk>(
                ctx,
                place_read(&ctx.bwsm.body, subject),
            ),
            non_null_facts::<Walk>(ctx, subject),
            ctx.condition_writes.get(&when_expr),
        )
    };
    let mut own_written = Writes::default();
    for (index, condition) in conditions_of(ctx, pat).into_iter().enumerate() {
        let own = writes_of(ctx, condition);
        let facts = if without_subject {
            let facts = of_boolean::<Walk>(ctx, condition);
            if !own.is_empty() {
                entry.failed.retain(|(place, _)| !is_written(place, &own));
            }
            facts
        } else {
            let mut facts = of_condition::<Walk>(ctx, subject, target.as_ref(), condition);
            if facts.matched_non_null {
                facts.subject.matched.extend(non_null.iter().cloned());
            }
            if facts.failed_non_null {
                facts.subject.failed.extend(non_null.iter().cloned());
            }
            if !own.is_empty() {
                facts.subject.retain(|place| !is_written(place, &own));
                facts.value.retain(|place| !is_written(place, &own));
                entry.failed.retain(|(place, _)| !is_written(place, &own));
            }
            let has_prior = prior.is_some_and(|w| !w.is_empty());
            if has_prior || !own_written.is_empty() {
                // An older compiler reads the assigned place in a condition
                // that names it as the subject.
                let keeps_place = !ctx.kotlinc_has(KotlincChange::WhenSubjectAssignedInCondition);
                facts.subject.retain(|place| {
                    let written_before = prior.is_some_and(|w| is_written(place, w))
                        || is_written(place, &own_written);
                    !written_before || (keeps_place && target.as_ref() == Some(place))
                });
            }
            own_written.extend(own);
            let ConditionFacts {
                mut subject, value, ..
            } = facts;
            subject.matched.extend(value.matched);
            subject.failed.extend(value.failed);
            subject
        };
        entry.matched = if index == 0 {
            facts.matched
        } else {
            common_facts(ctx, &entry.matched, &facts.matched)
        };
        entry.failed.extend(facts.failed);
    }
    entry
}

/// The facts of a condition of a `when` without a subject.
fn of_boolean<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    condition: PatId<'db>,
) -> EntryFacts<'db> {
    match &ctx.bwsm.body.pats[condition] {
        Pat::Literal(condition) => {
            let (matched, failed) =
                vlie_inference_type_attribution::operand_attribution::narrowings_of::<Walk>(
                    ctx, *condition,
                );
            EntryFacts { matched, failed }
        }
        _ => EntryFacts::default(),
    }
}

fn of_condition<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    subject: ExprId<'db>,
    target: Option<&NarrowTarget<'db>>,
    pat: PatId<'db>,
) -> ConditionFacts<'db> {
    let mut all = ConditionFacts::default();
    let facts = &mut all.subject;
    match &ctx.bwsm.body.pats[pat] {
        Pat::Literal(value) => {
            let null_tested = null_comparison_subject(ctx, subject, *value);
            let tests_null = null_tested == Some(subject);
            let has_contract = if let Some(contract) = ctx.call_contract_narrowings.get(&subject) {
                match &ctx.bwsm.body.exprs[*value] {
                    _ if tests_null => {
                        facts.matched.extend(contract.on_null.iter().cloned());
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(true)) => {
                        facts.matched.extend(contract.on_true.iter().cloned());
                        if vlie_inference_context::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(contract.on_false.iter().cloned());
                        }
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(false)) => {
                        facts.matched.extend(contract.on_false.iter().cloned());
                        if vlie_inference_context::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(contract.on_true.iter().cloned());
                        }
                    }
                    _ => {}
                }
                true
            } else {
                false
            };
            let has_implication = if let Some(target) = target
                && let Some(imp) = ctx.refinements.implications_for(target)
            {
                match &ctx.bwsm.body.exprs[*value] {
                    _ if tests_null => {
                        facts.matched.extend(imp.on_null.iter().cloned());
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(true)) => {
                        facts.matched.extend(imp.on_true.iter().cloned());
                        if vlie_inference_context::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(imp.on_false.iter().cloned());
                        }
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(false)) => {
                        facts.matched.extend(imp.on_false.iter().cloned());
                        if vlie_inference_context::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(imp.on_true.iter().cloned());
                        }
                    }
                    _ => {}
                }
                true
            } else {
                false
            };
            if !tests_null
                && !has_contract
                && !has_implication
                && let Expr::Literal(literal) = &ctx.bwsm.body.exprs[*value]
                && let LiteralKind::Bool(expected) = literal.kind
            {
                let (pos, neg) =
                    vlie_inference_type_attribution::operand_attribution::narrowings_of::<Walk>(
                        ctx, subject,
                    );
                let (matched_facts, failed_facts) = if expected { (pos, neg) } else { (neg, pos) };
                facts.matched.extend(matched_facts);
                if vlie_inference_context::refinements::is_non_null_bool(ctx, subject) {
                    facts.failed.extend(failed_facts);
                }
            }
            match &ctx.bwsm.body.exprs[*value] {
                _ if tests_null => {
                    facts
                        .matched
                        .extend(target.map(|target| (target.clone(), Narrowing::Null)));
                    all.failed_non_null = true;
                }
                Expr::WhenIn { .. } => {}
                // The subject is `null`, so the entry tests the value.
                _ if null_tested.is_some() => {
                    if let Some(contract) = ctx.call_contract_narrowings.get(value) {
                        all.value.matched.extend(contract.on_null.iter().cloned());
                    }
                    if let Some(value_target) =
                        vlie_inference_contract_attribution_kotlin::narrow_places::resolve_fact_target::<
                            Walk,
                        >(ctx, place_read(&ctx.bwsm.body, *value))
                    {
                        if let Some(imp) = ctx.refinements.implications_for(&value_target) {
                            all.value.matched.extend(imp.on_null.iter().cloned());
                        }
                        all.value.matched.push((value_target, Narrowing::Null));
                    }
                    all.value.failed = non_null_facts::<Walk>(ctx, *value);
                }
                _ => {
                    let non_null = equality_non_null_subject(ctx, &subject, value);
                    all.matched_non_null = non_null == Some(subject);
                    if non_null == Some(*value) {
                        all.value
                            .matched
                            .extend(non_null_facts::<Walk>(ctx, *value));
                    }
                    let (of_subject, of_value) = crate::equality::equal_type_facts::<Walk>(
                        ctx,
                        subject,
                        *value,
                        crate::equality::Equality::Structural,
                    );
                    facts.matched.extend(of_subject);
                    all.value.matched.extend(of_value);
                    let case = vlie_inference_context::when_case::case_in_progress(ctx, *value);
                    facts.failed.extend(
                        target
                            .zip(case)
                            .map(|(t, case)| (t.clone(), Narrowing::NotEqualTo(case))),
                    );
                }
            }
        }
        Pat::TypeTest {
            type_ref, negated, ..
        } => {
            let recorded = ctx
                .in_progress
                .type_ref_resolutions
                .get(&vlie_hir_queries::TypeRefSource::Pattern { pat });
            let written = recorded.copied().unwrap_or_else(|| {
                vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                    ctx,
                    type_ref,
                    ctx.pat_position(pat),
                )
            });
            let tested = vlie_inference_type_lookup::bare_type::complete(
                ctx,
                &ctx.expr_ty(subject),
                written,
            );
            let non_null = excludes_null(ctx.db, ctx.view, tested);
            if *negated {
                all.failed_non_null = non_null;
            } else {
                all.matched_non_null = non_null;
            }
            if let Some(target) = target {
                let is = (target.clone(), Narrowing::IsType(tested));
                let is_not = (target.clone(), Narrowing::IsNotType(tested));
                let (matched, failed) = if *negated { (is_not, is) } else { (is, is_not) };
                facts.matched.push(matched);
                facts.failed.push(failed);
            }
        }
        _ => {}
    }
    all
}
