// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive helpers for Java statement lowering.
//!
//! Recursive statement lowering runs on the explicit heap stack in
//! `super::driver`.

use smallvec::SmallVec;

use super::LoweringCtx;
use super::introduced_when;
use crate::lower::ctx::Introduced;
use crate::scopes::{IntroductionRule, PatternIntroduction};
use crate::{BindingId, ExprId};

mod exception;
pub(crate) use exception::*;

/// Records what the statement `id` introduces into the rest of its block
/// under each rule, leaving out a rule with nothing to introduce.
pub(super) fn record_introductions<'db>(
    ctx: &mut LoweringCtx<'db>,
    id: ExprId<'db>,
    introduced: Vec<(SmallVec<[BindingId<'db>; 4]>, IntroductionRule<'db>)>,
) {
    let introduced: Vec<Introduced<'db>> = introduced
        .into_iter()
        .filter(|(bindings, _)| !bindings.is_empty())
        .map(|(bindings, rule)| Introduced {
            bindings,
            introduction: PatternIntroduction {
                rule,
                labeled: SmallVec::new(),
            },
        })
        .collect();
    if !introduced.is_empty() {
        ctx.statement_introductions.insert(id, introduced);
    }
}

/// A loop introduces what its condition introduces when false, when no
/// reachable `break` targets it (JLS 6.3.2.3 to 6.3.2.5).
pub(super) fn record_loop_introductions<'db>(
    ctx: &mut LoweringCtx<'db>,
    id: ExprId<'db>,
    loop_expr: ExprId<'db>,
    condition: Option<ExprId<'db>>,
) {
    if let Some(condition) = condition {
        let when_false = introduced_when(ctx, condition, false);
        record_introductions(
            ctx,
            id,
            vec![(when_false, IntroductionRule::Loop(loop_expr))],
        );
    }
}
