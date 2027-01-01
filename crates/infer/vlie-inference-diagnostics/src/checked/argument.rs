// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The checked exceptions of an expression that is a body of its own.

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_type_model::Type;

use super::{Anchors, Walker, applied};
use vlie_inference_context::context::InferenceContext;

/// The checked exceptions that evaluating the body of `ctx`, an expression,
/// can throw, or `None` where some call in it doesn't say. Whoever evaluates
/// it handles them, so only what a lambda or method reference in it throws
/// against its function type is reported.
pub fn argument_exceptions<'db>(ctx: &mut InferenceContext<'db>) -> Option<Vec<Type<'db>>> {
    let root = ctx.bwsm.body.body_expr?;
    let Some(anchors) = Anchors::resolve(ctx) else {
        // Without `Throwable` no declaration can be read, and an expression
        // that calls nothing throws nothing.
        let calls = ctx.bwsm.body.exprs.iter().any(|(_, expr)| {
            matches!(
                expr,
                Expr::Call { .. } | Expr::New { .. } | Expr::NewAnonymous { .. }
            )
        });
        return (!calls).then(Vec::new);
    };
    let handled = vec![anchors.throwable];
    let mut walker = Walker::new(
        ctx,
        anchors,
        handled,
        false,
        ctx.check_enabled(DiagnosticKind::UnreachableCatch),
        ctx.check_enabled(DiagnosticKind::TryResourceCloseMayBeInterrupted),
    );
    walker.walk(root);
    let (thrown, known) = walker.collect_thrown(root);
    let diagnostics = walker.diags;
    ctx.in_progress.diagnostics.extend(diagnostics);
    known.then(|| {
        let mut types: Vec<Type<'db>> = Vec::with_capacity(thrown.len());
        for thrown in thrown {
            let ty = applied(ctx.db, thrown);
            if !types.contains(&ty) {
                types.push(ty);
            }
        }
        types
    })
}
