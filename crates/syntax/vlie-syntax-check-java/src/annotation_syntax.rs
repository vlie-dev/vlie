// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J15036 — AnnotationInterfaceExtends
//! J15037 — DefaultValueOutsideAnnotationInterface
//! J15038 — AnnotatedRecordPattern
//!
//! The annotation rules the tree alone decides. An annotation interface
//! has no direct superinterface (JLS 9.6), only an annotation interface
//! element can declare a default value (JLS 9.6.2), and a record pattern
//! declares no variable (JLS 14.30.1), so an annotation ahead of one has
//! nothing to modify and javac's parser rejects it. A record pattern keeps
//! its annotations in its `MODIFIER_LIST`; an element's default value is a
//! `default` keyword among the method's own children, where an interface
//! method's `default` modifier sits in its `MODIFIER_LIST`.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

/// An `extends` clause on an annotation interface, reported at its first
/// type.
pub(super) struct AnnotationInterfaceExtends;

impl SyntaxCheck for AnnotationInterfaceExtends {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnnotationInterfaceExtends]
    }

    fn name(&self) -> &'static str {
        "JAnnotationInterfaceExtends"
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
        if node.kind() != SyntaxKind::ANNOTATION_DECL {
            return;
        }
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::EXTENDS_LIST)
        else {
            return;
        };
        let at = list.children().next().unwrap_or(list);
        let range = at.text_range();
        out.push(if range.is_empty() {
            Diagnostic::at_point(DiagnosticKind::AnnotationInterfaceExtends, range.start())
        } else {
            Diagnostic::new(DiagnosticKind::AnnotationInterfaceExtends, range)
        });
    }
}

/// A default value on a method of a class or of an interface that is no
/// annotation interface, reported at the method's name.
pub(super) struct DefaultValueOutsideAnnotationInterface;

impl SyntaxCheck for DefaultValueOutsideAnnotationInterface {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DefaultValueOutsideAnnotationInterface]
    }

    fn name(&self) -> &'static str {
        "JDefaultValueOutsideAnnotationInterface"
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
        if node.kind() != SyntaxKind::METHOD_DECL
            || !node
                .children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::DEFAULT_KW)
        {
            return;
        }
        let owner = node
            .ancestors()
            .skip(1)
            .find(|a| {
                matches!(
                    a.kind(),
                    SyntaxKind::CLASS_DECL
                        | SyntaxKind::INTERFACE_DECL
                        | SyntaxKind::ENUM_DECL
                        | SyntaxKind::RECORD_DECL
                        | SyntaxKind::ANNOTATION_DECL
                        | SyntaxKind::NEW_EXPR
                )
            })
            .map(|a| a.kind());
        if matches!(owner, None | Some(SyntaxKind::ANNOTATION_DECL)) {
            return;
        }
        let at = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .map_or_else(|| node.text_range(), |n| n.text_range());
        out.push(Diagnostic::new(
            DiagnosticKind::DefaultValueOutsideAnnotationInterface,
            at,
        ));
    }
}

/// An annotation on a record pattern, reported at each annotation.
pub(super) struct AnnotatedRecordPattern;

impl SyntaxCheck for AnnotatedRecordPattern {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnnotatedRecordPattern]
    }

    fn name(&self) -> &'static str {
        "JAnnotatedRecordPattern"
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
        if node.kind() != SyntaxKind::RECORD_PATTERN {
            return;
        }
        for annotation in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|m| m.children())
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::AnnotatedRecordPattern,
                annotation.text_range(),
            ));
        }
    }
}
