// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural checks for `annotation class` declarations.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{decl_name, is_annotation_class, is_in_executable_scope, name_range};

/// K14009 — an `annotation class` that declares function or property members in
/// its body (only primary-constructor `val` parameters are permitted).
/// Dispatched on `KT_CLASS_DECL`; one diagnostic per offending member.
pub(in super::super) struct AnnotationClassMember;

impl SyntaxCheck for AnnotationClassMember {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAnnotationClassMember]
    }

    fn name(&self) -> &'static str {
        "KAnnotationClassMember"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        for member in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
                )
            })
        {
            let name = decl_name(&member).map(|(n, _)| n).unwrap_or_default();
            out.push(Diagnostic::with_args(
                DiagnosticKind::KAnnotationClassMember,
                name_range(&member),
                [name],
            ));
        }
    }
}

/// K14012 — an `annotation class` declares an explicit supertype. Dispatched on
/// `KT_CLASS_DECL`.
pub(in super::super) struct AnnotationClassSupertype;

impl SyntaxCheck for AnnotationClassSupertype {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAnnotationClassSupertype]
    }

    fn name(&self) -> &'static str {
        "KAnnotationClassSupertype"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        else {
            return;
        };
        if !list
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            return;
        }
        let name = decl_name(node).map(|(n, _)| n).unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::KAnnotationClassSupertype,
            list.text_range(),
            [name],
        ));
    }
}

/// K14019 — an `annotation class` declared inside an executable scope (a
/// function body, initializer, getter/setter, or lambda), which Kotlin never
/// permits. Dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct LocalAnnotationClass;

impl SyntaxCheck for LocalAnnotationClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLocalAnnotationClass]
    }

    fn name(&self) -> &'static str {
        "KLocalAnnotationClass"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_annotation_class(node) {
            return;
        }
        if !is_in_executable_scope(node) {
            return;
        }
        if let Some((name, range)) = decl_name(node) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KLocalAnnotationClass,
                range,
                [name],
            ));
        }
    }
}
