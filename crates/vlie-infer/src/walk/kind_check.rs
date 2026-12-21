// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `UnexpectedType` (J08006): a bare type or package name used where a *value*
//! is required (javac `compiler.err.type.found.req`).
//!
//! Runs as a post-pass over the typed body. A `Path` that resolved to a **type**
//! (`ResolvedName::Type`) is legitimate only as the receiver of a static access
//! — `System.out`, `Math.max(..)`, `Type::ref`. Anywhere else a type name stands
//! in a value position (`int x = SomeClass;`, `return SomeClass;`,
//! `arr[SomeClass]`) it is a wrong-kind reference. Java-only; the check depends on
//! bare type names resolving to `ResolvedName::Type` in value position, which
//! `infer_path` does (`resolve_name_as_type_id`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;

use crate::context::InferenceContext;

pub(crate) fn check_unexpected_type(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }

    // Exprs that sit in a *static-access receiver* position, where a type name is
    // legitimate. A type in any other value position is the misuse.
    let mut receiver_ok: FxHashSet<ExprId> = FxHashSet::default();
    for (_, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::FieldAccess { receiver, .. } => {
                receiver_ok.insert(*receiver);
            }
            Expr::Call {
                receiver: Some(r), ..
            }
            | Expr::MethodRef {
                receiver: Some(r), ..
            } => {
                receiver_ok.insert(*r);
            }
            _ => {}
        }
    }

    // A case label's constant that names a type: javac reports that a
    // pattern is expected there, as `case String s`, rather than a value.
    let case_constants: FxHashSet<ExprId> = ctx
        .bwsm
        .body
        .pats
        .iter()
        .filter_map(|(_, pat)| match pat {
            vlie_hir::Pat::Literal(expr) => Some(*expr),
            _ => None,
        })
        .collect();

    let mut diags: Vec<Diagnostic> = Vec::new();
    for (id, resolved) in ctx.in_progress.path_resolutions.iter() {
        let ResolvedName::Type(tid) = resolved else {
            continue;
        };
        if receiver_ok.contains(&id) {
            continue;
        }
        // Only a genuine source-written `Path` node (a bare name) qualifies; a
        // synthesized path has no CST pointer and no meaningful span.
        if !matches!(ctx.bwsm.body.exprs[id], Expr::Path(_)) {
            continue;
        }
        if ctx
            .bwsm
            .source_map
            .expr_map_back
            .get(id)
            .and_then(|o| o.as_ref())
            .is_none()
        {
            continue;
        }
        let name = tid
            .fqn(ctx.db)
            .class_path
            .last()
            .map(|s| SmolStr::new(s.as_str()))
            .unwrap_or_default();
        if case_constants.contains(&id) {
            diags.push(Diagnostic::new(
                DiagnosticKind::JPatternExpected,
                ctx.expr_diagnostic_range(id),
            ));
            continue;
        }
        diags.push(Diagnostic::with_args(
            DiagnosticKind::UnexpectedType,
            ctx.expr_diagnostic_range(id),
            [name],
        ));
    }
    ctx.in_progress.diagnostics.extend(diags);
}
