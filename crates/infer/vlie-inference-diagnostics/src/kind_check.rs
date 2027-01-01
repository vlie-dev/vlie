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

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;

/// Whether the Java name `id`, already resolved, names a type where a value
/// is required, which [`check_unexpected_type`] reports. It has no value, so
/// its type is erroneous, as javac's is.
pub fn is_type_as_value<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> bool {
    ctx.fim().language == Language::Java
        && matches!(
            ctx.in_progress.path_resolutions.get(id),
            Some(ResolvedName::Type(_))
        )
        && !ctx.is_receiver(id)
}

/// Check unexpected type.
pub fn check_unexpected_type(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }

    let mut diags: Vec<Diagnostic> = Vec::new();
    for (id, resolved) in ctx.in_progress.path_resolutions.iter() {
        let ResolvedName::Type(tid) = resolved else {
            continue;
        };
        if ctx.is_receiver(id) {
            continue;
        }
        // Only a genuine source-written `Path` node (a bare name) qualifies; a
        // synthesized path has no CST pointer and no meaningful span.
        let Expr::Path(path) = &ctx.bwsm.body.exprs[id] else {
            continue;
        };
        if ctx
            .bwsm
            .source_map
            .expr_source(id)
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
            .unwrap_or_else(|| SmolStr::from(path.segments.join(".")));
        // A case label's constant that names a type: javac reports that a
        // pattern is expected there, as `case String s`, rather than a value.
        if ctx.is_case_constant(id) {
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
