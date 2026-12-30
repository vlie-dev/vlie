// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an entry of a Kotlin `when` tells about the values its conditions
//! test (SPC-0560): the entry's body runs where one of them held, and each
//! later entry where all of them failed.

use vlie_hir::{Expr, ExprId, LiteralKind, Pat, PatId};

use crate::context::InferenceContext;
use crate::refinements::{
    NarrowTarget, Narrowing, NarrowingVec, common_facts, equality_non_null_subject, excludes_null,
    non_null_facts, place_read,
};

/// The facts of one entry's conditions.
#[derive(Default)]
pub(super) struct EntryFacts<'db> {
    /// Those that hold where a condition did.
    pub(super) matched: NarrowingVec<'db>,
    /// Those that hold where every condition failed.
    pub(super) failed: NarrowingVec<'db>,
    /// Whether the subject isn't null where a condition held.
    matched_non_null: bool,
    /// Whether the subject isn't null where every condition failed.
    failed_non_null: bool,
}

/// The facts of the conditions `pat` of a `when` with the subject `subject`.
pub(super) fn of_entry<'db>(
    ctx: &mut InferenceContext<'db>,
    subject: ExprId<'db>,
    pat: PatId<'db>,
) -> EntryFacts<'db> {
    let without_subject = super::flow::is_synthetic(ctx, subject)
        && matches!(&ctx.bwsm.body.exprs[subject], Expr::Literal(l) if matches!(l.kind, LiteralKind::Bool(true)));
    if !without_subject && !ctx.in_progress.unstable_smartcasts.is_empty() {
        let mut operands = Vec::new();
        vlie_hir::each_pat_expr(&ctx.bwsm.body, pat, |expr| operands.push(expr));
        for operand in operands {
            super::flow::settle_unstable_comparison_operand(ctx, operand);
        }
    }
    let target = if without_subject {
        None
    } else {
        super::resolve_narrow_target(ctx, place_read(&ctx.bwsm.body, subject))
    };
    let mut facts = of_condition(ctx, subject, without_subject, target.as_ref(), pat);
    if facts.matched_non_null {
        facts.matched.extend(non_null_facts(ctx, subject));
    }
    if facts.failed_non_null {
        facts.failed.extend(non_null_facts(ctx, subject));
    }
    facts
}

fn of_condition<'db>(
    ctx: &InferenceContext<'db>,
    subject: ExprId<'db>,
    without_subject: bool,
    target: Option<&NarrowTarget<'db>>,
    pat: PatId<'db>,
) -> EntryFacts<'db> {
    let mut facts = EntryFacts::default();
    match &ctx.bwsm.body.pats[pat] {
        Pat::Or(conditions) => {
            let mut conditions = conditions
                .iter()
                .map(|c| of_condition(ctx, subject, without_subject, target, *c));
            facts = conditions.next().unwrap_or_default();
            for next in conditions {
                // Each condition can prove in a way of its own that the
                // subject is no `null`.
                facts.matched_non_null &= next.matched_non_null;
                facts.failed_non_null |= next.failed_non_null;
                facts.matched = common_facts(ctx, &facts.matched, &next.matched);
                facts.failed.extend(next.failed);
            }
        }
        Pat::Literal(condition) if without_subject => {
            (facts.matched, facts.failed) = super::flow::narrowings_of(ctx, *condition);
        }
        Pat::Literal(value) => {
            if let Some(contract) = ctx.call_contract_narrowings.get(&subject) {
                match &ctx.bwsm.body.exprs[*value] {
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Null) => {
                        facts.matched.extend(contract.on_null.iter().cloned());
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(true)) => {
                        facts.matched.extend(contract.on_true.iter().cloned());
                        if crate::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(contract.on_false.iter().cloned());
                        }
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(false)) => {
                        facts.matched.extend(contract.on_false.iter().cloned());
                        if crate::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(contract.on_true.iter().cloned());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(NarrowTarget::Local(binding)) = target
                && let Some(imp) = ctx.refinements.implications(*binding)
            {
                match &ctx.bwsm.body.exprs[*value] {
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Null) => {
                        facts.matched.extend(imp.on_null.iter().cloned());
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(true)) => {
                        facts.matched.extend(imp.on_true.iter().cloned());
                        if crate::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(imp.on_false.iter().cloned());
                        }
                    }
                    Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Bool(false)) => {
                        facts.matched.extend(imp.on_false.iter().cloned());
                        if crate::refinements::is_non_null_bool(ctx, subject) {
                            facts.failed.extend(imp.on_true.iter().cloned());
                        }
                    }
                    _ => {}
                }
            }
            match &ctx.bwsm.body.exprs[*value] {
                Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Null) => {
                    facts
                        .matched
                        .extend(target.map(|target| (target.clone(), Narrowing::Null)));
                    facts.failed_non_null = true;
                }
                Expr::WhenIn { .. } => {}
                _ => {
                    facts.matched_non_null =
                        equality_non_null_subject(ctx, &subject, value) == Some(subject);
                    let case = crate::when_case::case_in_progress(ctx, *value);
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
                .get(&vlie_hir::TypeRefSource::Pattern { pat });
            let written = recorded.copied().unwrap_or_else(|| {
                super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, ctx.pat_position(pat))
            });
            let tested = super::bare_type::complete(ctx, &ctx.expr_ty(subject), written);
            let non_null = excludes_null(ctx.db, ctx.view, tested);
            if *negated {
                facts.failed_non_null = non_null;
            } else {
                facts.matched_non_null = non_null;
            }
            if let Some(target) = target {
                let is = (target.clone(), Narrowing::IsType(tested));
                let is_not = (target.clone(), Narrowing::IsNotType(tested));
                let (matched, failed) = if *negated { (is_not, is) } else { (is, is_not) };
                facts.matched.push(matched);
                facts.failed.push(failed);
                if let NarrowTarget::Local(binding) = target
                    && let Some(alias) = ctx
                        .refinements
                        .implications(*binding)
                        .and_then(|imp| imp.alias_of.clone())
                {
                    let is = (alias.clone(), Narrowing::IsType(tested));
                    let is_not = (alias, Narrowing::IsNotType(tested));
                    let (matched, failed) = if *negated { (is_not, is) } else { (is, is_not) };
                    facts.matched.push(matched);
                    facts.failed.push(failed);
                }
            }
        }
        _ => {}
    }
    facts
}
