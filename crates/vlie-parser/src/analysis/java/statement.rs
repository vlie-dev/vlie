// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01072 — VoidNotAllowedHere
//! J01075 — StatementNotExpected

use vlie_common::{Diagnostic, DiagnosticKind, FileId, JavacStage, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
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
        self.visit_with_context(
            node,
            _parent_map,
            &SyntaxContext::new(Default::default()),
            _file,
            _language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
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
        let feature = match node.kind() {
            SyntaxKind::ENUM_DECL => Some(vlie_common::JavaFeature::LocalTypeDeclarations),
            SyntaxKind::RECORD_DECL => Some(vlie_common::JavaFeature::Records),
            _ => None,
        };
        if feature.is_some_and(|feature| !super::version_gates::feature_available(feature, context))
        {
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
