// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01072 — VoidNotAllowedHere
//! J01075 — StatementNotExpected

use vlie_common::{Diagnostic, DiagnosticKind, FileId, JavacStage, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

/// J01075 — a local type declaration used as the unbraced body of a
/// control-flow statement (`if (c) class X {}`, `while (c) interface I {}`).
///
/// The body of an `if`/`while`/`for`/`do`/labeled statement must be a
/// *Statement* (JLS §14.5); a local class/interface/enum/record declaration is a
/// *BlockStatement*, legal only inside a block. The parser attaches the stray
/// declaration directly under the control-flow node, so a type declaration whose
/// parent is such a node is a syntax error.
pub(super) struct TypeDeclInStatementPosition;

impl SyntaxCheck for TypeDeclInStatementPosition {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JStatementNotExpected,
            DiagnosticKind::JVariableNotAllowed,
        ]
    }

    fn name(&self) -> &'static str {
        "TypeDeclInStatementPosition"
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
        // J01077: a local variable declaration is a BlockStatement too, so
        // `if (c) int x = 1;` is no statement (JLS 14.4). A `for` holds one
        // in its header, so there only the body, its last child, counts.
        if node.kind() == SyntaxKind::LOCAL_VAR_DECL
            && let Some(parent) = node.parent()
        {
            let is_body = match parent.kind() {
                SyntaxKind::IF_STMT
                | SyntaxKind::WHILE_STMT
                | SyntaxKind::DO_WHILE_STMT
                | SyntaxKind::LABELED_STMT => true,
                SyntaxKind::FOR_STMT | SyntaxKind::FOR_EACH_STMT => {
                    parent.children().last().as_ref() == Some(node)
                }
                _ => false,
            };
            if is_body {
                out.push(Diagnostic::new(
                    DiagnosticKind::JVariableNotAllowed,
                    node.text_range(),
                ));
            }
            return;
        }
        if !matches!(
            node.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
        ) {
            return;
        }
        let parent_kind = node.parent().map(|p| p.kind());
        if matches!(
            parent_kind,
            Some(SyntaxKind::IF_STMT)
                | Some(SyntaxKind::WHILE_STMT)
                | Some(SyntaxKind::DO_WHILE_STMT)
                | Some(SyntaxKind::FOR_STMT)
                | Some(SyntaxKind::FOR_EACH_STMT)
                | Some(SyntaxKind::LABELED_STMT)
        ) {
            out.push(Diagnostic::new(
                DiagnosticKind::JStatementNotExpected,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct VoidNotAllowedHere;

impl SyntaxCheck for VoidNotAllowedHere {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JVoidNotAllowedHere]
    }

    fn name(&self) -> &'static str {
        "VoidNotAllowedHere"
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
        if node.kind() != SyntaxKind::PRIMITIVE_TYPE {
            return;
        }
        let has_void = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::VOID_KW);
        if !has_void {
            return;
        }
        let parent_kind = node.parent().map(|p| p.kind());
        if matches!(
            parent_kind,
            Some(SyntaxKind::LOCAL_VAR_DECL)
                | Some(SyntaxKind::FIELD_DECL)
                | Some(SyntaxKind::CAST_EXPR)
                | Some(SyntaxKind::PARAM)
                | Some(SyntaxKind::ARRAY_TYPE)
        ) {
            // javac's parser rejects `void[]` as a syntax error at its `[`,
            // and javac reports `void` in the other positions while it
            // attributes.
            let bracket = node
                .parent()
                .filter(|p| p.kind() == SyntaxKind::ARRAY_TYPE)
                .and_then(|p| {
                    p.descendants_with_tokens()
                        .find(|e| e.kind() == SyntaxKind::L_BRACKET)
                });
            let (range, stage) = match bracket {
                Some(bracket) => (bracket.text_range(), JavacStage::Syntax),
                None => (node.text_range(), JavacStage::Attribution),
            };
            out.push(
                Diagnostic::new(DiagnosticKind::JVoidNotAllowedHere, range).with_javac_stage(stage),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn void_in_local_var_detected() {
        let diags = check_java(
            "class T { void f() { Object o = (void) null; } }",
            VoidNotAllowedHere,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JVoidNotAllowedHere);
    }

    #[test]
    fn void_return_type_ok() {
        let diags = check_java("class T { void f() {} }", VoidNotAllowedHere);
        assert!(diags.is_empty());
    }

    #[test]
    fn void_array_is_a_syntax_error_at_its_bracket() {
        let source = "class T { void f(void[] a) {} }";
        let diags = check_java(source, VoidNotAllowedHere);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].javac_stage(), Some(JavacStage::Syntax));
        assert_eq!(&source[diags[0].range], "[");
    }

    #[test]
    fn void_parameter_is_reported_while_attributing() {
        let diags = check_java("class T { void f(void a) {} }", VoidNotAllowedHere);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].javac_stage(), Some(JavacStage::Attribution));
    }

    #[test]
    fn expression_not_allowed_as_statement_detected() {
        assert_eq!(
            parse_errors("class T { void f() { 1 + 2; } }"),
            [DiagnosticKind::JNotAStatement]
        );
    }

    #[test]
    fn missing_semicolon_after_a_non_statement_is_a_second_fault() {
        assert_eq!(
            parse_errors("class T { void f() { 1 + 2 } }"),
            [
                DiagnosticKind::JNotAStatement,
                DiagnosticKind::JExpectedSemicolon
            ]
        );
    }

    #[test]
    fn assignment_expression_statement_ok() {
        assert!(parse_errors("class T { void f() { x = 1; } }").is_empty());
    }

    #[test]
    fn else_after_if_ok() {
        assert!(parse_errors("class T { void f() { if (true) {} else {} } }").is_empty());
    }

    fn parse_errors(src: &str) -> Vec<DiagnosticKind> {
        crate::parse_java(src, crate::ParseMode::Full)
            .errors()
            .iter()
            .map(|d| d.kind)
            .collect()
    }

    #[test]
    fn orphaned_case_and_default_are_one_fault_each() {
        assert_eq!(
            parse_errors("class T { void f() { case 1: default: break; } }"),
            [
                DiagnosticKind::JOrphanedCaseOrDefault,
                DiagnosticKind::JOrphanedCaseOrDefault
            ]
        );
    }

    #[test]
    fn case_and_default_in_switch_ok() {
        assert!(
            parse_errors("class T { void f(int x) { switch(x) { case 1: default: break; } } }")
                .is_empty()
        );
    }

    #[test]
    fn orphaned_catch_and_finally_read_their_whole_clauses() {
        assert_eq!(
            parse_errors("class T { void f() { catch (Exception e) {} finally {} } }"),
            [
                DiagnosticKind::JCatchWithoutTry,
                DiagnosticKind::JFinallyWithoutTry
            ]
        );
    }

    #[test]
    fn orphaned_else_takes_its_statement() {
        assert_eq!(
            parse_errors("class T { void f() { else g(1); } }"),
            [DiagnosticKind::JElseWithoutIf]
        );
    }
}
