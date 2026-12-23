// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an entry of a Kotlin `when` tells about the values its conditions
//! test (SPC-0560): the entry's body runs where one of them held, and each
//! later entry where all of them failed.

use vlie_hir::{Expr, ExprId, LiteralKind, Pat, PatId};
use vlie_types::{InferTy, Nullability};

use crate::context::InferenceContext;
use crate::refinements::{NarrowTarget, Narrowing};

type Facts<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

/// The facts of one entry's conditions.
#[derive(Default)]
pub(super) struct EntryFacts<'db> {
    /// Those that hold where a condition did.
    pub(super) matched: Facts<'db>,
    /// Those that hold where every condition failed.
    pub(super) failed: Facts<'db>,
}

/// The facts of the conditions `pat` of a `when` with the subject `subject`.
pub(super) fn of_entry<'db>(
    ctx: &InferenceContext<'db>,
    subject: ExprId<'db>,
    pat: PatId<'db>,
) -> EntryFacts<'db> {
    let without_subject = super::flow::is_synthetic(ctx, subject)
        && matches!(&ctx.bwsm.body.exprs[subject], Expr::Literal(l) if matches!(l.kind, LiteralKind::Bool(true)));
    let target = if without_subject {
        None
    } else {
        super::resolve_narrow_target(ctx, subject)
    };
    of_condition(ctx, subject, without_subject, target.as_ref(), pat)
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
            // Each condition can prove in a way of its own that the subject
            // is no `null`.
            let mut non_null = proves_non_null(ctx, &facts.matched, target);
            for next in conditions {
                non_null &= proves_non_null(ctx, &next.matched, target);
                facts.matched.retain(|fact| next.matched.contains(fact));
                facts.failed.extend(next.failed);
            }
            if non_null && let Some(target) = target {
                facts.matched.push((target.clone(), Narrowing::NotNull));
            }
        }
        Pat::Literal(condition) if without_subject => {
            (facts.matched, facts.failed) = super::flow::narrowings_of(ctx, *condition);
        }
        Pat::Literal(value) => {
            let Some(target) = target else {
                return facts;
            };
            let not_null = (target.clone(), Narrowing::NotNull);
            match &ctx.bwsm.body.exprs[*value] {
                Expr::Literal(literal) if matches!(literal.kind, LiteralKind::Null) => {
                    facts.matched.push((target.clone(), Narrowing::Null));
                    facts.failed.push(not_null);
                }
                Expr::Literal(_) => facts.matched.push(not_null),
                Expr::WhenIn { .. } => {}
                // A value that equals one of a non-null type is no `null`.
                _ if is_non_null(ctx, &ctx.expr_ty(*value)) => facts.matched.push(not_null),
                _ => {}
            }
        }
        Pat::TypeTest {
            type_ref, negated, ..
        } => {
            let Some(target) = target else {
                return facts;
            };
            let written = super::resolve::resolve_type_ref_in_body_scope(
                ctx,
                type_ref,
                ctx.pat_position(pat),
            );
            let tested = super::bare_type::complete(ctx, &ctx.expr_ty(subject), written);
            let is = (target.clone(), Narrowing::IsType(tested));
            let is_not = (target.clone(), Narrowing::IsNotType(tested));
            let (matched, failed) = if *negated { (is_not, is) } else { (is, is_not) };
            facts.matched.push(matched);
            facts.failed.push(failed);
        }
        _ => {}
    }
    facts
}

/// Whether `ty` is known and has no `null`.
fn is_non_null<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(ty)
        if !ty.has_error(ctx.db) && ty.nullability(ctx.db) == Nullability::NotNull)
}

/// Whether one of `facts` says that `target` isn't `null`.
fn proves_non_null<'db>(
    ctx: &InferenceContext<'db>,
    facts: &Facts<'db>,
    target: Option<&NarrowTarget<'db>>,
) -> bool {
    facts.iter().any(|(about, fact)| {
        Some(about) == target
            && match fact {
                Narrowing::NotNull => true,
                Narrowing::IsType(ty) => ty.nullability(ctx.db) == Nullability::NotNull,
                Narrowing::IsNotType(_) | Narrowing::Null => false,
            }
    })
}
