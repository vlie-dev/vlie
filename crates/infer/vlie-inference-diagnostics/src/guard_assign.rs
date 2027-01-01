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
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;

/// Check guard assignments.
pub fn check_guard_assignments(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let range_of = |ctx: &InferenceContext<'_>, e: ExprId<'_>| -> Option<TextRange> {
        ctx.bwsm
            .source_map
            .expr_source(e)?
            .as_ref()
            .map(|p| p.range_in_body())
    };
    let mut guards: Vec<TextRange> = ctx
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
    let mut assigns: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some((range_of(ctx, *target)?, *target)),
            _ => None,
        })
        .collect();
    if assigns.is_empty() {
        return;
    }
    // Sort guards outer-before-inner and sweep alongside sorted assignments so
    // the top of `active` matching `contains_range` is always the innermost
    // guard (smallest `len()`).
    guards.sort_unstable_by_key(|g| (g.start(), std::cmp::Reverse(g.end())));
    assigns.sort_unstable_by_key(|(at, _)| (at.start(), at.end()));
    let mut active: Vec<TextRange> = Vec::new();
    let mut gi = 0usize;
    let mut found = Vec::new();
    for (at, target) in assigns {
        while active.last().is_some_and(|g| g.end() <= at.start()) {
            active.pop();
        }
        while gi < guards.len() && guards[gi].start() <= at.start() {
            let g = guards[gi];
            gi += 1;
            if g.end() <= at.start() {
                continue;
            }
            while active.last().is_some_and(|top| top.end() <= g.start()) {
                active.pop();
            }
            active.push(g);
        }
        let Some(&guard) = active.iter().rev().find(|g| g.contains_range(at)) else {
            continue;
        };
        let declared_in_guard = |b: vlie_hir_queries::BindingId<'_>| {
            ctx.bwsm
                .source_map
                .binding_source(b)
                .and_then(|p| p.as_ref())
                .is_some_and(|p| p.is_within_range_in_body(guard))
        };
        let name = match &ctx.bwsm.body.exprs[target] {
            Expr::LocalRef(b) if !declared_in_guard(*b) => ctx.bwsm.body.bindings[*b].name.clone(),
            Expr::Path(path) => match ctx.in_progress.path_resolutions.get(target) {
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
                if matches!(ctx.in_progress.field_resolutions.get(target), Some(Some(_))) =>
            {
                name.clone()
            }
            _ => continue,
        };
        found.push(Diagnostic::with_args(
            DiagnosticKind::GuardAssignsOuterVariable,
            ctx.expr_diagnostic_range(target),
            [name],
        ));
    }
    ctx.in_progress.diagnostics.extend(found);
}
