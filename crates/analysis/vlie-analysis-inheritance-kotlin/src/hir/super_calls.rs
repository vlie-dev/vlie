// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K13012: super calls to default-bearing declarations that omit an argument.

use rustc_hash::FxHashSet;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::Expr;

/// The selected super call's argument mapping leaves one or more parameters
/// unfilled although the called declaration has defaults. An abstract super
/// member also reports K07005; a missing required argument also reports its
/// own call-application diagnostic.
pub struct KotlinSuperDefaultCallCheck;

impl HirFileCheck for KotlinSuperDefaultCallCheck {
    fn name(&self) -> &'static str {
        "KotlinSuperDefaultCallCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSuperCallWithDefaultParameters]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let mut reported = FxHashSet::default();
        for func in vlie_analysis_symbols::navigation::file_bodies(db, cx.file()) {
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            let inferred = std::cell::OnceCell::new();
            for (expr, node) in body.body.exprs.iter() {
                let Expr::Call {
                    receiver: Some(receiver),
                    method_name,
                    ..
                } = node
                else {
                    continue;
                };
                if !matches!(body.body.exprs[*receiver], Expr::Super { .. }) {
                    continue;
                }
                let Some(range) = body.source_map.member_name_at(&expr, base) else {
                    continue;
                };
                let types = inferred.get_or_init(|| vlie_inference_bodies::inference(db, func));
                if types.super_call_omits_arguments(expr) && reported.insert(range) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSuperCallWithDefaultParameters,
                        range,
                        [method_name.clone()],
                    ));
                }
            }
        }
    }
}
