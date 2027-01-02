// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unimplemented abstract method check (`J13008`).

use rowan::TextRange;
use smol_str::{SmolStr, format_smolstr};
use vlie_analysis_semantic_context::semantic::common::{declared_class, last_ident};
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, anonymous_classes,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use super::conflicts::conflicting_parameterizations;

/// J13008 — a class that isn't abstract and leaves an abstract method
/// unimplemented (JLS 8.1.1.1), as javac's `Check.checkAllDefined` reports
/// the first one `Types.firstUnimplementedAbstract` finds: a named or local
/// class at its header, an anonymous class at its body's `{`, and an enum
/// constant's class body at the constant's name. An enum is checked only
/// when no constant has a class body, because javac marks one that has
/// such a constant abstract when it leaves a method unimplemented
/// (`ClassSymbol.markAbstractIfNeeded`). Silent when a supertype doesn't
/// resolve.
pub struct AbstractMethodNotImplementedCheck;

impl SemanticCheck for AbstractMethodNotImplementedCheck {
    fn name(&self) -> &'static str {
        "AbstractMethodNotImplementedCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AbstractMethodNotImplemented]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AbstractMethodNotImplementedVisitor)
    }
}

struct AbstractMethodNotImplementedVisitor;

impl SemanticVisitor for AbstractMethodNotImplementedVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(cname) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| last_ident(&n))
        else {
            return;
        };
        // A class whose name an import or another declaration also gives
        // resolves to that one; only the declaration's own type is checked.
        let Some(tid) = declared_class(cx, node).filter(|t| match t.origin(cx.db()) {
            vlie_salsa::DeclOrigin::Source(file) => cx.declares(file),
            vlie_salsa::DeclOrigin::Local { .. } => true,
            _ => false,
        }) else {
            return;
        };
        let declared_abstract = node
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|mods| {
                mods.children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::ABSTRACT_KW)
            });
        if declared_abstract || node.kind() == SyntaxKind::ENUM_DECL && has_constant_body(node) {
            return;
        }
        report_unimplemented(cx, tid, Some(node), cname, declaration_header(node), out);
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for anonymous in anonymous_classes(cx) {
            let name = format_smolstr!("<anonymous {}>", anonymous.base_name);
            report_unimplemented(
                cx,
                anonymous.class,
                Some(&anonymous.declaration),
                name,
                anonymous.at,
                out,
            );
        }
    }
}

/// Reports J13008 at `at` for `class`, named `name` in the message, when it
/// leaves an abstract method unimplemented. A class inheriting two
/// parameterizations of one interface is J13002, and javac checks its
/// members no further.
fn report_unimplemented<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    declaration: Option<&SyntaxNode>,
    name: SmolStr,
    at: TextRange,
    out: &mut Vec<Diagnostic>,
) {
    if conflicting_parameterizations(cx, class, declaration).is_some() {
        return;
    }
    let Some(undef) = vlie_inference_bodies::first_unimplemented_abstract(
        cx.db(),
        cx.file().file_id(cx.db()),
        class,
    ) else {
        return;
    };
    let owner = undef
        .owner
        .fqn(cx.db())
        .class_path
        .last()
        .cloned()
        .unwrap_or_default();
    out.push(Diagnostic::with_args(
        DiagnosticKind::AbstractMethodNotImplemented,
        at,
        [name, SmolStr::new(undef.name.as_str()), owner],
    ));
}

/// Whether an enum declaration has a constant with a class body, which
/// makes the enum not implicitly final (JLS 8.9).
fn has_constant_body(node: &SyntaxNode) -> bool {
    node.descendants()
        .filter(|d| d.kind() == SyntaxKind::ENUM_CONSTANT)
        .filter(|c| c.ancestors().nth(2).as_ref() == Some(node))
        .any(|c| c.children().any(|b| b.kind() == SyntaxKind::CLASS_BODY))
}
