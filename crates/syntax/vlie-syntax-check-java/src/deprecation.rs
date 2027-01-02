// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J15016 — MissingDeprecatedAnnotation

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::modifier_annotations;
use vlie_documentation_comment::deprecated_by_doc_comment;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{AstNode, SyntaxNode};

use super::modifier::declaration_anchor;

/// A declaration whose doc comment carries the `@deprecated` block tag but
/// which has no `@Deprecated` annotation, the warning javac reports in its
/// `dep-ann` category (JLS 9.6.4.6).
pub(super) struct MissingDeprecatedAnnotation;

impl SyntaxCheck for MissingDeprecatedAnnotation {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JMissingDeprecatedAnnotation]
    }

    fn name(&self) -> &'static str {
        "JavaMissingDeprecatedAnnotation"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if !matches!(
            node.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
                | SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::FIELD_DECL
                | SyntaxKind::ENUM_CONSTANT
        ) {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::JMissingDeprecatedAnnotation);
        if !deprecated_by_doc_comment(node) || annotated_deprecated(node) {
            return;
        }
        if node.kind() == SyntaxKind::FIELD_DECL {
            // Each variable a field declaration declares is deprecated on its own.
            for declarator in node
                .children()
                .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            {
                if let Some(name) = declaration_anchor(&declarator) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JMissingDeprecatedAnnotation,
                        name,
                    ));
                }
            }
        } else if let Some(at) = declaration_anchor(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::JMissingDeprecatedAnnotation,
                at,
            ));
        }
    }
}

/// Whether the declaration carries `@Deprecated` or `@java.lang.Deprecated`.
fn annotated_deprecated(decl: &SyntaxNode) -> bool {
    modifier_annotations(decl)
        .map(|a| a.syntax().clone())
        .any(|a| {
            // The name is every token between the `@` and an argument list.
            let name: String = a
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| !t.kind().is_trivia() && t.kind() != SyntaxKind::AT)
                .take_while(|t| t.kind() != SyntaxKind::L_PAREN)
                .map(|t| t.text().to_string())
                .collect();
            name == "Deprecated" || name == "java.lang.Deprecated"
        })
}
