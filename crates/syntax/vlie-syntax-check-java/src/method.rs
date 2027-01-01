// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02006 — AbstractMethodWithBody
//! J02007 — NativeMethodWithBody

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_ast_java::{HasBody, HasModifierList, MethodDecl};
use vlie_syntax::parser::{AstNode, SyntaxNode};

pub(super) struct MethodDeclCheck;

impl SyntaxCheck for MethodDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JAbstractMethodWithBody,
            DiagnosticKind::JNativeMethodWithBody,
        ]
    }

    fn name(&self) -> &'static str {
        "JavaMethodDeclCheck"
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
        let Some(method) = MethodDecl::cast(node.clone()) else {
            return;
        };

        let modifiers = method.modifier_list();
        let has_abstract = modifiers
            .as_ref()
            .is_some_and(|ml| ml.abstract_token().is_some());
        let has_native = modifiers
            .as_ref()
            .is_some_and(|ml| ml.native_token().is_some());
        let has_block = method.body().is_some();

        if has_abstract && has_block && !super::modifier::interface_method(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::JAbstractMethodWithBody,
                node.text_range(),
            ));
        }
        if has_native && has_block {
            out.push(Diagnostic::new(
                DiagnosticKind::JNativeMethodWithBody,
                node.text_range(),
            ));
        }
    }
}
