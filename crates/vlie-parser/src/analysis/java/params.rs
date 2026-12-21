// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02004 — VarargNotLastParameter
//! J02005 — MultipleVarargParameters

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

fn is_vararg(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::ELLIPSIS)
}

fn is_method_param_list(node: &SyntaxNode) -> bool {
    matches!(
        node.parent().map(|p| p.kind()),
        Some(SyntaxKind::METHOD_DECL) | Some(SyntaxKind::CONSTRUCTOR_DECL)
    )
}

pub(super) struct VarargNotLastParameter;

impl SyntaxCheck for VarargNotLastParameter {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JVarargNotLastParameter]
    }

    fn name(&self) -> &'static str {
        "VarargNotLastParameter"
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
        if node.kind() != SyntaxKind::PARAM_LIST {
            return;
        }
        if !is_method_param_list(node) {
            return;
        }
        // The error covers the variable arity parameter, where javac reports
        // it, once for each such parameter a fixed arity one follows.
        let params: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::PARAM)
            .collect();
        for (i, param) in params.iter().enumerate() {
            if is_vararg(param) && params[i + 1..].iter().any(|p| !is_vararg(p)) {
                out.push(Diagnostic::new(
                    DiagnosticKind::JVarargNotLastParameter,
                    param.text_range(),
                ));
            }
        }
    }
}

pub(super) struct MultipleVarargParameters;

impl SyntaxCheck for MultipleVarargParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JMultipleVarargParameters]
    }

    fn name(&self) -> &'static str {
        "MultipleVarargParameters"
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
        if node.kind() != SyntaxKind::PARAM_LIST {
            return;
        }
        if !is_method_param_list(node) {
            return;
        }
        let mut vararg_count = 0;
        for param in node.children().filter(|c| c.kind() == SyntaxKind::PARAM) {
            if is_vararg(&param) {
                vararg_count += 1;
                if vararg_count > 1 {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JMultipleVarargParameters,
                        node.text_range(),
                    ));
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn vararg_not_last_detected() {
        let diags = check_java(
            "class T { void f(int... nums, String label) {} }",
            VarargNotLastParameter,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JVarargNotLastParameter);
    }

    #[test]
    fn vararg_last_no_diagnostic() {
        let diags = check_java(
            "class T { void f(String label, int... nums) {} }",
            VarargNotLastParameter,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn multiple_varargs_detected() {
        let diags = check_java(
            "class T { void f(int... a, String... b) {} }",
            MultipleVarargParameters,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JMultipleVarargParameters);
    }

    #[test]
    fn single_vararg_no_diagnostic() {
        let diags = check_java("class T { void f(int... a) {} }", MultipleVarargParameters);
        assert!(diags.is_empty());
    }
}
