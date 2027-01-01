// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J15028 `NonConstantAnnotationValue` for an annotation element value that
//! reads a local variable or parameter (JLS 9.7.1). Whether the value
//! converts to the element's type depends on the local's type, which
//! inference gives a `var`, a pattern binding, a lambda parameter and a
//! parameter of an inner class's method as it gives a declared one, so the
//! HIR tier reports it. The semantic tier reports a value that reads no
//! local.

use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_annotations_java::annotation_values::{ValueKind, check_annotation};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// See the module documentation.
pub struct LocalAnnotationValueCheck;

impl HirFileCheck for LocalAnnotationValueCheck {
    fn name(&self) -> &'static str {
        "LocalAnnotationValueCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NonConstantAnnotationValue]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let local_kind = |func, binding| {
            let ty = *vlie_inference_bodies::inference(db, func)
                .binding_types
                .get(binding)?;
            Some(match ty.kind(db) {
                vlie_type_model::TypeKind::Primitive(p) => {
                    use vlie_type_model::PrimitiveType as P;
                    match p {
                        P::Boolean => ValueKind::Boolean,
                        P::Char => ValueKind::Char,
                        P::Float | P::Double => ValueKind::Floating,
                        P::Byte | P::Short | P::Int | P::Long => ValueKind::Integral,
                    }
                }
                vlie_type_model::TypeKind::Applied { base, args, .. } if args.is_empty() => {
                    if base.is(db, WellKnownType::JavaLangString) {
                        ValueKind::Str
                    } else {
                        ValueKind::Other
                    }
                }
                _ => ValueKind::Other,
            })
        };
        let mut found = Vec::new();
        for annotation in cx
            .cst_root()
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::ANNOTATION)
        {
            check_annotation(cx, &annotation, Some(&local_kind), &mut found);
        }
        out.extend(
            found
                .into_iter()
                .filter(|d| d.kind == DiagnosticKind::NonConstantAnnotationValue),
        );
    }
}
