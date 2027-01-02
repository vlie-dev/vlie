// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K06001 `KUnresolvedTypeRef` (SPC-1570, REQ-5851) for the bare type name of
//! an `is` check or `is` condition where context-sensitive resolution is
//! enabled: a classifier nested in the tested value's type may have the name.
//!
//! The rule reads the type inference recorded for the check, which is why it
//! runs in this tier. Every other type position belongs to the semantic check
//! [`KotlinUnresolvedTypeRefCheck`](vlie_analysis_declarations_kotlin::semantic::resolution::KotlinUnresolvedTypeRefCheck).

use std::cell::OnceCell;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, Pat, TypeRefSource};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_declarations_kotlin::semantic::resolution::{
    context_sensitive_names_enabled, in_scope_type_param_names, tested_bare_name, unresolved_head,
};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// The check that reports K06001 on each tested bare name that neither
/// ordinary nor context-sensitive resolution finds.
pub struct UnresolvedTestedType;

impl HirFileCheck for UnresolvedTestedType {
    fn name(&self) -> &'static str {
        "KotlinUnresolvedTestedType"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KUnresolvedTypeRef]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        if !context_sensitive_names_enabled(cx) {
            return;
        }
        let resolved = OnceCell::new();
        for node in cx.cst_root().descendants() {
            if node.kind() != SyntaxKind::KT_USER_TYPE {
                continue;
            }
            let Some(test) = tested_bare_name(&node) else {
                continue;
            };
            let Some(diagnostic) = unresolved_head(cx, &node, &in_scope_type_param_names(&test))
            else {
                continue;
            };
            if !resolved
                .get_or_init(|| resolved_tests(cx))
                .contains(&test.text_range())
            {
                out.push(diagnostic);
            }
        }
    }
}

/// The ranges of the `is` checks and `is` conditions of the file, a script's
/// own statements included, whose type inference resolved.
fn resolved_tests<'db>(cx: &SemanticContext<'db>) -> FxHashSet<TextRange> {
    let db = cx.db();
    let mut resolved = FxHashSet::default();
    for func in crate::navigation::file_bodies(db, cx.file()) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let inference = vlie_inference_bodies::inference(db, func);
        let is_known = |source: TypeRefSource<'db>| {
            inference
                .type_ref_resolution(&source)
                .is_some_and(|ty| !ty.has_error(db))
        };
        for (expr, node) in body.body.exprs.iter() {
            if matches!(node, Expr::TypeCheck { .. }) && is_known(TypeRefSource::TypeCheck { expr })
            {
                resolved.insert(body.source_map.expr_range_at(expr, body_base));
            }
        }
        for (pat, node) in body.body.pats.iter() {
            if matches!(node, Pat::TypeTest { .. }) && is_known(TypeRefSource::Pattern { pat }) {
                resolved.insert(body.source_map.pat_range_at(pat, body_base));
            }
        }
    }
    resolved
}
