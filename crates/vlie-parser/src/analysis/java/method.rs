// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02006 — AbstractMethodWithBody
//! J02007 — NativeMethodWithBody

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::ast::java::{HasModifierList, MethodDecl};
use crate::parser::{AstNode, SyntaxNode};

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

#[cfg(test)]
pub(super) struct AbstractMethodWithBody;

#[cfg(test)]
impl SyntaxCheck for AbstractMethodWithBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JAbstractMethodWithBody]
    }

    fn name(&self) -> &'static str {
        "AbstractMethodWithBody"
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
        let has_abstract = method
            .modifier_list()
            .is_some_and(|ml| ml.abstract_token().is_some());
        if !has_abstract {
            return;
        }
        if method.body().is_some() {
            out.push(Diagnostic::new(
                DiagnosticKind::JAbstractMethodWithBody,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct NativeMethodWithBody;

#[cfg(test)]
impl SyntaxCheck for NativeMethodWithBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JNativeMethodWithBody]
    }

    fn name(&self) -> &'static str {
        "NativeMethodWithBody"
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
        let has_native = method
            .modifier_list()
            .is_some_and(|ml| ml.native_token().is_some());
        if !has_native {
            return;
        }
        if method.body().is_some() {
            out.push(Diagnostic::new(
                DiagnosticKind::JNativeMethodWithBody,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn abstract_with_body_detected() {
        let diags = check_java(
            "abstract class T { abstract void f() {} }",
            AbstractMethodWithBody,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JAbstractMethodWithBody);
    }

    #[test]
    fn abstract_without_body_ok() {
        let diags = check_java(
            "abstract class T { abstract void f(); }",
            AbstractMethodWithBody,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn native_with_body_detected() {
        let diags = check_java("class T { native void f() {} }", NativeMethodWithBody);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JNativeMethodWithBody);
    }

    #[test]
    fn native_without_body_ok() {
        let diags = check_java("class T { native void f(); }", NativeMethodWithBody);
        assert!(diags.is_empty());
    }
}
