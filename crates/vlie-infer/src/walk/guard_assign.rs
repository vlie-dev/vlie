// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `GuardAssignsOuterVariable` (J21008): a Java `case` guard may assign only
//! a variable it declares itself, a pattern variable of its own
//! `instanceof` or a local of a lambda inside it (JLS 14.11.1). javac
//! checks it as it attributes the guard, so a field counts as much as a
//! local declared outside.
//!
//! A compound assignment, `++` or `--` also reads the variable, and javac
//! reports that read as `NonEffectivelyFinalCapture` (J21007) first, so this
//! check takes only the simple assignment `=`.

use rowan::TextRange;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;

use crate::context::InferenceContext;

pub(crate) fn check_guard_assignments(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let range_of = |ctx: &InferenceContext<'_>, e: ExprId<'_>| -> Option<TextRange> {
        ctx.bwsm
            .source_map
            .expr_map_back
            .get(e)?
            .as_ref()
            .map(|p| p.range)
    };
    let guards: Vec<TextRange> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Match { arms, .. } => {
                Some(arms.iter().filter_map(|a| a.guard).collect::<Vec<_>>())
            }
            _ => None,
        })
        .flatten()
        .filter_map(|g| range_of(ctx, g))
        .collect();
    if guards.is_empty() {
        return;
    }
    let mut found = Vec::new();
    for (_, e) in ctx.bwsm.body.exprs.iter() {
        let Expr::Assign { target, .. } = e else {
            continue;
        };
        let Some(at) = range_of(ctx, *target) else {
            continue;
        };
        let Some(guard) = guards.iter().find(|g| g.contains_range(at)) else {
            continue;
        };
        let declared_in_guard = |b: vlie_hir::BindingId<'_>| {
            ctx.bwsm
                .source_map
                .binding_map_back
                .get(b)
                .and_then(|p| p.as_ref())
                .is_some_and(|p| guard.contains_range(p.range))
        };
        let name = match &ctx.bwsm.body.exprs[*target] {
            Expr::LocalRef(b) if !declared_in_guard(*b) => ctx.bwsm.body.bindings[*b].name.clone(),
            Expr::Path(path) => match ctx.in_progress.path_resolutions.get(*target) {
                Some(ResolvedName::Local(b)) if declared_in_guard(*b) => continue,
                Some(
                    ResolvedName::Local(_)
                    | ResolvedName::Captured { .. }
                    | ResolvedName::Member { .. },
                ) => match path.segments.last() {
                    Some(name) => name.clone(),
                    None => continue,
                },
                _ => continue,
            },
            Expr::FieldAccess { name, .. }
                if matches!(
                    ctx.in_progress.field_resolutions.get(*target),
                    Some(Some(_))
                ) =>
            {
                name.clone()
            }
            _ => continue,
        };
        found.push(Diagnostic::with_args(
            DiagnosticKind::GuardAssignsOuterVariable,
            ctx.expr_diagnostic_range(*target),
            [name],
        ));
    }
    ctx.in_progress.diagnostics.extend(found);
}
