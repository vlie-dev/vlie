// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J09015 `PossibleHeapPollutionVarargs` for the constructor an anonymous
//! class declares implicitly. Its parameters are those of the superclass
//! constructor its creation selects, read as members of the class (JLS
//! 15.9.5.1), so a varargs parameter whose element type isn't reifiable
//! there is one javac's `Check.checkVarargsMethodDecl` warns about, at the
//! class body's `{` or at an enum constant's name. The constructor carries
//! no annotation, so a `@SafeVarargs` on the superclass constructor doesn't
//! reach it. A declared method or constructor is the CST validator's.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::DefKind;

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::anonymous_classes;

/// See the module documentation.
pub(super) struct AnonymousConstructorVarargsCheck;

impl HirFileCheck for AnonymousConstructorVarargsCheck {
    fn name(&self) -> &'static str {
        "AnonymousConstructorVarargsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PossibleHeapPollutionVarargs]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::PossibleHeapPollutionVarargs;
        let db = cx.db();
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_runtime::counters::record_check(kind);
        let fim = cx.import_map();
        for anonymous in anonymous_classes(cx) {
            let Some(creation) = anonymous.creation else {
                continue;
            };
            let inference = vlie_inference_bodies::inference(db, anonymous.declaring);
            let Some(DefKind::Constructor(constructor)) = inference
                .constructor_resolution(creation)
                .map(|def| def.kind)
            else {
                continue;
            };
            let Some(params) = vlie_inference_bodies::member_parameters(
                db,
                &fim,
                anonymous.class,
                constructor.owner,
                constructor.index,
            ) else {
                continue;
            };
            let element = params.types.last().and_then(|last| match last.kind(db) {
                vlie_type_model::TypeKind::Array(element) => Some(*element),
                _ => None,
            });
            if params.varargs
                && let Some(element) = element
                && !element.is_reifiable(db)
            {
                out.push(Diagnostic::new(kind, anonymous.at));
            }
        }
    }
}
