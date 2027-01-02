// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J30001 `ForRemovalApiUse` and J30002 `DeprecatedApiUse` for the
//! superclass constructor an anonymous class's implicit constructor calls
//! (JLS 15.9.5.1), which its creation's overload resolution selects. javac
//! reports the use at the class body's `{` beside the creation's own at
//! `new`, and exempts a constructor of the outermost class the creation is
//! in.

use smol_str::format_smolstr;
use vlie_binary_declarations::Deprecation;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::DeclOrigin;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_annotations_java::deprecation::{ident, is_type_declaration, qualified_name};
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::anonymous_classes;

/// See the module documentation.
pub(super) struct AnonymousConstructorDeprecationCheck;

impl HirFileCheck for AnonymousConstructorDeprecationCheck {
    fn name(&self) -> &'static str {
        "AnonymousConstructorDeprecationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ForRemovalApiUse,
            DiagnosticKind::DeprecatedApiUse,
        ]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let removal = cx.check_enabled(DiagnosticKind::ForRemovalApiUse);
        let ordinary = cx.check_enabled(DiagnosticKind::DeprecatedApiUse);
        if !removal && !ordinary {
            return;
        }
        let root = cx.cst_root();
        for anonymous in anonymous_classes(cx) {
            let Some(creation) = anonymous.creation else {
                continue;
            };
            let inference = vlie_inference_bodies::inference(db, anonymous.declaring);
            let Some(vlie_hir_queries::DefKind::Constructor(constructor)) = inference
                .constructor_resolution(creation)
                .map(|def| def.kind)
            else {
                continue;
            };
            let owner = constructor.owner;
            if !matches!(
                owner.origin(db),
                DeclOrigin::Source(_) | DeclOrigin::Bytecode
            ) {
                continue;
            }
            let kind = match cx
                .type_decl(owner)
                .member_deprecation(db, constructor.index)
            {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            let outermost = |tid: vlie_salsa::TypeId<'_>| tid.fqn(db).class_path.first().cloned();
            let same_outermost = matches!(owner.origin(db), DeclOrigin::Source(f) if cx.declares(f))
                && root
                    .covering_element(anonymous.at)
                    .ancestors()
                    .filter(|a| is_type_declaration(a.kind()))
                    .last()
                    .and_then(|top| top.children().find(|c| c.kind() == SyntaxKind::NAME))
                    .and_then(|n| ident(&n))
                    .is_some_and(|top| Some(top) == outermost(owner));
            if same_outermost {
                continue;
            }
            let class = qualified_name(cx, owner);
            out.push(Diagnostic::with_args(
                kind,
                anonymous.at,
                [format_smolstr!("{class}()"), class],
            ));
        }
    }
}
