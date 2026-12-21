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

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_hir::{DefKind, Expr};
use vlie_parser::SyntaxNode;

use super::inheritance::anonymous_classes;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// See the module documentation.
pub struct AnonymousConstructorVarargsCheck;

impl SemanticCheck for AnonymousConstructorVarargsCheck {
    fn name(&self) -> &'static str {
        "AnonymousConstructorVarargsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PossibleHeapPollutionVarargs]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnonymousConstructorVarargsVisitor)
    }
}

struct AnonymousConstructorVarargsVisitor;

impl SemanticVisitor for AnonymousConstructorVarargsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::PossibleHeapPollutionVarargs;
        let db = cx.db();
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        let fim = cx.import_map();
        for anonymous in anonymous_classes(cx) {
            let body = vlie_hir::function_body(db, anonymous.declaring);
            let Some((creation, _)) = body.body.exprs.iter().find(|(_, e)| {
                matches!(e, Expr::NewAnonymous { anonymous_type_id, .. }
                    if matches!(anonymous_type_id.origin(db),
                        vlie_salsa::DeclOrigin::Anonymous { anon_index, .. }
                            if anon_index == anonymous.index))
            }) else {
                continue;
            };
            let inference = vlie_infer::inference(db, anonymous.declaring);
            let Some(DefKind::Constructor(constructor)) = inference
                .constructor_resolution(creation)
                .map(|def| def.kind)
            else {
                continue;
            };
            let Some(params) = vlie_infer::member_parameters(
                db,
                &fim,
                anonymous.class,
                constructor.owner,
                constructor.index,
            ) else {
                continue;
            };
            let element = params.types.last().and_then(|last| match last.kind(db) {
                vlie_types::TypeKind::Array(element) => Some(*element),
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
